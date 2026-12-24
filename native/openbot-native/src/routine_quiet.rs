use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashSet};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const NO_UPDATE_MARKER: &str = "[[no-update]]";
const SILENT_MARKER: &str = "[silent]";

struct Msg {
    id: String,
    turn_id: Option<String>,
    author: String,
    item_type: Option<String>,
    text: String,
    status: Option<String>,
    has_attachments: bool,
    has_image: bool,
    has_video: bool,
}

fn js_trim(value: &str) -> &str {
    value.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn is_no_update_answer(text: &str) -> bool {
    let answer = js_trim(text);
    answer == NO_UPDATE_MARKER || answer.eq_ignore_ascii_case(SILENT_MARKER)
}

fn may_become_no_update_answer(text: &str) -> bool {
    let answer = js_trim(text);
    NO_UPDATE_MARKER.starts_with(answer) || SILENT_MARKER.starts_with(&answer.to_ascii_lowercase())
}

fn filler_phrase(text: &str) -> String {
    let trimmed = text.trim_matches(|ch: char| ch.is_ascii_punctuation() || ch.is_whitespace());
    let mut result = String::new();
    let mut pending_space = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            pending_space = !result.is_empty();
        } else {
            if pending_space {
                result.push(' ');
                pending_space = false;
            }
            result.push(ch.to_ascii_lowercase());
        }
    }
    result
}

fn is_filler_answer(text: &str) -> bool {
    matches!(
        filler_phrase(text).as_str(),
        "empty" | "no output" | "no reply" | "no_reply" | "no response" | "no text"
    )
}

fn is_work_note(message: &Msg) -> bool {
    matches!(
        message.item_type.as_deref(),
        Some("commentary" | "plan" | "subagents")
    )
}

fn is_text_answer(message: &Msg) -> bool {
    !is_work_note(message)
        && message.item_type.as_deref() != Some("question_prompt")
        && !message.has_attachments
        && !message.has_image
        && !message.has_video
}

fn carries_content(message: &Msg) -> bool {
    message.item_type.as_deref() == Some("question_prompt")
        || !js_trim(&message.text).is_empty()
        || message.has_attachments
        || message.has_image
        || message.has_video
}

fn kept_quiet_answer(message: &Msg) -> bool {
    is_text_answer(message) && !js_trim(&message.text).is_empty() && !is_no_update_answer(&message.text)
}

fn suffix_digits(id: &str, prefix: &str) -> bool {
    match id.rfind(prefix) {
        Some(at) => {
            let rest = &id[at + prefix.len()..];
            !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
        }
        None => false,
    }
}

fn is_narration_id(id: &str, provider: Option<&str>) -> bool {
    if id.ends_with(":assistant")
        || suffix_digits(id, ":assistant:")
        || suffix_digits(id, ":narration:")
        || suffix_digits(id, ":text:")
    {
        return true;
    }
    provider == Some("codex")
        && id.strip_prefix("msg_").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn shows_narration(text: &str, shown: &mut HashSet<String>) -> bool {
    let key = text.split_whitespace().collect::<Vec<&str>>().join(" ");
    let content_count = key.chars().filter(|ch| ch.is_alphanumeric()).count();
    if content_count < 2 {
        return false;
    }
    shown.insert(key)
}

fn is_quiet_narration(message: &Msg, provider: Option<&str>, shown: &mut HashSet<String>) -> bool {
    message.author == "assistant"
        && message.item_type.as_deref() == Some("commentary")
        && is_narration_id(&message.id, provider)
        && !is_no_update_answer(&message.text)
        && shows_narration(&message.text, shown)
}

fn settle_routine(
    messages: &[Msg],
    turn_id: &str,
    no_update_called: bool,
    provider: Option<&str>,
) -> (Vec<usize>, Vec<usize>, bool) {
    let turn: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.author == "assistant" && message.turn_id.as_deref() == Some(turn_id))
        .map(|(index, _)| index)
        .collect();
    let markers: BTreeSet<usize> = turn
        .iter()
        .copied()
        .filter(|&index| {
            is_text_answer(&messages[index])
                && (no_update_called || is_no_update_answer(&messages[index].text))
        })
        .collect();
    if markers.is_empty() && !no_update_called {
        return (Vec::new(), Vec::new(), false);
    }
    let reported = turn.iter().any(|&index| {
        !markers.contains(&index) && !is_work_note(&messages[index]) && carries_content(&messages[index])
    });
    let dropped: Vec<usize> = if reported {
        markers.iter().copied().collect()
    } else {
        let mut shown = HashSet::new();
        turn.iter()
            .copied()
            .filter(|&index| {
                !kept_quiet_answer(&messages[index])
                    && !is_quiet_narration(&messages[index], provider, &mut shown)
            })
            .collect()
    };
    let dropped_set: HashSet<usize> = dropped.iter().copied().collect();
    let retyped: Vec<usize> = if reported {
        Vec::new()
    } else {
        messages
            .iter()
            .enumerate()
            .filter(|(index, message)| {
                !dropped_set.contains(index)
                    && message.turn_id.as_deref() == Some(turn_id)
                    && message.author == "assistant"
            })
            .map(|(index, _)| index)
            .collect()
    };
    (dropped, retyped, !reported)
}

