use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const EVENT_TYPE_ERROR: &str = "eventType must be a non-empty string or null.";
const FILTERS_ERROR: &str = "filters must be a list of { \"pointer\": JSON Pointer, \"value\": scalar }.";







fn is_js_space(item: char) -> bool {
    item == '\u{feff}' || (item.is_whitespace() && item != '\u{85}')
}

fn is_scalar(value: &Value) -> bool {
    match value {
        Value::Null | Value::String(_) | Value::Bool(_) => true,
        Value::Number(number) => number.as_f64().is_some_and(|item| item.is_finite()),
        _ => false,
    }
}

fn is_event_filter_pointer(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if text.encode_utf16().count() > 2048 {
        return false;
    }
    if text.is_empty() {
        return true;
    }
    if !text.starts_with('/') {
        return false;
    }
    let chars: Vec<char> = text.chars().collect();
    for (index, item) in chars.iter().enumerate() {
        if *item == '~' && !matches!(chars.get(index + 1), Some('0') | Some('1')) {
            return false;
        }
    }
    true
}

fn is_event_filter(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    match record.get("pointer") {
        Some(pointer) if is_event_filter_pointer(pointer) => {}
        _ => return false,
    }
    match record.get("value") {
        Some(scalar) => is_scalar(scalar),
        None => false,
    }
}

fn tool_trigger(request: &Map<String, Value>) -> Result<Value, String> {
    let args = request.get("args").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
    let current = request.get("current").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
    let event_type_value = args.get("eventType").unwrap_or_else(|| current.get("eventType").unwrap_or(&Value::Null));
    let filters_value = args.get("filters").unwrap_or_else(|| current.get("filters").unwrap_or(&Value::Null));
    let event_type: Option<String> = match event_type_value {
        Value::Null => None,
        Value::String(text) => {
            let trimmed = text.trim_matches(is_js_space);
            if trimmed.is_empty() {
                let mut result = Map::new();
                result.insert("ok".to_string(), Value::Bool(false));
                result.insert("error".to_string(), Value::String(EVENT_TYPE_ERROR.to_string()));
                return Ok(Value::Object(result));
            }
            Some(trimmed.to_string())
        }
        _ => {
            let mut result = Map::new();
            result.insert("ok".to_string(), Value::Bool(false));
            result.insert("error".to_string(), Value::String(EVENT_TYPE_ERROR.to_string()));
            return Ok(Value::Object(result));
        }
    };
    let valid_filters = match filters_value.as_array() {
        Some(filters) => filters.iter().all(is_event_filter),
        None => false,
    };
    if !valid_filters {
        let mut result = Map::new();
        result.insert("ok".to_string(), Value::Bool(false));
        result.insert("error".to_string(), Value::String(FILTERS_ERROR.to_string()));
        return Ok(Value::Object(result));
    }
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(true));
    result.insert("eventType".to_string(), event_type.map_or(Value::Null, Value::String));
    result.insert("filters".to_string(), filters_value.clone());
    Ok(Value::Object(result))
}

fn secret_key_name(routine_id: &str) -> String {
    let compact: String = routine_id.chars().filter(|item| *item != '-').collect();
    format!("WEBHOOK_SECRET_{}", compact.to_uppercase())
}

fn routine_summary(request: &Map<String, Value>) -> Result<Value, String> {
    let routine = request.get("routine").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
    let trigger = routine.get("trigger").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    result.insert("routineId".to_string(), routine.get("id").cloned().ok_or_else(|| "invalidRequest".to_string())?);
    result.insert("name".to_string(), routine.get("name").cloned().ok_or_else(|| "invalidRequest".to_string())?);
    result.insert("active".to_string(), routine.get("active").cloned().ok_or_else(|| "invalidRequest".to_string())?);
    result.insert(
        "eventType".to_string(),
        trigger.get("eventType").cloned().ok_or_else(|| "invalidRequest".to_string())?,
    );
    result.insert("filters".to_string(), trigger.get("filters").cloned().ok_or_else(|| "invalidRequest".to_string())?);
    result.insert("url".to_string(), trigger.get("url").cloned().unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn wr_op_routine_tool_result(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let cloned = |key: &str| record.get(key).cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("routineId".to_string(), Value::String(text_of("routineId")));
    out.insert("name".to_string(), Value::String(text_of("name")));
    out.insert("active".to_string(), Value::Bool(record.get("active") == Some(&Value::Bool(true))));
    out.insert("eventType".to_string(), cloned("eventType"));
    out.insert("filters".to_string(), cloned("filters"));
    out.insert("url".to_string(), cloned("url"));
    if text_of("url").is_empty() {
        out.insert("urlPending".to_string(), Value::String(text_of("urlPendingText")));
    }
    out.insert("request".to_string(), cloned("requestFormat"));
    out.insert("secret".to_string(), Value::String(text_of("secretText")));
    out.insert("secretKey".to_string(), Value::String(text_of("secretKey")));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    match op {
        "webhookRoutineToolResult" => wr_op_routine_tool_result(&request),
        "toolTrigger" => tool_trigger(record),
        "secretKeyName" => {
            let routine_id = record.get("routineId").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("name".to_string(), Value::String(secret_key_name(routine_id)));
            Ok(Value::Object(result))
        }
        "routineSummary" => routine_summary(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_webhook_routine_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_webhook_routine_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
