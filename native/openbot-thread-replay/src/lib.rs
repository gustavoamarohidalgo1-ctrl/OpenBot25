mod projection;

use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
}

fn string_list(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn provider_session(request: &Value) -> Result<Value, String> {
    let providers = string_list(request, "providers")?;
    let Some(record) = request.get("record").and_then(Value::as_object) else {
        return object_or_null_result(None);
    };
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    let provider = text("provider");
    let state = text("state");
    let resume = record.get("resumeCursor");
    let valid = text("id").is_some()
        && text("threadId").is_some()
        && provider.is_some_and(|candidate| providers.iter().any(|allowed| allowed == candidate))
        && text("externalSessionId").is_some()
        && text("model").is_some()
        && text("effort").is_some()
        && matches!(state, Some("active" | "inactive" | "failed"))
        && text("createdAt").is_some()
        && text("updatedAt").is_some()
        && matches!(resume, Some(Value::String(_)) | Some(Value::Null));
    if !valid {
        return object_or_null_result(None);
    }
    let mut out = Map::new();
    for key in [
        "id",
        "threadId",
        "provider",
        "externalSessionId",
        "model",
        "effort",
        "state",
        "createdAt",
        "updatedAt",
    ] {
        out.insert(key.to_string(), Value::String(text(key).unwrap_or_default().to_string()));
    }
    out.insert(
        "resumeCursor".to_string(),
        resume.cloned().unwrap_or(Value::Null),
    );
    object_or_null_result(Some(out))
}

fn summary_value(request: &Value) -> Result<Value, String> {
    let Some(record) = request.get("record").and_then(Value::as_object) else {
        return object_or_null_result(None);
    };
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    let through = record.get("throughMessageId");
    let valid = text("id").is_some()
        && text("threadId").is_some()
        && matches!(through, Some(Value::String(_)) | Some(Value::Null))
        && text("text").is_some()
        && matches!(record.get("estimatedTokens"), Some(Value::Number(_)))
        && text("createdAt").is_some();
    if !valid {
        return object_or_null_result(None);
    }
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(text("id").unwrap_or_default().to_string()));
    out.insert(
        "threadId".to_string(),
        Value::String(text("threadId").unwrap_or_default().to_string()),
    );
    out.insert("throughMessageId".to_string(), through.cloned().unwrap_or(Value::Null));
    out.insert("text".to_string(), Value::String(text("text").unwrap_or_default().to_string()));
    out.insert(
        "estimatedTokens".to_string(),
        record.get("estimatedTokens").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "createdAt".to_string(),
        Value::String(text("createdAt").unwrap_or_default().to_string()),
    );
    object_or_null_result(Some(out))
}

fn turn_session_ids(request: &Value) -> Result<Value, String> {
    let nested = request
        .get("value")
        .and_then(Value::as_object)
        .and_then(|record| record.get("turnProviderSessionIds"))
        .and_then(Value::as_object);
    let mut pairs = Vec::new();
    if let Some(record) = nested {
        for (turn_id, session_id) in record {
            match session_id {
                Value::Null => pairs.push(Value::Array(vec![Value::String(turn_id.clone()), Value::Null])),
                Value::String(text) => pairs.push(Value::Array(vec![
                    Value::String(turn_id.clone()),
                    Value::String(text.clone()),
                ])),
                _ => {}
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(pairs));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "providerSession" => provider_session(&request),
        "summary" => summary_value(&request),
        "turnSessionIds" => turn_session_ids(&request),
        "threadProjection" => projection::plan(&request),
        "threadProjectionSnapshot" => projection::plan_snapshot(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_replay_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_replay_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