fn settle_channel(messages: &[Msg], turn_id: &str) -> (Vec<usize>, bool) {
    let answers: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| {
            message.author == "assistant"
                && message.turn_id.as_deref() == Some(turn_id)
                && !is_work_note(message)
        })
        .map(|(index, _)| index)
        .collect();
    if answers.iter().any(|&index| !is_text_answer(&messages[index])) {
        return (Vec::new(), false);
    }
    (answers, true)
}

fn drop_no_update(messages: &[Msg], turn_id: &str) -> (Vec<usize>, bool) {
    let own = |message: &Msg| message.author == "assistant" && message.turn_id.as_deref() == Some(turn_id);
    let dropped: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| own(message) && is_text_answer(message) && is_no_update_answer(&message.text))
        .map(|(index, _)| index)
        .collect();
    let dropped_set: HashSet<usize> = dropped.iter().copied().collect();
    let result = !dropped.is_empty()
        && !messages.iter().enumerate().any(|(index, message)| {
            !dropped_set.contains(&index)
                && own(message)
                && !is_work_note(message)
                && carries_content(message)
        });
    (dropped, result)
}

fn writes_no_answer(messages: &[Msg], turn_id: &str) -> bool {
    messages.iter().all(|message| {
        message.author != "assistant"
            || message.turn_id.as_deref() != Some(turn_id)
            || is_work_note(message)
            || (is_text_answer(message) && !kept_quiet_answer(message))
    })
}

fn is_no_update_marker_text(message: &Msg) -> bool {
    if message.author != "assistant" || !is_text_answer(message) {
        return false;
    }
    let text = js_trim(&message.text);
    if message.status.as_deref() == Some("streaming") {
        !text.is_empty() && may_become_no_update_answer(text)
    } else {
        is_no_update_answer(text)
    }
}

