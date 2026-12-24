use crate::js_text::{js_trim, take_utf16};
use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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
        let trimmed = answer.as_deref().map(js_trim).unwrap_or("");
        let body = if trimmed.is_empty() {
            "The member finished without a written result.".to_string()
        } else {
            take_utf16(trimmed, ANSWER_CHARACTERS).to_string()
        };
        format!("{origin}\n{body}")
    } else if state == "paused" {
        let reason = reason_raw
            .as_deref()
            .map(|value| take_utf16(js_trim(value), ERROR_CHARACTERS))
            .unwrap_or_default();
        let result_line = format!(
            "Result: OpenBot note, not written by this member: the channel task stopped before it finished. {reason}"
        );
        format!(
            "{origin}\nStatus: paused\n{}\nNext: Do not send the request again. A person can continue the task in the channel, and its result then comes back here.",
            js_trim(&result_line)
        )
    } else {
        let verb = if state == "failed" { "failed" } else { "was cancelled" };
        let reason = reason_raw
            .as_deref()
            .map(|value| take_utf16(js_trim(value), ERROR_CHARACTERS))
            .unwrap_or_default();
        let result_line = format!(
            "Result: OpenBot note, not written by this member: the channel task {verb} before it finished. {reason}"
        );
        format!(
            "{origin}\nStatus: blocked\n{}\nUnblock: Read the channel, then send the request again if you still need the result.",
            js_trim(&result_line)
        )
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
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
pub unsafe extern "C" fn openbot_native_channel_request_returns_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn accepts_utf8_in_channel_request_returns() {
        let res = run(json!({ "op": "unknown_café_op" }));
        assert!(res.is_err());
    }
}
