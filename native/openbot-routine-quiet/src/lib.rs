use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const NO_UPDATE_MARKER: &str = "[[no-update]]";
const SILENT_MARKER: &str = "[silent]";

#[derive(Clone)]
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
    let strip = |ch: char| ch.is_ascii_punctuation() || ch.is_ascii_whitespace();
    let trimmed = text.trim_matches(strip);
    let mut result = String::new();
    let mut pending_space = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_whitespace() {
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
    matches!(message.item_type.as_deref(), Some("commentary") | Some("plan") | Some("subagents"))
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
    if id.ends_with(":assistant") || suffix_digits(id, ":assistant:") || suffix_digits(id, ":narration:") || suffix_digits(id, ":text:") {
        return true;
    }
    provider == Some("codex")
        && id.strip_prefix("msg_").is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn narration_key(text: &str) -> String {
    text.split_whitespace().collect::<Vec<&str>>().join(" ")
}

fn shows_narration(text: &str, shown: &mut BTreeSet<String>) -> bool {
    let key = narration_key(text);
    let content_count = key.chars().filter(|ch| ch.is_ascii_alphanumeric()).count();
    if content_count < 2 || shown.contains(&key) {
        return false;
    }
    shown.insert(key);
    true
}

fn is_quiet_narration(message: &Msg, provider: Option<&str>, shown: &mut BTreeSet<String>) -> bool {
    message.author == "assistant"
        && message.item_type.as_deref() == Some("commentary")
        && is_narration_id(&message.id, provider)
        && !is_no_update_answer(&message.text)
        && shows_narration(&message.text, shown)
}

fn settle_routine(messages: &[Msg], turn_id: &str, no_update_called: bool, provider: Option<&str>) -> (Vec<usize>, Vec<usize>, bool) {
    let turn: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.author == "assistant" && message.turn_id.as_deref() == Some(turn_id))
        .map(|(index, _)| index)
        .collect();
    let markers: BTreeSet<usize> = turn
        .iter()
        .copied()
        .filter(|&index| is_text_answer(&messages[index]) && (no_update_called || is_no_update_answer(&messages[index].text)))
        .collect();
    if markers.is_empty() && !no_update_called {
        return (Vec::new(), Vec::new(), false);
    }
    let reported = turn
        .iter()
        .any(|&index| !markers.contains(&index) && !is_work_note(&messages[index]) && carries_content(&messages[index]));
    let dropped: Vec<usize> = if reported {
        markers.iter().copied().collect()
    } else {
        let mut shown = BTreeSet::new();
        turn.iter()
            .copied()
            .filter(|&index| !kept_quiet_answer(&messages[index]) && !is_quiet_narration(&messages[index], provider, &mut shown))
            .collect()
    };
    let dropped_set: BTreeSet<usize> = dropped.iter().copied().collect();
    let retyped: Vec<usize> = if reported {
        Vec::new()
    } else {
        messages
            .iter()
            .enumerate()
            .filter(|(index, message)| {
                !dropped_set.contains(index) && message.turn_id.as_deref() == Some(turn_id) && message.author == "assistant"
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
        .filter(|(_, message)| message.author == "assistant" && message.turn_id.as_deref() == Some(turn_id) && !is_work_note(message))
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
    let dropped_set: BTreeSet<usize> = dropped.iter().copied().collect();
    let result = !dropped.is_empty()
        && !messages
            .iter()
            .enumerate()
            .any(|(index, message)| !dropped_set.contains(&index) && own(message) && !is_work_note(message) && carries_content(message));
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

fn as_str(value: &Value) -> Option<&str> {
    value.as_str()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn parse_msg(value: &Value) -> Result<Msg, String> {
    let field = |key: &str| value.get(key).cloned().unwrap_or(Value::Null);
    Ok(Msg {
        id: as_str(&field("id")).unwrap_or("").to_string(),
        turn_id: as_str(&field("turnId")).map(str::to_string),
        author: as_str(&field("author")).unwrap_or("").to_string(),
        item_type: as_str(&field("itemType")).map(str::to_string),
        text: as_str(&field("text")).unwrap_or("").to_string(),
        status: as_str(&field("status")).map(str::to_string),
        has_attachments: field("hasAttachments").as_bool().unwrap_or(false),
        has_image: field("hasImage").as_bool().unwrap_or(false),
        has_video: field("hasVideo").as_bool().unwrap_or(false),
    })
}

fn parse_messages(request: &Value) -> Result<Vec<Msg>, String> {
    let values = request.get("messages").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    values.iter().map(parse_msg).collect()
}

fn indices(values: &[usize]) -> Value {
    Value::Array(values.iter().map(|index| Value::Number((*index).into())).collect())
}

fn quiet_run_steps(request: &Value) -> Result<Value, String> {
    let turn_id = field_str(request, "turnId").unwrap_or("");
    let started_at = field_str(request, "startedAt").unwrap_or("");
    let steps = request
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let excluded: std::collections::BTreeSet<String> = request
        .get("noUpdateSteps")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let has_step = steps.iter().any(|step| {
        field_str(step, "kind") == Some("tool")
            && field_str(step, "text").is_some_and(|text| !js_trim(text).is_empty())
            && !excluded.contains(field_str(step, "id").unwrap_or(""))
    });
    if !has_step {
        let mut result = Map::new();
        result.insert("message".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let mut message = Map::new();
    message.insert("id".to_string(), Value::String(format!("{turn_id}:quiet-steps")));
    message.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    message.insert("author".to_string(), Value::String("assistant".to_string()));
    message.insert("itemType".to_string(), Value::String("commentary".to_string()));
    message.insert("text".to_string(), Value::String(String::new()));
    message.insert("createdAt".to_string(), Value::String(started_at.to_string()));
    message.insert("status".to_string(), Value::String("completed".to_string()));
    let mut result = Map::new();
    result.insert("message".to_string(), Value::Object(message));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = as_str(request.get("op").unwrap_or(&Value::Null)).unwrap_or("").to_string();
    let mut result = Map::new();
    match op.as_str() {
        "isNoUpdateAnswer" => {
            let text = as_str(request.get("text").unwrap_or(&Value::Null)).unwrap_or("");
            result.insert("value".to_string(), Value::Bool(is_no_update_answer(text)));
        }
        "mayBecomeNoUpdateAnswer" => {
            let text = as_str(request.get("text").unwrap_or(&Value::Null)).unwrap_or("");
            result.insert("value".to_string(), Value::Bool(may_become_no_update_answer(text)));
        }
        "isFillerAnswer" => {
            let text = as_str(request.get("text").unwrap_or(&Value::Null)).unwrap_or("");
            result.insert("value".to_string(), Value::Bool(is_filler_answer(text)));
        }
        "isNoUpdateMarkerText" => {
            let message = parse_msg(request.get("message").ok_or_else(|| "invalidRequest".to_string())?)?;
            result.insert("value".to_string(), Value::Bool(is_no_update_marker_text(&message)));
        }
        "isTextAnswer" => {
            let message = parse_msg(request.get("message").ok_or_else(|| "invalidRequest".to_string())?)?;
            result.insert("value".to_string(), Value::Bool(is_text_answer(&message)));
        }
        "quietRunSteps" => {
            return quiet_run_steps(&request);
        }
        "settleRoutine" => {
            let messages = parse_messages(&request)?;
            let turn_id = as_str(request.get("turnId").unwrap_or(&Value::Null)).unwrap_or("");
            let called = request.get("noUpdateCalled").and_then(Value::as_bool).unwrap_or(false);
            let provider = as_str(request.get("provider").unwrap_or(&Value::Null));
            let (dropped, retyped, settled) = settle_routine(&messages, turn_id, called, provider);
            result.insert("dropped".to_string(), indices(&dropped));
            result.insert("retyped".to_string(), indices(&retyped));
            result.insert("result".to_string(), Value::Bool(settled));
        }
        "settleChannel" => {
            let messages = parse_messages(&request)?;
            let turn_id = as_str(request.get("turnId").unwrap_or(&Value::Null)).unwrap_or("");
            let (retyped, settled) = settle_channel(&messages, turn_id);
            result.insert("retyped".to_string(), indices(&retyped));
            result.insert("result".to_string(), Value::Bool(settled));
        }
        "dropNoUpdate" => {
            let messages = parse_messages(&request)?;
            let turn_id = as_str(request.get("turnId").unwrap_or(&Value::Null)).unwrap_or("");
            let (dropped, settled) = drop_no_update(&messages, turn_id);
            result.insert("dropped".to_string(), indices(&dropped));
            result.insert("result".to_string(), Value::Bool(settled));
        }
        "writesNoAnswer" => {
            let messages = parse_messages(&request)?;
            let turn_id = as_str(request.get("turnId").unwrap_or(&Value::Null)).unwrap_or("");
            result.insert("value".to_string(), Value::Bool(writes_no_answer(&messages, turn_id)));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_quiet_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_quiet_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
