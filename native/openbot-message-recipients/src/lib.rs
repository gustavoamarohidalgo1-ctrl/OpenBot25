use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn recipients(value: &Value, identifier_limit: f64, recipients_limit: f64) -> Value {
    let max_count = recipients_limit.max(0.0) as usize;
    let identifier_max = identifier_limit.max(0.0) as usize;
    let mut out: Vec<Value> = Vec::new();
    let Some(map) = value.as_object() else {
        return Value::Array(out);
    };
    let Some(ids) = map.get("recipientAgentIds").and_then(Value::as_array) else {
        return Value::Array(out);
    };
    for entry in ids {
        if out.len() >= max_count {
            break;
        }
        let Some(text) = entry.as_str() else {
            continue;
        };
        let length = text.chars().count();
        if length == 0 || length > identifier_max {
            continue;
        }
        out.push(Value::String(text.to_string()));
    }
    Value::Array(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "messageRecipientsFilter" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let identifier_limit = request
                .get("identifierLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let recipients_limit = request
                .get("recipientsLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(recipients(value, identifier_limit, recipients_limit))
        }
        "messageRecipientsFromText" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let identifier_limit = request
                .get("identifierLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let recipients_limit = request
                .get("recipientsLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            match serde_json::from_str::<Value>(text) {
                Ok(parsed) => value_result(recipients(&parsed, identifier_limit, recipients_limit)),
                Err(_) => Err("invalidRequest".to_string()),
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_message_recipients_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_message_recipients_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
