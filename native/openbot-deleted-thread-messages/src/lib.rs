use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_deleted(value: Option<&Value>, mode: &str, message_id: &str) -> bool {
    let Some(Value::Object(record)) = value else {
        return false;
    };
    let Some(Value::String(id)) = record.get("id") else {
        return false;
    };
    mode == "message" || id == message_id
}

fn filtered(messages: &[Value], mode: &str, message_id: &str) -> Vec<Value> {
    messages
        .iter()
        .filter(|message| !is_deleted(Some(message), mode, message_id))
        .cloned()
        .collect()
}

fn document_result(value: &Value) -> Result<Value, String> {
    let text = serde_json::to_string(value).map_err(|_| invalid())?;
    let mut result = Map::new();
    result.insert("json".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn scrub_payload(request: &Value) -> Result<Option<Map<String, Value>>, String> {
    let payload = match request.get("payload") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let mode = match request.get("mode") {
        Some(Value::String(text)) if text == "deleted" || text == "message" => text.clone(),
        _ => return Err(invalid()),
    };
    let message_id = match request.get("messageId") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let mut next = payload.clone();
    let mut changed = false;
    if let Some(Value::Object(snapshot)) = payload.get("snapshot")
        && let Some(Value::Array(messages)) = snapshot.get("messages")
        && messages
            .iter()
            .any(|message| is_deleted(Some(message), &mode, &message_id))
    {
        let mut next_snapshot = snapshot.clone();
        next_snapshot.insert(
            "messages".to_string(),
            Value::Array(filtered(messages, &mode, &message_id)),
        );
        next.insert("snapshot".to_string(), Value::Object(next_snapshot));
        changed = true;
    }
    if let Some(Value::Array(messages)) = payload.get("changedMessages")
        && messages
            .iter()
            .any(|message| is_deleted(Some(message), &mode, &message_id))
    {
        next.insert(
            "changedMessages".to_string(),
            Value::Array(filtered(messages, &mode, &message_id)),
        );
        changed = true;
    }
    for key in ["appendedMessage", "streamedMessage", "importedMessage"] {
        if !is_deleted(payload.get(key), &mode, &message_id) {
            continue;
        }
        next.shift_remove(key);
        let needs_empty = !matches!(next.get("changedMessages"), Some(Value::Array(_)));
        if needs_empty {
            next.insert("changedMessages".to_string(), Value::Array(Vec::new()));
        }
        changed = true;
    }
    Ok(changed.then_some(next))
}

fn scrub_payload_op(request: &Value) -> Result<Value, String> {
    let mut result = Map::new();
    match scrub_payload(request)? {
        Some(next) => {
            result.insert("changed".to_string(), Value::Bool(true));
            result.insert("payload".to_string(), Value::Object(next));
        }
        None => {
            result.insert("changed".to_string(), Value::Bool(false));
            result.insert("payload".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(result))
}

fn scrub_payload_document_op(request: &Value) -> Result<Value, String> {
    match scrub_payload(request)? {
        Some(next) => document_result(&Value::Object(next)),
        None => document_result(&Value::Null),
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

fn kept_indexes_op(request: &Value) -> Result<Value, String> {
    let ids = string_list(request, "ids")?;
    let deleted = string_list(request, "deleted")?;
    let kept: Vec<Value> = ids
        .iter()
        .enumerate()
        .filter(|(_, id)| !deleted.contains(id))
        .map(|(index, _)| Value::Number((index as i64).into()))
        .collect();
    let mut result = Map::new();
    result.insert("indexes".to_string(), Value::Array(kept));
    Ok(Value::Object(result))
}

fn bad_column() -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("badColumn".to_string()));
    result.insert(
        "column".to_string(),
        Value::String("message_id".to_string()),
    );
    Value::Object(result)
}

fn column_strings_op(request: &Value) -> Result<Value, String> {
    let values = match request.get("values") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    for value in &values {
        if !matches!(value, Value::String(_)) {
            return Ok(bad_column());
        }
    }
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("values".to_string(), Value::Array(values));
    Ok(Value::Object(result))
}

fn message_id_column_op(request: &Value) -> Result<Value, String> {
    match request.get("value") {
        Some(Value::String(text)) => {
            let mut result = Map::new();
            result.insert("kind".to_string(), Value::String("ok".to_string()));
            result.insert("value".to_string(), Value::String(text.clone()));
            Ok(Value::Object(result))
        }
        _ => Ok(bad_column()),
    }
}

fn message_id_column_document_op(request: &Value) -> Result<Value, String> {
    let value = request.get("value").ok_or_else(invalid)?;
    match value {
        Value::String(text) => document_result(&serde_json::json!({
            "kind": "ok",
            "values": [text],
        })),
        Value::Array(_) | Value::Object(_) => Err(invalid()),
        _ => document_result(&serde_json::json!({ "kind": "badColumn" })),
    }
}

fn column_strings_document_op(request: &Value) -> Result<Value, String> {
    let Some(Value::Array(items)) = request.get("values") else {
        return Err(invalid());
    };
    if items.iter().all(|value| matches!(value, Value::String(_))) {
        return document_result(&serde_json::json!({
            "kind": "ok",
            "values": items,
        }));
    }
    document_result(&serde_json::json!({ "kind": "badColumn" }))
}

fn kept_indexes_document_op(request: &Value) -> Result<Value, String> {
    let result = kept_indexes_op(request)?;
    let indexes = result.get("indexes").cloned().unwrap_or(Value::Null);
    document_result(&indexes)
}

fn dt_op_message_id_needle(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message_id = record.get("messageId").and_then(Value::as_str).unwrap_or("");
    let encoded = serde_json::to_string(message_id).unwrap_or_default();
    let needle = encoded.strip_prefix('"').and_then(|text| text.strip_suffix('"')).unwrap_or("");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(needle.to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "messageIdNeedle" => dt_op_message_id_needle(&request),
        "scrubPayload" => scrub_payload_op(&request),
        "scrubPayloadDocument" => scrub_payload_document_op(&request),
        "keptIndexes" => kept_indexes_op(&request),
        "keptIndexesDocument" => kept_indexes_document_op(&request),
        "columnStrings" => column_strings_op(&request),
        "columnStringsDocument" => column_strings_document_op(&request),
        "messageIdColumn" => message_id_column_op(&request),
        "messageIdColumnDocument" => message_id_column_document_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_deleted_thread_messages_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_deleted_thread_messages_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
