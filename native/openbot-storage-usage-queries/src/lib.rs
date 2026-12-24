use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bad_column(column: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("badColumn".to_string()));
    result.insert("column".to_string(), Value::String(column.to_string()));
    Value::Object(result)
}

fn as_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn thread_row_op(request: &Value) -> Result<Value, String> {
    let Some(thread_id) = as_string(request.get("threadId")) else {
        return Ok(bad_column("thread_id"));
    };
    let Some(agent_id) = as_string(request.get("agentId")) else {
        return Ok(bad_column("agent_id"));
    };
    let Some(title) = as_string(request.get("title")) else {
        return Ok(bad_column("title"));
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("threadId".to_string(), Value::String(thread_id));
    result.insert("agentId".to_string(), Value::String(agent_id));
    result.insert("title".to_string(), Value::String(title));
    Ok(Value::Object(result))
}

fn thread_size_op(request: &Value) -> Result<Value, String> {
    let message_count = match request.get("messageCount") {
        Some(value @ Value::Number(_)) => value.clone(),
        _ => return Ok(bad_column("message_count")),
    };
    let bytes = match request.get("bytes") {
        Some(value @ Value::Number(_)) => value.clone(),
        _ => return Ok(bad_column("bytes")),
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("messageCount".to_string(), message_count);
    result.insert("bytes".to_string(), bytes);
    Ok(Value::Object(result))
}

fn placement_page_op(request: &Value) -> Result<Value, String> {
    let rows = match request.get("rows") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let mut placements: Vec<Value> = Vec::new();
    let mut last_row_id: Option<String> = None;
    for row in &rows {
        let Value::Object(record) = row else {
            return Err(invalid());
        };
        let Some(row_id) = as_string(record.get("attachmentId")) else {
            return Ok(bad_column("attachment_id"));
        };
        last_row_id = Some(row_id.clone());
        let Some(owner_id) = as_string(record.get("ownerId")) else {
            return Ok(bad_column("owner_id"));
        };
        let separator = owner_id.find(':');
        let Some(separator) = separator else {
            continue;
        };
        if separator == 0 {
            continue;
        }
        if !row_id.starts_with(&format!("{owner_id}:")) {
            continue;
        }
        let attachment_id = &row_id[owner_id.len() + 1..];
        let message_id = &owner_id[separator + 1..];
        if attachment_id.is_empty() || message_id.is_empty() {
            continue;
        }
        let Some(created_at) = as_string(record.get("createdAt")) else {
            return Ok(bad_column("created_at"));
        };
        let mut placement = Map::new();
        placement.insert(
            "attachmentId".to_string(),
            Value::String(attachment_id.to_string()),
        );
        placement.insert(
            "threadId".to_string(),
            Value::String(owner_id[..separator].to_string()),
        );
        placement.insert(
            "messageId".to_string(),
            Value::String(message_id.to_string()),
        );
        placement.insert("createdAt".to_string(), Value::String(created_at));
        placements.push(Value::Object(placement));
    }
    let next_id: Value = if (rows.len() as u64) < limit {
        Value::Null
    } else {
        match last_row_id {
            Some(id) => Value::String(id),
            None => Value::Null,
        }
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("placements".to_string(), Value::Array(placements));
    result.insert("nextId".to_string(), next_id);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "threadsSql" => {
            let has_agent = request.get("hasAgent").and_then(Value::as_bool).unwrap_or(false);
            let filter = if has_agent { "AND agent_id = ?" } else { "" };
            let sql = format!(
                "SELECT thread_id, agent_id, title FROM projection_threads\n     WHERE thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts) {filter}\n     ORDER BY thread_id"
            );
            let mut result = Map::new();
            result.insert("sql".to_string(), Value::String(sql));
            Ok(Value::Object(result))
        }
        "threadRow" => thread_row_op(&request),
        "threadSize" => thread_size_op(&request),
        "placementPage" => placement_page_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_storage_usage_queries_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_storage_usage_queries_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
