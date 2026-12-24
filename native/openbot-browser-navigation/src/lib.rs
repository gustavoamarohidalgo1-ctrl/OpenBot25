use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_number(value: &Value, key: &str) -> Result<Number, String> {
    match value.get(key) {
        Some(Value::Number(number)) => Ok(number.clone()),
        _ => Err(invalid()),
    }
}

fn js_number_text(number: &Number) -> Result<String, String> {
    let value = number.as_f64().ok_or_else(invalid)?;
    if !value.is_finite() || value.abs() >= 1e21 {
        return Err(invalid());
    }
    if value == 0.0 {
        return Ok("0".to_string());
    }
    Ok(number.to_string())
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

fn nth_text(request: &Value) -> Result<String, String> {
    match request.get("nth") {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::Number(number)) => Ok(format!(" nth={}", js_number_text(number)?)),
        Some(_) => Err(invalid()),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "describeTarget" => {
            let kind = field_str(&request, "kind").ok_or_else(invalid)?;
            let value = match kind {
                "ref" => {
                    let reference = field_str(&request, "ref").ok_or_else(invalid)?;
                    let revision = field_number(&request, "revision")?;
                    format!("ref {}@{}", reference, js_number_text(&revision)?)
                }
                "role" => {
                    let role = field_str(&request, "role").ok_or_else(invalid)?;
                    let name_part = match request.get("name") {
                        None | Some(Value::Null) => String::new(),
                        Some(Value::String(name)) if !name.is_empty() => format!(" \u{201C}{name}\u{201D}"),
                        Some(Value::String(_)) => String::new(),
                        Some(_) => return Err(invalid()),
                    };
                    format!("role {role}{name_part}{}", nth_text(&request)?)
                }
                "text" => {
                    let text = field_str(&request, "text").ok_or_else(invalid)?;
                    format!("text \u{201C}{text}\u{201D}{}", nth_text(&request)?)
                }
                "css" => {
                    let selector = field_str(&request, "selector").ok_or_else(invalid)?;
                    format!("css {selector}{}", nth_text(&request)?)
                }
                "point" => {
                    let x = field_number(&request, "x")?;
                    let y = field_number(&request, "y")?;
                    format!("point {},{}", js_number_text(&x)?, js_number_text(&y)?)
                }
                _ => return Err(invalid()),
            };
            string_result(value)
        }
        "committedTimeout" => {
            let result = field_bool(&request, "isTimeoutError").unwrap_or(false)
                && field_bool(&request, "committed").unwrap_or(false);
            bool_result(result)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_navigation_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_navigation_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
