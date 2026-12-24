use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn collect_parts(value: &Value, keys: &[String], depth: usize, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_parts(item, keys, depth + 1, out);
            }
        }
        Value::Object(map) => {
            for key in keys {
                let mut nested: Vec<String> = Vec::new();
                if let Some(child) = map.get(key) {
                    collect_parts(child, keys, depth + 1, &mut nested);
                }
                if !nested.is_empty() {
                    out.extend(nested);
                    return;
                }
            }
        }
        _ => {}
    }
}

fn result_parts(value: &Value, keys: &[String]) -> Value {
    let mut parts: Vec<String> = Vec::new();
    collect_parts(value, keys, 0, &mut parts);
    Value::Array(
        parts
            .into_iter()
            .map(Value::String)
            .collect::<Vec<Value>>(),
    )
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "resultPartsAll" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let keys_value = request
                .get("keys")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut keys: Vec<String> = Vec::new();
            for item in keys_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                keys.push(text.to_string());
            }
            let mut result = Map::new();
            result.insert("value".to_string(), result_parts(value, &keys));
            Ok(Value::Object(result))
        }
        "reportedErrorAll" => {
            let part = request
                .get("part")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(reported_error(part, limit)));
            Ok(Value::Object(result))
        }
        "boundedTruncate" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let tail = request.get("tail").and_then(Value::as_bool).unwrap_or(false);
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            let stored = match bounded_truncate(text, tail, limit) {
                Some(value) => Value::String(value),
                None => Value::Null,
            };
            result.insert("value".to_string(), stored);
            Ok(Value::Object(result))
        }
        "failureWindow" => {
            let raw = request
                .get("raw")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let tail = request.get("tail").and_then(Value::as_bool).unwrap_or(false);
            let window_size = request
                .get("windowSize")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(failure_window(raw, tail, window_size)),
            );
            Ok(Value::Object(result))
        }
        "boundedResultWindow" => {
            let parts = request
                .get("parts")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let tail = request.get("tail").and_then(Value::as_bool).unwrap_or(false);
            let window_size = request
                .get("windowSize")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut joined = String::new();
            for (index, part) in parts.iter().enumerate() {
                let Some(text) = part.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                if index > 0 {
                    joined.push('\n');
                }
                joined.push_str(text);
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(failure_window(&joined, tail, window_size)),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn trimmed_error(part: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(part).ok()?;
    let text = parsed.get("error")?.as_str()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn failure_window(raw: &str, tail: bool, window_size: f64) -> String {
    let capacity = window_size.max(0.0) as usize;
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() <= capacity {
        return raw.to_string();
    }
    if tail {
        let start = chars.len().saturating_sub(capacity);
        chars[start..].iter().collect()
    } else {
        chars[..capacity.min(chars.len())].iter().collect()
    }
}

fn bounded_truncate(text: &str, tail: bool, limit: f64) -> Option<String> {
    let capacity = limit.max(0.0) as usize;
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= capacity {
        return if text.is_empty() { None } else { Some(text.to_string()) };
    }
    if tail {
        let keep = capacity.saturating_sub(1);
        let start = chars.len().saturating_sub(keep);
        let body: String = chars[start..].iter().collect();
        Some(format!("\u{2026}{body}"))
    } else {
        let keep = capacity.saturating_sub(1);
        let body: String = chars[..keep.min(chars.len())].iter().collect();
        Some(format!("{body}\u{2026}"))
    }
}

fn reported_error(part: &str, limit: f64) -> String {
    let length = part.chars().count() as f64;
    if length <= limit || !part.starts_with('{') {
        return part.to_string();
    }
    match trimmed_error(part) {
        Some(text) => text,
        None => part.to_string(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_result_parts_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_result_parts_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
