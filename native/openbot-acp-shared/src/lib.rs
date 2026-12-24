use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const START_MODELS_PARAM: &str = "openbotStartModels";

fn is_record(value: &Value) -> bool {
    matches!(value, Value::Object(_))
}

fn record_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        _ => None,
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "withStartModels" => {
            let mut map = match request.get("params") {
                Some(Value::Object(existing)) => existing.clone(),
                _ => Map::new(),
            };
            map.insert(START_MODELS_PARAM.to_string(), Value::Bool(true));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(map));
            Ok(Value::Object(result))
        }
        "isToolNamespace" => {
            let value = request.get("value").cloned().unwrap_or(Value::Null);
            let valid = is_record(&value)
                && record_get(&value, "type") == Some(&Value::String("namespace".to_string()))
                && matches!(record_get(&value, "name"), Some(Value::String(_)))
                && matches!(record_get(&value, "tools"), Some(Value::Array(tools)) if tools.iter().all(|tool| {
                    is_record(tool)
                        && record_get(tool, "type") == Some(&Value::String("function".to_string()))
                        && matches!(record_get(tool, "name"), Some(Value::String(_)))
                        && matches!(record_get(tool, "inputSchema"), Some(Value::Object(_)))
                }));
            let mut result = Map::new();
            result.insert("result".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_acp_shared_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_acp_shared_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
