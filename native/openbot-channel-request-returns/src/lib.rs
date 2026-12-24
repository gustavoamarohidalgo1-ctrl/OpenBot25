use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const ANSWER_CHARACTERS: usize = 90_000;
const ERROR_CHARACTERS: usize = 2_000;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn slice_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn returned_state(request: &Value) -> Result<Value, String> {
    let parent = nullable_string_field(request, "parentTaskId")?;
    let state = string_field(request, "state")?;
    let returned = parent.is_none()
        && matches!(state.as_str(), "completed" | "failed" | "cancelled" | "paused");
    let mut result = Map::new();
    result.insert("returned".to_string(), Value::Bool(returned));
    Ok(Value::Object(result))
}

fn moved_to_open_task(request: &Value) -> Result<Value, String> {
    let state = string_field(request, "state")?;
    let owner = nullable_string_field(request, "ownerAgentId")?;
    let request_task = nullable_string_field(request, "requestTaskId")?;
    let task_id = string_field(request, "taskId")?;
    let moved = state == "cancelled"
        && owner.is_none()
        && request_task.is_some()
        && request_task.as_deref() != Some(task_id.as_str());
    let mut result = Map::new();
    result.insert("moved".to_string(), Value::Bool(moved));
    Ok(Value::Object(result))
}

fn return_key(request: &Value) -> Result<Value, String> {
    let task_id = string_field(request, "taskId")?;
    let revision = match request.get("revision") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if !revision.is_finite() || revision.fract() != 0.0 {
        return Err(invalid());
    }
    let state = string_field(request, "state")?;
    let revision_text = if revision == revision.trunc() && revision.abs() < 9_007_199_254_740_992.0 {
        format!("{}", revision as i64)
    } else {
        format!("{revision}")
    };
    let mut result = Map::new();
    result.insert(
        "key".to_string(),
        Value::String(format!("channel-request-result:{task_id}:{revision_text}:{state}")),
    );
    Ok(Value::Object(result))
}

fn return_text(request: &Value) -> Result<Value, String> {
    let state = string_field(request, "state")?;
    let channel_id = string_field(request, "channelId")?;
    let channel_name = string_field(request, "channelName")?;
    let answer = nullable_string_field(request, "answerText")?;
    let reason_raw = nullable_string_field(request, "errorText")?;
    let origin = format!(
        "Channel: {channel_name} ({channel_id}). This answers your openbot.send_to_channel request."
    );
    let text = if state == "completed" {
        let trimmed = answer.as_deref().map(trim_js_ascii).unwrap_or("");
        let body = if trimmed.is_empty() {
            "The member finished without a written result.".to_string()
        } else {
            slice_chars(trimmed, ANSWER_CHARACTERS)
        };
        format!("{origin}\n{body}")
    } else if state == "paused" {
        let reason = reason_raw
            .as_deref()
            .map(|value| slice_chars(trim_js_ascii(value), ERROR_CHARACTERS))
            .unwrap_or_default();
        let result_line = format!(
            "Result: OpenBot note, not written by this member: the channel task stopped before it finished. {reason}"
        );
        format!(
            "{origin}\nStatus: paused\n{}\nNext: Do not send the request again. A person can continue the task in the channel, and its result then comes back here.",
            trim_js_ascii(&result_line)
        )
    } else {
        let verb = if state == "failed" { "failed" } else { "was cancelled" };
        let reason = reason_raw
            .as_deref()
            .map(|value| slice_chars(trim_js_ascii(value), ERROR_CHARACTERS))
            .unwrap_or_default();
        let result_line = format!(
            "Result: OpenBot note, not written by this member: the channel task {verb} before it finished. {reason}"
        );
        format!(
            "{origin}\nStatus: blocked\n{}\nUnblock: Read the channel, then send the request again if you still need the result.",
            trim_js_ascii(&result_line)
        )
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "returnedState" => returned_state(&request),
        "movedToOpenTask" => moved_to_open_task(&request),
        "returnKey" => return_key(&request),
        "returnText" => return_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_request_returns_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_request_returns_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
