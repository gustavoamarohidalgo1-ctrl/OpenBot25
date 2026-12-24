use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const LEGACY_MESSAGE_KEYS: [(&str, &str); 4] = [
    ("botId", "agentId"),
    ("recipientBotId", "recipientAgentId"),
    ("recipientBotIds", "recipientAgentIds"),
    ("senderBotId", "senderAgentId"),
];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_limit(request: &Value, field: &str) -> Result<usize, String> {
    let limit = match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if limit < 0 {
        return Err(invalid());
    }
    Ok(limit as usize)
}

fn routine_name_in_limit(name: &str, limit: usize) -> String {
    if name.len() <= limit {
        return name.to_string();
    }
    let mut units = 0;
    for (offset, character) in name.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return name[..offset].to_string();
        }
    }
    name.to_string()
}

fn to_current_keys(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(to_current_keys).collect()),
        Value::Object(record) => {
            let mut result = Map::new();
            for (key, entry) in record {
                let current = LEGACY_MESSAGE_KEYS
                    .iter()
                    .find(|(legacy, _)| *legacy == key.as_str())
                    .map(|(_, renamed)| *renamed)
                    .unwrap_or(key.as_str());
                if current != key.as_str() && record.contains_key(current) {
                    continue;
                }
                let converted = if key == "kind" && entry == &Value::String("bot".to_string()) {
                    Value::String("agent".to_string())
                } else {
                    to_current_keys(entry)
                };
                result.insert(current.to_string(), converted);
            }
            Value::Object(result)
        }
        Value::String(_) | Value::Number(_) | Value::Bool(_) => value.clone(),
        Value::Null => Value::Null,
    }
}

fn is_empty_string(value: &Value) -> bool {
    value == &Value::String(String::new())
}

fn without_empty_reply_ids(value: Value) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    if record.get("replyToMessageId").is_some_and(is_empty_string) {
        record.insert("replyToMessageId".to_string(), Value::Null);
    }
    let exchange_empty = record
        .get("exchange")
        .and_then(Value::as_object)
        .and_then(|exchange| exchange.get("replyToMessageId"))
        .is_some_and(is_empty_string);
    if exchange_empty && let Some(Value::Object(mut exchange)) = record.get("exchange").cloned() {
        exchange.insert("replyToMessageId".to_string(), Value::Null);
        record.insert("exchange".to_string(), Value::Object(exchange));
    }
    Value::Object(record)
}

fn with_routine_name_in_limit(value: Value, limit: usize) -> Value {
    let Value::Object(mut record) = value.clone() else {
        return value;
    };
    let Some(Value::Object(routine)) = record.get("routine").cloned() else {
        return value;
    };
    let Some(Value::String(name)) = routine.get("name").cloned() else {
        return value;
    };
    let mut updated = routine;
    updated.insert(
        "name".to_string(),
        Value::String(routine_name_in_limit(&name, limit)),
    );
    record.insert("routine".to_string(), Value::Object(updated));
    Value::Object(record)
}

fn transform(value: &Value, limit: usize) -> Value {
    let current = to_current_keys(value);
    let replies = without_empty_reply_ids(current);
    with_routine_name_in_limit(replies, limit)
}

fn to_current_message_op(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().ok_or_else(invalid)?;
    let limit = required_limit(request, "routineNameLimit")?;
    let mut result = Map::new();
    result.insert("value".to_string(), transform(&value, limit));
    Ok(Value::Object(result))
}

fn routine_name_in_limit_op(request: &Value) -> Result<Value, String> {
    let name = required_string(request, "name")?;
    let limit = required_limit(request, "limit")?;
    let mut result = Map::new();
    result.insert(
        "name".to_string(),
        Value::String(routine_name_in_limit(&name, limit)),
    );
    Ok(Value::Object(result))
}

fn lg_op_without_empty_reply_ids(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let mut result = Map::new();
    result.insert("value".to_string(), without_empty_reply_ids(value));
    Ok(Value::Object(result))
}

fn lg_convert_keys(value: &Value, renames: &Map<String, Value>) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|item| lg_convert_keys(item, renames)).collect()),
        Value::Object(record) => {
            let mut out = Map::new();
            for (key, entry) in record.iter() {
                let current = renames
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or(key.as_str())
                    .to_string();
                if current != *key && record.contains_key(&current) {
                    continue;
                }
                let converted = if key == "kind" && entry.as_str() == Some("bot") {
                    Value::String("agent".to_string())
                } else {
                    lg_convert_keys(entry, renames)
                };
                out.insert(current, converted);
            }
            Value::Object(out)
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value.clone(),
    }
}

fn lg_op_to_current_keys(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let value = record.get("value").cloned().unwrap_or(Value::Null);
    let renames = record.get("renames").and_then(Value::as_object).cloned().unwrap_or_default();
    let converted = lg_convert_keys(&value, &renames);
    let mut result = Map::new();
    result.insert("value".to_string(), converted);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "withoutEmptyReplyIds" => lg_op_without_empty_reply_ids(&request),
        "toCurrentKeys" => lg_op_to_current_keys(&request),
        "toCurrentMessage" => to_current_message_op(&request),
        "routineNameInLimit" => routine_name_in_limit_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_legacy_message_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_legacy_message_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
