use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn json_string_length(text: &str) -> usize {
    let mut length = 2usize;
    for value in text.chars() {
        length += match value {
            '"' | '\\' | '\u{0008}' | '\u{000c}' | '\n' | '\r' | '\t' => 2,
            value if (value as u32) < 0x20 => 6,
            value => value.len_utf16(),
        };
    }
    length
}

fn stringified_exceeds(text: &str, limit: f64) -> bool {
    (json_string_length(text) as f64) > limit
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "stringifiedExceeds" => {
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(stringified_exceeds(value, limit))
        }
        "jsonStringLength" => {
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(json_string_length(value) as i64));
            Ok(Value::Object(result))
        }
        "boundedJsonExceeds" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(js_json_length(value) as f64 > limit),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn js_number_length(number: &serde_json::Number) -> usize {
    let rendered = match number.as_i64() {
        Some(integer) => integer.to_string(),
        None => match number.as_u64() {
            Some(unsigned) => unsigned.to_string(),
            None => number
                .as_f64()
                .map(|value| value.to_string())
                .unwrap_or_default(),
        },
    };
    rendered.len()
}

fn js_json_length(value: &Value) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(flag) => {
            if *flag {
                4
            } else {
                5
            }
        }
        Value::Number(number) => js_number_length(number),
        Value::String(text) => json_string_length(text),
        Value::Array(items) => {
            let mut length = 2usize;
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    length += 1;
                }
                length += js_json_length(item);
            }
            length
        }
        Value::Object(map) => {
            let mut length = 2usize;
            for (index, (key, entry)) in map.iter().enumerate() {
                if index > 0 {
                    length += 1;
                }
                length += json_string_length(key) + 1 + js_json_length(entry);
            }
            length
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_model_text_cut_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_model_text_cut_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
