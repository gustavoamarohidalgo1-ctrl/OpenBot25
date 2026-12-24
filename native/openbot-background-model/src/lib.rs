use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_index(request: &Value, field: &str) -> Result<i64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn optional_price(request: &Value, field: &str) -> Result<Option<f64>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number.as_f64().map(Some).ok_or_else(invalid),
        Some(_) => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn string_array(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn background_model(request: &Value) -> Result<Value, String> {
    let own_index = required_index(request, "ownIndex")?;
    let smaller_index = required_index(request, "smallerIndex")?;
    let same_id = required_bool(request, "sameId")?;
    let own_price = optional_price(request, "ownPrice")?;
    let smaller_price = optional_price(request, "smallerPrice")?;
    let kind = if own_index < 0 {
        "none"
    } else if smaller_index < 0 || same_id {
        "own"
    } else {
        match (own_price, smaller_price) {
            (Some(own_value), Some(smaller_value)) if smaller_value < own_value => "smaller",
            _ => "own",
        }
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(result))
}

fn with_background_effort(request: &Value) -> Result<Value, String> {
    let configurable = required_bool(request, "configurable")?;
    let efforts = string_array(request, "efforts")?;
    let supported = string_array(request, "supportedEfforts")?;
    let mut result = Map::new();
    if !configurable {
        result.insert("kind".to_string(), Value::String("same".to_string()));
        return Ok(Value::Object(result));
    }
    let effort = efforts
        .iter()
        .find(|candidate| candidate.as_str() != "none" && supported.iter().any(|value| value == *candidate));
    match effort {
        Some(found) => {
            result.insert("kind".to_string(), Value::String("effort".to_string()));
            result.insert("effort".to_string(), Value::String(found.clone()));
        }
        None => {
            result.insert("kind".to_string(), Value::String("same".to_string()));
        }
    }
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "backgroundModel" => background_model(&request),
        "withBackgroundEffort" => with_background_effort(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_background_model_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_background_model_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
