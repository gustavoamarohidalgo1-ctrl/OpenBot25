use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn is_network_failure(codes: &[Option<String>], fetch_failed: bool) -> bool {
    if fetch_failed {
        return true;
    }
    codes.iter().flatten().any(|code| matches!(code.as_str(), "ECONNREFUSED" | "ECONNRESET" | "ENOTFOUND" | "EAI_AGAIN" | "ETIMEDOUT" | "EHOSTUNREACH"))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "networkFailure" => {
            let raw_codes = request.get("codes").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let mut codes = Vec::new();
            for item in raw_codes {
                match item {
                    Value::Null => codes.push(None),
                    Value::String(value) => codes.push(Some(value.clone())),
                    _ => return Err("invalidRequest".to_string()),
                }
            }
            let fetch_failed = field_bool(&request, "fetchFailed").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_network_failure(&codes, fetch_failed))
        }
        "firstCode" => {
            let raw_codes = request.get("codes").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let mut codes = Vec::new();
            for item in raw_codes {
                match item {
                    Value::Null => codes.push(None),
                    Value::String(value) => codes.push(Some(value.clone())),
                    _ => return Err("invalidRequest".to_string()),
                }
            }
            let first = codes.into_iter().flatten().next().unwrap_or_default();
            string_result(first)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_network_failure_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_network_failure_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