fn parse_msg(value: &Value) -> Option<Msg> {
    let obj = value.as_object()?;
    Some(Msg {
        id: obj.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
        turn_id: obj.get("turnId").and_then(Value::as_str).map(str::to_string),
        author: obj.get("author").and_then(Value::as_str).unwrap_or("").to_string(),
        item_type: obj.get("itemType").and_then(Value::as_str).map(str::to_string),
        text: obj.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
        status: obj.get("status").and_then(Value::as_str).map(str::to_string),
        has_attachments: obj.get("hasAttachments").and_then(Value::as_bool).unwrap_or(false),
        has_image: obj.get("hasImage").and_then(Value::as_bool).unwrap_or(false),
        has_video: obj.get("hasVideo").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn parse_messages(request: &Value) -> Option<Vec<Msg>> {
    request
        .get("messages")?
        .as_array()?
        .iter()
        .map(parse_msg)
        .collect()
}

fn run_quiet_run_steps(request: &Value) -> Option<Value> {
    let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("");
    let started_at = request.get("startedAt").and_then(Value::as_str).unwrap_or("");
    let steps = request.get("steps")?.as_array()?;
    let excluded: HashSet<&str> = request
        .get("noUpdateSteps")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let has_step = steps.iter().any(|step| {
        step.get("kind").and_then(Value::as_str) == Some("tool")
            && step
                .get("text")
                .and_then(Value::as_str)
                .is_some_and(|text| !js_trim(text).is_empty())
            && !excluded.contains(step.get("id").and_then(Value::as_str).unwrap_or(""))
    });
    if !has_step {
        return Some(json!({ "message": null }));
    }
    let mut message = Map::new();
    message.insert("id".to_string(), Value::String(format!("{turn_id}:quiet-steps")));
    message.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    message.insert("author".to_string(), Value::String("assistant".to_string()));
    message.insert("itemType".to_string(), Value::String("commentary".to_string()));
    message.insert("text".to_string(), Value::String(String::new()));
    message.insert("createdAt".to_string(), Value::String(started_at.to_string()));
    message.insert("status".to_string(), Value::String("completed".to_string()));
    Some(json!({ "message": Value::Object(message) }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "isNoUpdateAnswer" => {
            let text = request.get("text").and_then(Value::as_str).unwrap_or("");
            Some(json!({ "value": is_no_update_answer(text) }))
        }
        "mayBecomeNoUpdateAnswer" => {
            let text = request.get("text").and_then(Value::as_str).unwrap_or("");
            Some(json!({ "value": may_become_no_update_answer(text) }))
        }
        "isFillerAnswer" => {
            let text = request.get("text").and_then(Value::as_str).unwrap_or("");
            Some(json!({ "value": is_filler_answer(text) }))
        }
        "isNoUpdateMarkerText" => {
            let message = parse_msg(request.get("message")?)?;
            Some(json!({ "value": is_no_update_marker_text(&message) }))
        }
        "isTextAnswer" => {
            let message = parse_msg(request.get("message")?)?;
            Some(json!({ "value": is_text_answer(&message) }))
        }
        "writesNoAnswer" => {
            let messages = parse_messages(request)?;
            let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("");
            Some(json!({ "value": writes_no_answer(&messages, turn_id) }))
        }
        "settleRoutine" => {
            let messages = parse_messages(request)?;
            let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("");
            let called = request
                .get("noUpdateCalled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let provider = request.get("provider").and_then(Value::as_str);
            let (dropped, retyped, settled) = settle_routine(&messages, turn_id, called, provider);
            Some(json!({ "dropped": dropped, "retyped": retyped, "result": settled }))
        }
        "settleChannel" => {
            let messages = parse_messages(request)?;
            let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("");
            let (retyped, settled) = settle_channel(&messages, turn_id);
            Some(json!({ "dropped": [], "retyped": retyped, "result": settled }))
        }
        "dropNoUpdate" => {
            let messages = parse_messages(request)?;
            let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("");
            let (dropped, settled) = drop_no_update(&messages, turn_id);
            Some(json!({ "dropped": dropped, "retyped": [], "result": settled }))
        }
        "quietRunSteps" => run_quiet_run_steps(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_routine_quiet_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_markers_fillers_and_partial_streams() {
        assert_eq!(
            handle(&json!({ "op": "isNoUpdateAnswer", "text": "  [SILENT] " })).unwrap(),
            json!({ "value": true })
        );
        assert_eq!(
            handle(&json!({ "op": "mayBecomeNoUpdateAnswer", "text": "[[no-up" })).unwrap(),
            json!({ "value": true })
        );
        assert_eq!(
            handle(&json!({ "op": "isFillerAnswer", "text": "(No   reply!)" })).unwrap(),
            json!({ "value": true })
        );
    }

    #[test]
    fn settles_quiet_routine_turn_preserving_utf8_narration() {
        let settled = handle(&json!({
            "op": "settleRoutine",
            "turnId": "t1",
            "noUpdateCalled": false,
            "provider": "codex",
            "messages": [
                {
                    "id": "m1:narration:1",
                    "turnId": "t1",
                    "author": "assistant",
                    "itemType": "commentary",
                    "text": "Revisión completada sin cambios",
                    "status": "completed",
                    "hasAttachments": false,
                    "hasImage": false,
                    "hasVideo": false
                },
                {
                    "id": "m2",
                    "turnId": "t1",
                    "author": "assistant",
                    "itemType": "agentMessage",
                    "text": "[[no-update]]",
                    "status": "completed",
                    "hasAttachments": false,
                    "hasImage": false,
                    "hasVideo": false
                }
            ]
        }))
        .unwrap();
        assert_eq!(settled, json!({ "dropped": [1], "retyped": [0], "result": true }));
    }

    #[test]
    fn builds_quiet_run_steps_message_when_non_excluded_tool_step_exists() {
        let created = handle(&json!({
            "op": "quietRunSteps",
            "turnId": "turn-7",
            "startedAt": "2026-12-13T00:00:00Z",
            "steps": [
                { "id": "s1", "kind": "tool", "text": "checked inbox" }
            ],
            "noUpdateSteps": []
        }))
        .unwrap();
        assert_eq!(created["message"]["id"], "turn-7:quiet-steps");
        assert_eq!(created["message"]["itemType"], "commentary");
    }
}
