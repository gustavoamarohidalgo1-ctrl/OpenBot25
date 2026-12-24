mod coarse;
mod recovery;

use crate::utf16_text::utf16_head;
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

const HANDOFF_START: &str = "Continue this OpenBot conversation.";
const NO_REPLY_NOTE: &str = "Status: no reply\nResult: OpenBot note, not written by this teammate: the teammate read your message and ended its turn without a reply. Do not send this message again.\nEvidence: none";
const ENDED_TASK_REPORT_REASON_LIMIT: usize = 2000;
const NO_RESULT_STEP_LIMIT: usize = 6;
const NO_RESULT_FILE_LIMIT: usize = 8;







fn js_trim(value: &str) -> &str {
    value.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn has_text(text: Option<&str>) -> bool {
    text.is_some_and(|value| !js_trim(value).is_empty())
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn contains_phrase(text: &str, phrase: &str) -> bool {
    let haystack: Vec<u8> = text.bytes().map(|byte| byte.to_ascii_lowercase()).collect();
    let needle = phrase.as_bytes();
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    for start in 0..=(haystack.len() - needle.len()) {
        if haystack[start..start + needle.len()] != *needle {
            continue;
        }
        let left_ok = start == 0 || !is_word_byte(haystack[start - 1]);
        let end = start + needle.len();
        let right_ok = end == haystack.len() || !is_word_byte(haystack[end]);
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

fn slice_chars(text: &str, limit: usize) -> String {
    utf16_head(text, limit).to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

#[derive(Clone)]
struct Msg {
    author: String,
    turn_id: Option<String>,
    item_type: Option<String>,
    text: String,
    status: Option<String>,
    has_attachments: bool,
    has_image: bool,
    has_video: bool,
    has_question: bool,
    has_ui: bool,
    has_letter_number: bool,
    is_filler: bool,
}

fn parse_msg(value: &Value) -> Result<Msg, String> {
    let field = |key: &str| value.get(key).cloned().unwrap_or(Value::Null);
    Ok(Msg {
        author: field("author").as_str().unwrap_or("").to_string(),
        turn_id: field("turnId").as_str().map(str::to_string),
        item_type: field("itemType").as_str().map(str::to_string),
        text: field("text").as_str().unwrap_or("").to_string(),
        status: field("status").as_str().map(str::to_string),
        has_attachments: field("hasAttachments").as_bool().unwrap_or(false),
        has_image: field("hasImage").as_bool().unwrap_or(false),
        has_video: field("hasVideo").as_bool().unwrap_or(false),
        has_question: field("hasQuestionPrompt").as_bool().unwrap_or(false),
        has_ui: field("hasUiBlock").as_bool().unwrap_or(false),
        has_letter_number: field("hasLetterNumber").as_bool().unwrap_or(false),
        is_filler: field("isFiller").as_bool().unwrap_or(false),
    })
}

fn parse_messages(request: &Value) -> Result<Vec<Msg>, String> {
    let values = request.get("messages").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    values.iter().map(parse_msg).collect()
}

fn is_empty_attempt(message: &Msg, turn_id: &str, effective_type: Option<&str>) -> bool {
    message.author == "assistant"
        && message.turn_id.as_deref() == Some(turn_id)
        && matches!(effective_type, Some("agentMessage") | Some("commentary"))
        && js_trim(&message.text).is_empty()
        && !message.has_attachments
        && !message.has_image
        && !message.has_video
}

fn dropped_indices(dropped: &[usize]) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "dropped".to_string(),
        Value::Array(dropped.iter().map(|index| Value::Number((*index).into())).collect()),
    );
    Ok(Value::Object(result))
}

fn no_result_note(request: &Value) -> Result<Value, String> {
    let step_count = request.get("stepCount").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
    let failed_count = request
        .get("failedCount")
        .and_then(Value::as_i64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let shown_steps = request
        .get("shownSteps")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let file_lines = request
        .get("fileLines")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let file_texts: Vec<&str> = file_lines
        .iter()
        .map(|value| value.as_str().ok_or_else(|| "invalidRequest".to_string()))
        .collect::<Result<Vec<&str>, String>>()?;
    let running_titles = request
        .get("runningTitles")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let running_texts: Vec<&str> = running_titles
        .iter()
        .map(|value| value.as_str().ok_or_else(|| "invalidRequest".to_string()))
        .collect::<Result<Vec<&str>, String>>()?;
    let without_evidence = field_str(request, "withoutEvidence");
    let mut evidence: Vec<String> = Vec::new();
    if step_count > 0 {
        let shown: Vec<String> = shown_steps
            .iter()
            .map(|step| {
                let line = field_str(step, "line").unwrap_or("");
                let state = if field_bool(step, "endedAtNull") {
                    "not finished"
                } else if field_bool(step, "failed") {
                    "failed"
                } else {
                    "completed"
                };
                format!("{} ({state})", if line.is_empty() { "tool" } else { line })
            })
            .collect();
        evidence.push(format!(
            "Tool steps in the turn: {step_count}, failed: {failed_count}. Last steps: {}.",
            shown.join("; ")
        ));
    }
    if !file_texts.is_empty() {
        let start = file_texts.len().saturating_sub(NO_RESULT_FILE_LIMIT);
        evidence.push(format!(
            "Files that the turn made ({}): {}.",
            file_texts.len(),
            file_texts[start..].join(", ")
        ));
    }
    if !running_texts.is_empty() {
        let shown: Vec<&str> = running_texts
            .iter()
            .take(NO_RESULT_STEP_LIMIT)
            .map(|title| if title.is_empty() { "subagent" } else { title })
            .collect();
        evidence.push(format!(
            "Background work of the turn still runs ({}): {}.",
            running_texts.len(),
            shown.join("; ")
        ));
    }
    if evidence.is_empty() && let Some(text) = without_evidence {
        return string_result(text.to_string());
    }
    let unblock = if !running_texts.is_empty() {
        "Do not send the same request again while the background work runs. Wait for it, or ask the teammate for its state."
    } else if !evidence.is_empty() {
        "Do not send the same request again. Check the steps and files above first, then finish the rest yourself or ask the teammate only for the part that is missing."
    } else {
        "Check what is done, then finish the rest yourself or send the teammate a narrower request."
    };
    string_result(
        [
            "Status: blocked".to_string(),
            "Result: OpenBot note, not written by this teammate: the teammate's turn ended with no written result and no error. The requested work can be unfinished.".to_string(),
            format!("Evidence: {}", if evidence.is_empty() { "none".to_string() } else { evidence.join(" ") }),
            format!("Unblock: {unblock}"),
        ]
        .join("\n"),
    )
}

const NARRATION_KEEPING_TOOLS: &[&str] = &[
    "messaging_history",
    "messaging_list_places",
    "messaging_remember",
    "messaging_forget_memory",
    "remember",
    "forget_memory",
    "search_memories",
    "history_read",
    "history_search",
    "react_to_user_message",
];

fn string_field(value: &Value, key: &str) -> Option<String> {
    value.as_object().and_then(|record| record.get(key)).and_then(Value::as_str).map(str::to_string)
}

fn code_mode_tool(call: &Value) -> Option<String> {
    let tool = string_field(call, "tool");
    let name = if tool.as_deref() == Some("openbot.tool_call") {
        let input = call.as_object().and_then(|record| record.get("input")).cloned().unwrap_or(Value::Null);
        string_field(&input, "name")
    } else {
        tool
    };
    name.and_then(|text| text.strip_prefix("openbot.").map(str::to_string))
}

fn ends_with_prefixed(name: &str, suffix: &str) -> bool {
    if !name.ends_with(suffix) {
        return false;
    }
    let start = name.len() - suffix.len();
    start == 0 || matches!(name.as_bytes()[start - 1], b'.' | b'_')
}

fn code_has_channel_result(code: &str) -> bool {
    let bytes = code.as_bytes();
    let needle = b"channel_result";
    if bytes.len() >= needle.len() {
        for start in 0..=(bytes.len() - needle.len()) {
            if bytes[start..start + needle.len()] != *needle {
                continue;
            }
            if start > 0 && is_word_byte(bytes[start - 1]) {
                continue;
            }
            let mut index = start + needle.len();
            while index < bytes.len() && matches!(bytes[index], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
                index += 1;
            }
            if index < bytes.len() && bytes[index] == b'(' {
                return true;
            }
        }
    }
    code.contains("\"openbot.channel_result\"")
        || code.contains("'openbot.channel_result'")
        || code.contains("`openbot.channel_result`")
}

fn tl_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn tl_op_turn_message_fields(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = record.get("message").and_then(Value::as_object).cloned();
    let field = |key: &str| -> Value {
        message
            .as_ref()
            .and_then(|entry| entry.get(key))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let text_of = |key: &str| -> String {
        match field(key) {
            Value::String(text) => text,
            _ => String::new(),
        }
    };
    let has_attachments = message
        .as_ref()
        .and_then(|entry| entry.get("attachments"))
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    let truthy_present = |key: &str| -> bool {
        message.as_ref().and_then(|entry| entry.get(key)).is_some_and(|value| !value.is_null())
    };
    let mut out = Map::new();
    out.insert("author".to_string(), Value::String(text_of("author")));
    out.insert(
        "turnId".to_string(),
        match field("turnId") {
            Value::String(text) => Value::String(text),
            _ => Value::Null,
        },
    );
    out.insert(
        "itemType".to_string(),
        match field("itemType") {
            Value::String(text) => Value::String(text),
            _ => Value::Null,
        },
    );
    out.insert("text".to_string(), Value::String(text_of("text")));
    out.insert(
        "status".to_string(),
        match field("status") {
            Value::String(text) => Value::String(text),
            _ => Value::Null,
        },
    );
    out.insert("hasAttachments".to_string(), Value::Bool(has_attachments));
    out.insert("hasImage".to_string(), Value::Bool(truthy_present("imageGeneration")));
    out.insert("hasVideo".to_string(), Value::Bool(truthy_present("videoGeneration")));
    out.insert(
        "hasQuestionPrompt".to_string(),
        Value::Bool(message.as_ref().is_some_and(|entry| entry.contains_key("questionPrompt"))),
    );
    out.insert(
        "hasUiBlock".to_string(),
        Value::Bool(message.as_ref().is_some_and(|entry| entry.contains_key("uiBlock"))),
    );
    out.insert("hasLetterNumber".to_string(), Value::Bool(false));
    out.insert("isFiller".to_string(), Value::Bool(false));
    tl_value_result(Value::Object(out))
}

fn tl_op_turn_failure_notice(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| -> String {
        record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    };
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(format!("{}:turn-failure", text_of("turnId"))));
    out.insert("author".to_string(), Value::String("system".to_string()));
    out.insert("source".to_string(), Value::String("system".to_string()));
    out.insert("status".to_string(), Value::String("completed".to_string()));
    out.insert("createdAt".to_string(), Value::String(text_of("createdAt")));
    out.insert("itemType".to_string(), Value::String(text_of("itemType")));
    out.insert("text".to_string(), Value::String(text_of("text")));
    tl_value_result(Value::Object(out))
}

fn tl_op_keep_newest(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut turns: Vec<String> = record
        .get("turns")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let turn_id = record.get("turnId").and_then(Value::as_str).unwrap_or("");
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(256);
    if !turns.iter().any(|known| known == turn_id) {
        turns.push(turn_id.to_string());
    }
    let mut removed: Option<String> = None;
    if (turns.len() as i64) > limit
        && !turns.is_empty() {
            removed = Some(turns.remove(0));
        }
    let mut out = Map::new();
    out.insert(
        "turns".to_string(),
        Value::Array(turns.into_iter().map(Value::String).collect()),
    );
    out.insert(
        "removed".to_string(),
        removed.map(Value::String).unwrap_or(Value::Null),
    );
    tl_value_result(Value::Object(out))
}

fn tl_op_safety_block_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let texts = record.get("texts").and_then(Value::as_object).cloned().unwrap_or_default();
    let pick = |key: &str| texts.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let dropped = record.get("dropped") == Some(&Value::Bool(true));
    let text = if record.get("providerId").and_then(Value::as_str) == Some("claude") {
        if dropped {
            pick("claudeDropped")
        } else {
            pick("claudeKept")
        }
    } else if dropped {
        pick("codexDropped")
    } else {
        pick("codexKept")
    };
    tl_value_result(Value::String(text))
}

fn tl_op_answered_request_turn(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let count = record.get("count").and_then(Value::as_i64).unwrap_or(0);
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    tl_value_result(Value::Bool(count > 0 && flag("allTeammateRequests") && flag("writesNoAnswer")))
}

fn tl_op_started_task_reports(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let entries = record.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
    for entry in &entries {
        let (Some(origin), Some(text)) = (
            entry.get("origin").and_then(Value::as_str),
            entry.get("text").and_then(Value::as_str),
        ) else {
            continue;
        };
        if let Some(slot) = grouped.iter_mut().find(|(known, _)| known == origin) {
            slot.1.push(text.to_string());
        } else {
            order.push(origin.to_string());
            grouped.push((origin.to_string(), vec![text.to_string()]));
        }
    }
    let rendered: Vec<Value> = order
        .iter()
        .map(|origin| {
            let texts = grouped
                .iter()
                .find(|(known, _)| known == origin)
                .map(|(_, texts)| texts.clone())
                .unwrap_or_default();
            Value::Array(vec![
                Value::String(origin.clone()),
                Value::Array(texts.into_iter().map(Value::String).collect()),
            ])
        })
        .collect();
    tl_value_result(Value::Array(rendered))
}

fn tl_op_keep_bounded(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut entries: Vec<Value> = record
        .get("entries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_array().cloned())
                .filter(|pair| pair.len() == 2)
                .map(Value::Array)
                .collect()
        })
        .unwrap_or_default();
    let key = record.get("key").and_then(Value::as_str).unwrap_or("").to_string();
    let value = record.get("value").cloned().unwrap_or(Value::Null);
    entries.retain(|pair| pair[0].as_str() != Some(key.as_str()));
    entries.push(Value::Array(vec![Value::String(key), value]));
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let overflow = entries.len().saturating_sub(limit);
    let kept: Vec<Value> = entries.into_iter().skip(overflow).collect();
    tl_value_result(Value::Array(kept))
}

fn tl_op_quiet_end_check(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let number_of = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let silent_for = number_of("silentForMs");
    let quiet_for = number_of("quietForMs");
    let since_call = number_of("sinceCallMs");
    let quiet_max = number_of("quietEndMaxMs");
    let mut out = Map::new();
    if flag("stopKills") {
        out.insert("action".to_string(), Value::String("resetSilent".to_string()));
    } else if number_of("openToolsCount") > 0.0 || flag("hasAttention") {
        out.insert("action".to_string(), Value::String("waitBusy".to_string()));
    } else if silent_for < quiet_for && since_call < quiet_max {
        out.insert("action".to_string(), Value::String("waitSilent".to_string()));
        out.insert(
            "waitMs".to_string(),
            Value::from((quiet_for - silent_for).min(quiet_max - since_call)),
        );
    } else {
        out.insert("action".to_string(), Value::String("stop".to_string()));
        out.insert(
            "logKind".to_string(),
            Value::String(
                if flag("repeated") {
                    "repeated"
                } else if silent_for < quiet_for {
                    "timeout"
                } else {
                    "silent"
                }
                .to_string(),
            ),
        );
    }
    tl_value_result(Value::Object(out))
}

pub(super) fn can_restart_loop(provider: bool, agent: bool, routine: bool, recent: bool, failed: bool) -> bool {
    provider && agent && !routine && !recent && !failed
}

fn tl_op_loop_stop_message(request: &Value) -> Result<Value, String> {
    let flag = |key: &str| request.get(key) == Some(&Value::Bool(true));
    let code = if can_restart_loop(
        flag("providerIsCodex"),
        flag("agentIsCodex"),
        flag("isRoutineSession"),
        flag("restartedRecently"),
        flag("loopFailure"),
    ) { "fresh" } else { "stopped" };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn tl_op_no_answer_notice(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut message = Map::new();
    message.insert(
        "id".to_string(),
        Value::String(format!("{}:no-answer", text_of("turnId"))),
    );
    message.insert("author".to_string(), Value::String("system".to_string()));
    message.insert("source".to_string(), Value::String("system".to_string()));
    message.insert("status".to_string(), Value::String("completed".to_string()));
    message.insert("createdAt".to_string(), Value::String(text_of("createdAt")));
    message.insert("itemType".to_string(), Value::String(text_of("itemType")));
    message.insert("text".to_string(), Value::String(text_of("text")));
    let mut out = Map::new();
    out.insert("message".to_string(), Value::Object(message));
    out.insert("text".to_string(), Value::String(text_of("text")));
    tl_value_result(Value::Object(out))
}

fn tl_op_own_task_reports(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |entry: &Value, key: &str| entry.get(key) == Some(&Value::Bool(true));
    let items = record.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let matched = !items.is_empty()
        && items.iter().all(|item| {
            flag(item, "senderTaskPresent")
                && !flag(item, "channelPresent")
                && flag(item, "senderIsAgent")
                && flag(item, "senderEqRecipient")
                && item.get("heldCount").and_then(Value::as_i64).unwrap_or(1) == 0
                && item.get("requesterCount").and_then(Value::as_i64).unwrap_or(1) == 0
        });
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn tl_op_failure_flags(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let reset_delay = record.get("resetDelayMs").cloned().unwrap_or(Value::Null);
    let reset_is_null = reset_delay.is_null();
    let mut out = Map::new();
    out.insert("resetDelayMs".to_string(), reset_delay);
    out.insert(
        "spent".to_string(),
        Value::Bool(flag("quiet") && reset_is_null && flag("isBalance")),
    );
    out.insert(
        "refused".to_string(),
        Value::Bool(text_of("causeCode") == "authentication"),
    );
    out.insert(
        "notOffered".to_string(),
        Value::Bool(text_of("causeCode") == "model_not_found" && text_of("provider") == "claude"),
    );
    out.insert("unlicensed".to_string(), Value::Bool(flag("isGeminiLicense")));
    out.insert(
        "usageLimit".to_string(),
        Value::Bool(text_of("causeCode") == "usage_limit"),
    );
    tl_value_result(Value::Object(out))
}

fn tl_op_track_subagents(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let running = flag("hasRunning");
    let has_turn = flag("turnsHasTurn");
    let (code, delete_agent) = if running == has_turn {
        ("noop", false)
    } else if running {
        ("add", false)
    } else {
        let size = record.get("turnsSize").and_then(Value::as_i64).unwrap_or(0);
        ("delete", size <= 1)
    };
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(code.to_string()));
    out.insert("deleteAgent".to_string(), Value::Bool(delete_agent));
    let mut wrapper = Map::new();
    wrapper.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(wrapper))
}

fn tl_op_apply_subagents_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    if !flag("messageFound") && !flag("runningHasTurn") && !flag("storedPresent") {
        out.insert("action".to_string(), Value::String("trackOnly".to_string()));
        out.insert("unreadKeys".to_string(), Value::Array(Vec::new()));
        out.insert("statesEqual".to_string(), Value::Bool(false));
    } else {
        out.insert("action".to_string(), Value::String("proceed".to_string()));
        let mut unread: Vec<Value> = Vec::new();
        if flag("noRunningForAgentThread")
            && let Some(items) = record.get("unreadCandidates").and_then(Value::as_array) {
                for item in items {
                    if item.get("background") == Some(&Value::Bool(true))
                        && item.get("status").and_then(Value::as_str) != Some("running")
                        && item.get("previousRunning") == Some(&Value::Bool(true))
                    {
                        unread.push(Value::String(
                            item.get("subagentId").and_then(Value::as_str).unwrap_or("").to_string(),
                        ));
                    }
                }
            }
        out.insert("unreadKeys".to_string(), Value::Array(unread));
        out.insert("statesEqual".to_string(), Value::Bool(flag("statesEqual")));
    }
    tl_value_result(Value::Object(out))
}

pub(super) fn tl_op_handle_delta(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let method = record.get("method").and_then(Value::as_str).unwrap_or("");
    let delta_non_blank = flag("deltaNonBlank");
    let mark_agent = method == "item/agentMessage/delta" && delta_non_blank && !flag("itemTypeCommentary");
    let reasoning_method = method.starts_with("item/reasoning/");
    let trace_kind = if reasoning_method || flag("itemTypeCommentary") {
        "reasoning"
    } else {
        "message"
    };
    let skip_empty_summary_part = method == "item/reasoning/summaryPartAdded" && flag("messageTextEmpty");
    let mut out = Map::new();
    out.insert("markAgent".to_string(), Value::Bool(mark_agent));
    out.insert("markAny".to_string(), Value::Bool(delta_non_blank));
    out.insert("traceKind".to_string(), Value::String(trace_kind.to_string()));
    out.insert(
        "skipEmptySummaryPart".to_string(),
        Value::Bool(skip_empty_summary_part),
    );
    tl_value_result(Value::Object(out))
}

fn tl_op_drop_retried_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let replaced_count = record.get("replacedCount").and_then(Value::as_f64).unwrap_or(0.0);
    let code = if !flag("retriedPresent") || flag("singleReplacement") {
        "earlyReturn"
    } else if !flag("threadIdPresent") || replaced_count == 0.0 {
        "noThreadOrEmpty"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    tl_value_result(Value::Object(out))
}

fn tl_op_codex_activity_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("childPresent") {
        "ignore"
    } else if flag("starts") && (flag("kindStarted") || !flag("hasChild")) {
        "setChild"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert("deleteChildAfter".to_string(), Value::Bool(!flag("starts")));
    tl_value_result(Value::Object(out))
}

fn tl_op_results_after_answer(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let count = record.get("deliveriesCount").and_then(Value::as_f64).unwrap_or(0.0);
    let mut result = false;
    if count > 0.0 && !flag("anyChannelId") && !flag("channelForThreadPresent") {
        result = true;
        if let Some(deliveries) = record.get("deliveries").and_then(Value::as_array) {
            for entry in deliveries {
                let ok = entry.get("requestFound") == Some(&Value::Bool(true))
                    && entry.get("turnInSnapshot") == Some(&Value::Bool(true))
                    && entry.get("laterAnswer") == Some(&Value::Bool(true));
                if !ok {
                    result = false;
                    break;
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("result".to_string(), Value::Bool(result));
    tl_value_result(Value::Object(out))
}

fn tl_op_drop_skipped_welcome(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let has_skipped = record.get("hasSkipped") == Some(&Value::Bool(true));
    let turn_id = record
        .get("turnId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut removed: Vec<Value> = Vec::new();
    if has_skipped
        && let Some(messages) = record.get("messages").and_then(Value::as_array) {
            let prefix = format!("{turn_id}:");
            for message in messages.iter().rev() {
                let message_id = message
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let author = message.get("author").and_then(Value::as_str).unwrap_or("");
                let own_notice = author == "system" && message_id.starts_with(&prefix);
                let own_reply = author == "assistant"
                    && (message.get("turnId").and_then(Value::as_str) == Some(turn_id.as_str())
                        || message.get("itemTurnId").and_then(Value::as_str) == Some(turn_id.as_str())
                        || message_id.starts_with(&prefix));
                if own_notice || own_reply {
                    removed.push(Value::String(message_id.to_string()));
                }
            }
        }
    let mut out = Map::new();
    out.insert("removedIds".to_string(), Value::Array(removed));
    tl_value_result(Value::Object(out))
}

fn tl_op_compaction_loop_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let loop_present = record.get("loopPresent") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("loopPresent".to_string(), Value::Bool(loop_present));
    tl_value_result(Value::Object(out))
}

fn tl_op_plan_step_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let previous_current = record.get("previousCurrent").cloned().unwrap_or(Value::Null);
    let plan_current = record.get("planCurrent").cloned().unwrap_or(Value::Null);
    let previous_total = record.get("previousTotal").cloned().unwrap_or(Value::Null);
    let plan_total = record.get("planTotal").cloned().unwrap_or(Value::Null);
    let emit_runtime = previous_current != plan_current || previous_total != plan_total;
    let mut out = Map::new();
    out.insert("emitRuntime".to_string(), Value::Bool(emit_runtime));
    tl_value_result(Value::Object(out))
}

fn tl_op_compaction_deadline_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let fire = flag("observedMatches") && flag("runningPresent");
    let mut out = Map::new();
    out.insert("fire".to_string(), Value::Bool(fire));
    tl_value_result(Value::Object(out))
}

fn tl_op_forget_agent_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent_id = record
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let texts = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|text| text.to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let matching = |entries_key: &str, id_key: &str, agent_key: &str| -> Vec<Value> {
        let mut matched: Vec<Value> = Vec::new();
        if let Some(entries) = record.get(entries_key).and_then(Value::as_array) {
            for entry in entries {
                if entry.get(agent_key).and_then(Value::as_str) == Some(agent_id.as_str()) {
                    matched.push(Value::String(
                        entry
                            .get(id_key)
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    ));
                }
            }
        }
        matched
    };
    let prefix = format!("{agent_id}\u{0}");
    let prefixed = |key: &str| -> Vec<Value> {
        texts(key)
            .into_iter()
            .filter(|entry| entry.starts_with(&prefix))
            .map(Value::String)
            .collect()
    };
    let mut out = Map::new();
    out.insert(
        "subagentThreadIds".to_string(),
        Value::Array(texts("subagentTurnIds").into_iter().map(Value::String).collect()),
    );
    out.insert(
        "waitingThreadIds".to_string(),
        Value::Array(matching("waitingThreads", "threadId", "agentId")),
    );
    out.insert("lastResultKeys".to_string(), Value::Array(prefixed("lastResultsKeys")));
    out.insert(
        "imageLimitedKeys".to_string(),
        Value::Array(prefixed("imageLimitedKeys")),
    );
    out.insert(
        "codexChildIds".to_string(),
        Value::Array(matching("codexChildren", "childId", "parentAgentId")),
    );
    out.insert(
        "stopNoteThreadIds".to_string(),
        Value::Array(matching("stopNotes", "threadId", "agentId")),
    );
    out.insert(
        "stoppedDeliveryIds".to_string(),
        Value::Array(matching("stoppedTaskDeliveries", "deliveryId", "agentId")),
    );
    tl_value_result(Value::Object(out))
}

fn tl_op_end_codex_child_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("parentFound") || flag("parentTurnRunning") {
        "ignore"
    } else if !flag("currentFound") {
        if flag("workingPresent") {
            "trackEmptyWorking"
        } else {
            "trackEmpty"
        }
    } else {
        "applySubagents"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    tl_value_result(Value::Object(out))
}

fn tl_op_teammate_background(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut works = false;
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        for entry in entries {
            if !flag_of(entry, "interim") {
                continue;
            }
            if let Some(requests) = entry.get("requests").and_then(Value::as_array) {
                for request_entry in requests {
                    if flag_of(request_entry, "senderIsAgent")
                        && flag_of(request_entry, "senderMatches")
                        && flag_of(request_entry, "senderTaskMatches")
                    {
                        works = true;
                    }
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("works".to_string(), Value::Bool(works));
    tl_value_result(Value::Object(out))
}

fn tl_op_handoff_counts(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let threshold = record
        .get("progressThreshold")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let limit = record
        .get("compactionLimit")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let mut actions: Vec<Value> = Vec::new();
    if let Some(turns) = record.get("turns").and_then(Value::as_array) {
        for entry in turns {
            if !flag_of(entry, "threadMatches")
                || !flag_of(entry, "clientMatches")
                || flag_of(entry, "isCompactionTurn")
            {
                actions.push(Value::Null);
                continue;
            }
            let tools_size = entry
                .get("toolsSinceSize")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let current_count = entry
                .get("handoffCompactions")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let new_count = if tools_size >= threshold {
                1.0
            } else {
                current_count + 1.0
            };
            let mut action = Map::new();
            action.insert("turnId".to_string(), entry.get("turnId").cloned().unwrap_or(Value::Null));
            action.insert("newCount".to_string(), Value::from(new_count));
            action.insert("stopLoop".to_string(), Value::Bool(new_count >= limit));
            actions.push(Value::Object(action));
        }
    }
    let mut out = Map::new();
    out.insert("actions".to_string(), Value::Array(actions));
    tl_value_result(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "recoveryReports" | "backgroundRecovery" | "requeueRecovery" => recovery::run(request),
        "errorNotification" => coarse::error_notification(&request),
        "finishCheckOutcome" => coarse::finish_check_outcome(&request),
        "noAnswerReplays" => coarse::no_answer_replays(&request),
        "handoffCounts" => tl_op_handoff_counts(&request),
        "teammateWorksInBackground" => tl_op_teammate_background(&request),
        "endCodexChildDecision" => tl_op_end_codex_child_decision(&request),
        "forgetAgentPlan" => tl_op_forget_agent_plan(&request),
        "compactionDeadlineGuard" => tl_op_compaction_deadline_guard(&request),
        "planStepDecision" => tl_op_plan_step_decision(&request),
        "compactionLoopGuard" => tl_op_compaction_loop_guard(&request),
        "codexActivityDecision" => tl_op_codex_activity_decision(&request),
        "resultsAfterAnswer" => tl_op_results_after_answer(&request),
        "dropSkippedWelcome" => tl_op_drop_skipped_welcome(&request),
        "dropRetriedDecision" => tl_op_drop_retried_decision(&request),
        "handleDelta" => tl_op_handle_delta(&request),
        "applySubagentsDecision" => tl_op_apply_subagents_decision(&request),
        "loopStopMessage" => tl_op_loop_stop_message(&request),
        "noAnswerNotice" => tl_op_no_answer_notice(&request),
        "ownTaskReports" => tl_op_own_task_reports(&request),
        "failureFlags" => tl_op_failure_flags(&request),
        "trackSubagents" => tl_op_track_subagents(&request),
        "quietEndCheck" => tl_op_quiet_end_check(&request),
        "keepBounded" => tl_op_keep_bounded(&request),
        "safetyBlockText" => tl_op_safety_block_text(&request),
        "answeredRequestTurn" => tl_op_answered_request_turn(&request),
        "startedTaskReports" => tl_op_started_task_reports(&request),
        "turnFailureNotice" => tl_op_turn_failure_notice(&request),
        "keepNewest" => tl_op_keep_newest(&request),
        "turnMessageFields" => tl_op_turn_message_fields(&request),
        "modelAtCapacity" => {
            let details = field_str(&request, "details");
            bool_result(
                field_str(&request, "codexErrorInfo") == Some("serverOverloaded")
                    || details.is_some_and(|text| contains_phrase(text, "model is at capacity")),
            )
        }
        "failedTurnImages" => {
            let deliveries = request
                .get("deliveries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut paths: Vec<Value> = Vec::new();
            for delivery in deliveries {
                if field_str(delivery, "senderKind") != Some("user") {
                    continue;
                }
                let attachments = delivery
                    .get("attachments")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                for attachment in attachments {
                    if field_str(attachment, "kind") == Some("image") {
                        let path = field_str(attachment, "path").ok_or_else(|| "invalidRequest".to_string())?;
                        paths.push(Value::String(path.to_string()));
                    }
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(paths));
            Ok(Value::Object(result))
        }
        "carriesHandoff" => {
            let texts = request.get("texts").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(
                texts
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|text| text.starts_with(HANDOFF_START)),
            )
        }
        "isRefusedGeminiToken" => bool_result(
            field_str(&request, "provider") == Some("antigravity")
                && contains_phrase(
                    field_str(&request, "message").unwrap_or(""),
                    "request had invalid authentication credentials",
                ),
        ),
        "isStreamingDelta" => bool_result(matches!(
            field_str(&request, "method"),
            Some(
                "item/reasoning/summaryTextDelta"
                    | "item/reasoning/textDelta"
                    | "item/reasoning/summaryPartAdded"
                    | "item/agentMessage/delta"
            )
        )),
        "teammateReply" => bool_result(
            field_str(&request, "senderKind") == Some("agent")
                && field_str(&request, "replyToMessageId").is_some_and(|id| !id.is_empty()),
        ),
        "isNoReplyNote" => bool_result(
            field_str(&request, "senderKind") == Some("agent")
                && field_bool(&request, "expectsReplyFalse")
                && field_bool(&request, "replyToNotNull")
                && field_str(&request, "text") == Some(NO_REPLY_NOTE),
        ),
        "isRepeatedWork" => {
            let kind = field_str(&request, "type");
            if matches!(kind, Some("userMessage") | Some("reasoning") | Some("contextCompaction")) {
                return bool_result(false);
            }
            if kind != Some("agentMessage") {
                return bool_result(true);
            }
            if field_bool(&request, "failureReport") {
                return bool_result(false);
            }
            bool_result(field_str(&request, "phase") != Some("commentary") && has_text(field_str(&request, "text")))
        }
        "isEmptyAnswer" => bool_result(
            field_str(&request, "type") == Some("agentMessage")
                && field_str(&request, "phase") != Some("commentary")
                && !has_text(field_str(&request, "text")),
        ),
        "isReplyAnswer" => {
            let message = parse_msg(request.get("message").ok_or_else(|| "invalidRequest".to_string())?)?;
            bool_result(
                message.author == "assistant"
                    && message.item_type.as_deref() == Some("final_answer")
                    && message.status.as_deref() == Some("completed")
                    && !js_trim(&message.text).is_empty(),
            )
        }
        "showsOutput" => {
            let message = parse_msg(request.get("message").ok_or_else(|| "invalidRequest".to_string())?)?;
            bool_result(
                message.author != "user"
                    && message.item_type.as_deref() != Some("commentary")
                    && (!js_trim(&message.text).is_empty()
                        || message.has_attachments
                        || message.has_image
                        || message.has_video
                        || message.has_question
                        || message.has_ui),
            )
        }
        "subagentStates" => {
            let subagents = request
                .get("subagents")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let states: Vec<String> = subagents
                .iter()
                .map(|subagent| {
                    format!(
                        "{}:{}",
                        field_str(subagent, "id").unwrap_or(""),
                        field_str(subagent, "status").unwrap_or("")
                    )
                })
                .collect();
            string_result(states.join("\n"))
        }
        "endedTaskReportNote" => {
            let reason = field_str(&request, "reason").unwrap_or_else(|| field_str(&request, "fallback").unwrap_or(""));
            let sliced = slice_chars(reason, ENDED_TASK_REPORT_REASON_LIMIT);
            string_result(
                [
                    "Status: blocked".to_string(),
                    format!("Result: OpenBot note, not written by this teammate: the task for this request ended, but the teammate's turn that read its result ended before the teammate answered. {sliced}"),
                    "Evidence: none".to_string(),
                    "Unblock: The teammate's chat has the task result. Send the request again if you still need the answer.".to_string(),
                ]
                .join("\n"),
            )
        }
        "noResultNote" => no_result_note(&request),
        "dropPlaceholderAnswers" => {
            let messages = parse_messages(&request)?;
            let turn_id = field_str(&request, "turnId").unwrap_or("").to_string();
            let drops_filler = field_bool(&request, "dropsFillerWords");
            let dropped: Vec<usize> = messages
                .iter()
                .enumerate()
                .filter(|(_, message)| {
                    message.author == "assistant"
                        && message.turn_id.as_deref() == Some(turn_id.as_str())
                        && !matches!(
                            message.item_type.as_deref(),
                            Some("commentary") | Some("question_prompt") | Some("plan") | Some("subagents")
                        )
                        && !message.has_attachments
                        && !message.has_image
                        && !message.has_video
                        && !js_trim(&message.text).is_empty()
                        && (!message.has_letter_number || (drops_filler && message.is_filler))
                })
                .map(|(index, _)| index)
                .collect();
            dropped_indices(&dropped)
        }
        "dropEmptyAttempts" => {
            let messages = parse_messages(&request)?;
            let turn_id = field_str(&request, "turnId").unwrap_or("").to_string();
            let dropped: Vec<usize> = messages
                .iter()
                .enumerate()
                .filter(|(_, message)| {
                    let effective = if message.item_type.as_deref() == Some("final_answer") {
                        Some("agentMessage")
                    } else {
                        message.item_type.as_deref()
                    };
                    is_empty_attempt(message, &turn_id, effective)
                })
                .map(|(index, _)| index)
                .collect();
            dropped_indices(&dropped)
        }
        "isEmptyAttemptText" => {
            let turn_id = field_str(&request, "turnId").unwrap_or("").to_string();
            let message_value = request.get("message").cloned().unwrap_or(Value::Null);
            if message_value.is_null() {
                return bool_result(false);
            }
            let message = parse_msg(&message_value)?;
            bool_result(is_empty_attempt(&message, &turn_id, message.item_type.as_deref()))
        }
        "codeModeOpenBotTool" => {
            let call = request.get("call").cloned().unwrap_or(Value::Null);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                code_mode_tool(&call).map(Value::String).unwrap_or(Value::Null),
            );
            Ok(Value::Object(result))
        }
        "keepsNarration" => {
            if field_str(&request, "threadType").is_none() {
                return bool_result(false);
            }
            if let Some(tool) = field_str(&request, "openBotTool") {
                return bool_result(NARRATION_KEEPING_TOOLS.contains(&tool));
            }
            if field_str(&request, "threadType") != Some("toolCall") || field_str(&request, "name") != Some("execute") {
                return bool_result(false);
            }
            if !field_bool(&request, "completed") {
                return bool_result(true);
            }
            let calls = request.get("calls").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(
                !calls.is_empty()
                    && calls.iter().all(|call| {
                        code_mode_tool(call).is_some_and(|tool| NARRATION_KEEPING_TOOLS.contains(&tool.as_str()))
                    }),
            )
        }
        "channelNoteStep" => {
            let step: Option<&str> = if field_str(&request, "threadType").is_none() || !field_bool(&request, "isToolItem") {
                None
            } else if field_str(&request, "openBotTool") == Some("channel_result") {
                Some("result")
            } else if field_str(&request, "threadType") != Some("toolCall") {
                Some("other")
            } else {
                let name = field_str(&request, "name").unwrap_or("");
                if name == "execute" {
                    match field_str(&request, "code") {
                        None => None,
                        Some("") => None,
                        Some(code) => Some(if code_has_channel_result(code) { "result" } else { "other" }),
                    }
                } else if !ends_with_prefixed(name, "tool_call") && !ends_with_prefixed(name, "use_tool") {
                    Some(if ends_with_prefixed(name, "channel_result") { "result" } else { "other" })
                } else {
                    match field_str(&request, "called") {
                        None => None,
                        Some(called) => {
                            Some(if ends_with_prefixed(called, "channel_result") { "result" } else { "other" })
                        }
                    }
                }
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                step.map(|text| Value::String(text.to_string())).unwrap_or(Value::Null),
            );
            Ok(Value::Object(result))
        }
        "isUserReactionCall" => bool_result(
            field_bool(&request, "hasThreadItem") && field_str(&request, "openBotTool") == Some("react_to_user_message"),
        ),
        "writesFiles" => bool_result(
            field_str(&request, "type") == Some("fileChange")
                || (field_str(&request, "type") == Some("toolCall")
                    && matches!(field_str(&request, "toolKind"), Some("edit") | Some("delete") | Some("move"))),
        ),
        "commandLine" => string_result(
            field_str(&request, "command")
                .or_else(|| field_str(&request, "argumentsCommand"))
                .unwrap_or("")
                .to_string(),
        ),
        "runsCommand" => bool_result(
            field_str(&request, "type") == Some("commandExecution")
                || (field_str(&request, "type") == Some("toolCall") && field_str(&request, "toolKind") == Some("execute")),
        ),
        "replaysStartedResult" => bool_result(
            field_bool(&request, "restartedResult")
                && field_bool(&request, "hasRestartedTurnId")
                && field_bool(&request, "answeredRequestNotNull"),
        ),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_turn_lifecycle_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn keep_bounded_preserves_utf8_and_caps_limit() {
        let res = run(json!({
            "op": "keepBounded",
            "entries": [["a", "uno"], ["b", "dos"]],
            "key": "c",
            "value": "tres-ñ",
            "limit": 2
        })).unwrap();
        let entries = res["value"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1][0], "c");
        assert_eq!(entries[1][1], "tres-ñ");
    }
}
