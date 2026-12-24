use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn ats_op_thread_delete_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let count = record.get("count").and_then(Value::as_f64).unwrap_or(0.0);
    let proceed = if record.get("mode").and_then(Value::as_str) == Some("count") {
        count > 0.0
    } else {
        flag("found")
    };
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("threadDeleteGuard") {
        return ats_op_thread_delete_guard(&request);
    }
    if record.get("op").and_then(Value::as_str) != Some("thread") {
        return Err("invalidRequest".to_string());
    }
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let origins = string_list(record, "origins")?;
    let title_sources = string_list(record, "titleSources")?;
    let outcomes = string_list(record, "outcomes")?;
    let origin = required_string(row, "origin")?;
    let title_source = required_string(row, "title_source")?;
    let outcome = optional_string(row, "outcome")?;
    let source_thread = optional_string(row, "branch_source_thread_id")?;
    let source_message = optional_string(row, "branch_source_message_id")?;
    let through_message = optional_string(row, "branch_through_message_id")?;
    let branch_columns = [&source_thread, &source_message, &through_message]
        .iter()
        .filter(|value| !value.is_null())
        .count();
    if branch_columns != 0 && branch_columns != 3 {
        return Err("invalidRequest".to_string());
    }
    if !origins.contains(&origin) {
        return Err("invalidRequest".to_string());
    }
    if !title_sources.contains(&title_source) {
        return Err("invalidRequest".to_string());
    }
    if let Value::String(text) = &outcome
        && !outcomes.contains(text)
    {
        return Err("invalidRequest".to_string());
    }
    let branch = if branch_columns == 3 {
        let mut inner = Map::new();
        inner.insert("sourceThreadId".to_string(), source_thread.clone());
        inner.insert("sourceMessageId".to_string(), source_message.clone());
        inner.insert("throughMessageId".to_string(), through_message.clone());
        Value::Object(inner)
    } else {
        Value::Null
    };
    let mut thread = Map::new();
    thread.insert(
        "taskId".to_string(),
        Value::String(required_string(row, "task_id")?),
    );
    thread.insert(
        "agentId".to_string(),
        Value::String(required_string(row, "agent_id")?),
    );
    thread.insert(
        "threadId".to_string(),
        Value::String(required_string(row, "thread_id")?),
    );
    thread.insert("origin".to_string(), Value::String(origin));
    thread.insert(
        "title".to_string(),
        Value::String(required_string(row, "title")?),
    );
    thread.insert("titleSource".to_string(), Value::String(title_source));
    thread.insert("outcome".to_string(), outcome);
    thread.insert("error".to_string(), optional_string(row, "error")?);
    thread.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    thread.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    thread.insert("closedAt".to_string(), optional_string(row, "archived_at")?);
    thread.insert("branch".to_string(), branch);
    thread.insert("routineId".to_string(), optional_string(row, "routine_id")?);
    let mut out = Map::new();
    out.insert("thread".to_string(), Value::Object(thread));
    Ok(Value::Object(out))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_thread_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_thread_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
