use crate::js_text::{is_js_space, take_utf16, utf16_len};
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn required_count(request: &Value, field: &str) -> Result<usize, String> {
    match request.get(field) {
        Some(Value::Number(number)) => {
            let value = number.as_u64().ok_or_else(invalid)?;
            usize::try_from(value).map_err(|_| invalid())
        }
        _ => Err(invalid()),
    }
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn collapse_step_text(text: &str, limit: usize) -> String {
    let mut collapsed = String::new();
    let mut in_space = false;
    for ch in text.chars() {
        if is_js_space(ch) {
            if !in_space {
                collapsed.push(' ');
                in_space = true;
            }
        } else {
            collapsed.push(ch);
            in_space = false;
        }
    }
    let trimmed = collapsed.trim_matches(' ');
    if utf16_len(trimmed) > limit {
        let head = take_utf16(trimmed, limit.saturating_sub(1));
        format!("{head}…")
    } else {
        trimmed.to_string()
    }
}

fn text_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn step_text_op(request: &Value) -> Result<Value, String> {
    let text = required_string(request, "text")?;
    let limit = required_count(request, "limit")?;
    text_result(collapse_step_text(&text, limit))
}

fn is_code_segment(segment: &str) -> bool {
    let len = utf16_len(segment);
    if len >= 32 {
        return true;
    }
    if !segment.bytes().any(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let hexish = len >= 8
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    if hexish {
        return true;
    }
    len >= 16
        && segment.bytes().any(|byte| byte.is_ascii_alphabetic())
        && !segment.contains('-')
        && !segment.contains('.')
}

fn place_op(request: &Value) -> Result<Value, String> {
    let protocol_ok = required_bool(request, "protocolOk")?;
    let hostname = required_string(request, "hostname")?;
    let segments = string_list(request, "segments")?;
    let path_chars = required_count(request, "pathChars")?;
    if !protocol_ok || hostname.is_empty() {
        let mut result = Map::new();
        result.insert("place".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let mapped: Vec<String> = segments
        .iter()
        .map(|segment| {
            if is_code_segment(segment) {
                ":id".to_string()
            } else {
                segment.clone()
            }
        })
        .collect();
    let path = mapped.join("/");
    let mut place = Map::new();
    place.insert(
        "host".to_string(),
        Value::String(collapse_step_text(&hostname, path_chars)),
    );
    place.insert(
        "path".to_string(),
        Value::String(collapse_step_text(&path, path_chars)),
    );
    let mut result = Map::new();
    result.insert("place".to_string(), Value::Object(place));
    Ok(Value::Object(result))
}

fn record_decision_op(request: &Value) -> Result<Value, String> {
    let step_kind = required_string(request, "stepKind")?;
    let last_kind = match request.get("lastKind") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err(invalid()),
    };
    let same_host_path = required_bool(request, "sameHostPath")?;
    let title_undefined = required_bool(request, "titleUndefined")?;
    let same_title = required_bool(request, "sameTitle")?;
    let action = if step_kind == "page" && last_kind.as_deref() == Some("page") && same_host_path {
        if title_undefined || same_title {
            "noop"
        } else {
            "replaceTitle"
        }
    } else {
        "append"
    };
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(result))
}

fn kept_indexes_op(request: &Value) -> Result<Value, String> {
    let ats = match request.get("ats") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let threshold = match request.get("threshold") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let mut indexes: Vec<Value> = Vec::new();
    for (index, item) in ats.iter().enumerate() {
        let Some(at) = item.as_f64() else {
            return Err(invalid());
        };
        if at > threshold {
            indexes.push(Value::Number((index as i64).into()));
        }
    }
    let mut result = Map::new();
    result.insert("indexes".to_string(), Value::Array(indexes));
    Ok(Value::Object(result))
}

fn steps_window_op(request: &Value) -> Result<Value, String> {
    let length = required_count(request, "length")?;
    let limit = required_count(request, "limit")?;
    let start = length.saturating_sub(limit);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(start as i64));
    Ok(Value::Object(result))
}

fn retention_since_op(request: &Value) -> Result<Value, String> {
    let now_ms = request
        .get("nowMs")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let retention_ms = request
        .get("retentionMs")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(now_ms - retention_ms));
    Ok(Value::Object(result))
}

fn code_segment_op(request: &Value) -> Result<Value, String> {
    let segment = required_string(request, "segment")?;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(is_code_segment(&segment)));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "stepText" => step_text_op(&request),
        "place" => place_op(&request),
        "recordDecision" => record_decision_op(&request),
        "keptIndexes" => kept_indexes_op(&request),
        "isCodeSegment" => code_segment_op(&request),
        "retentionSince" => retention_since_op(&request),
        "stepsWindowStart" => steps_window_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_user_browsing_log_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
