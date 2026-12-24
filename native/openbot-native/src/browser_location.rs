use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn bl_op_ask_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("decisionMatches") {
        "replayDecision"
    } else if flag("pendingMatches") {
        "queuePending"
    } else if flag("alwaysAllowed") {
        "autoAllow"
    } else {
        "promptNew"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bl_op_decide_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("stateFound") || !flag("pendingMatches") {
        "ignore"
    } else if !flag("allowed") || !flag("alwaysOwnerPresent") {
        "settleOnly"
    } else {
        "alwaysAllow"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "decideDecision" => bl_op_decide_decision(&request),
        "askDecision" => bl_op_ask_decision(&request),
        "alwaysKey" => {
            let owner = field_str(&request, "owner").ok_or_else(|| "invalidRequest".to_string())?;
            let origin = field_str(&request, "origin").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(format!("{owner}\n{origin}")),
            );
            Ok(Value::Object(result))
        }
        "owner" => {
            let agent = field_opt_str(&request, "agentId").ok_or_else(|| "invalidRequest".to_string())?;
            let thread = field_opt_str(&request, "threadId").ok_or_else(|| "invalidRequest".to_string())?;
            let value: Option<String> = match agent {
                Some(id) => Some(format!("agent:{id}")),
                None => thread.map(|id| format!("thread:{id}")),
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "origin" => {
            let protocol = field_opt_str(&request, "protocol").ok_or_else(|| "invalidRequest".to_string())?;
            let origin = field_opt_str(&request, "origin").ok_or_else(|| "invalidRequest".to_string())?;
            let value: Option<String> = match (protocol.as_deref(), origin) {
                (Some("http:"), Some(text)) | (Some("https:"), Some(text)) => Some(text),
                _ => None,
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_location_v1(input: *const c_char) -> *mut c_char {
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
    fn handles_browser_location_owner_and_origin() {
        let owner = run(json!({ "op": "owner", "agentId": "a1", "threadId": "t1" })).expect("owner");
        assert_eq!(owner["value"], "agent:a1");

        let origin = run(json!({ "op": "origin", "protocol": "https:", "origin": "https://example.com" })).expect("origin");
        assert_eq!(origin["value"], "https://example.com");
    }
}
