use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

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

fn is_ws(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{000b}' | '\u{000c}')
}

fn collapse_step_text(text: &str, limit: usize) -> String {
    let mut collapsed = String::new();
    let mut in_space = false;
    for ch in text.chars() {
        if is_ws(ch) {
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
    if trimmed.chars().count() > limit {
        let keep = limit.saturating_sub(1);
        let head: String = trimmed.chars().take(keep).collect();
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
    let len = segment.chars().count();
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
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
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
pub extern "C" fn openbot_user_browsing_log_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_user_browsing_log_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
