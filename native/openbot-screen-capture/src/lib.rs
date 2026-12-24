use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn decision_object(request: Option<Value>, message: Option<String>) -> Value {
    let mut result = Map::new();
    let stored_request = match request {
        Some(value) => value,
        None => Value::Null,
    };
    let stored_message = match message {
        Some(text) => Value::String(text),
        None => Value::Null,
    };
    result.insert("request".to_string(), stored_request);
    result.insert("message".to_string(), stored_message);
    Value::Object(result)
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn failure_message(target: &str) -> String {
    let needed = if target == "window" { "windowId" } else { "region" };
    format!("{target} needs {needed}.")
}

fn screen_request(target: &str, display: Option<&str>, window: Option<&str>, region: Option<&Value>) -> Value {
    let mut out = Map::new();
    out.insert("target".to_string(), Value::String(target.to_string()));
    match target {
        "screen" => {
            if let Some(value) = display.filter(|text| !text.is_empty()) {
                out.insert("displayId".to_string(), Value::String(value.to_string()));
            }
            decision_object(Some(Value::Object(out)), None)
        }
        "window" => match window.filter(|text| !text.is_empty()) {
            Some(value) => {
                out.insert("windowId".to_string(), Value::String(value.to_string()));
                decision_object(Some(Value::Object(out)), None)
            }
            None => decision_object(None, Some(failure_message(target))),
        },
        "region" => match region.filter(|value| value.is_object()) {
            Some(value) => {
                out.insert("region".to_string(), value.clone());
                decision_object(Some(Value::Object(out)), None)
            }
            None => decision_object(None, Some(failure_message(target))),
        },
        _ => decision_object(None, Some(failure_message(target))),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "screenCaptureRequest" => {
            let target = field_str(&request, "target").ok_or_else(|| "invalidRequest".to_string())?;
            let display = request.get("displayId").and_then(Value::as_str);
            let window = request.get("windowId").and_then(Value::as_str);
            let region = request.get("region").filter(|value| !value.is_null());
            value_result(screen_request(target, display, window, region))
        }
        "captureNeeds" => {
            let target = field_str(&request, "target").ok_or_else(|| "invalidRequest".to_string())?;
            let needed = if target == "window" { "windowId" } else { "region" };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(needed.to_string()));
            Ok(Value::Object(result))
        }
        "isScreenTarget" => {
            let target = field_str(&request, "target").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(target == "screen"));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_screen_capture_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_screen_capture_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
