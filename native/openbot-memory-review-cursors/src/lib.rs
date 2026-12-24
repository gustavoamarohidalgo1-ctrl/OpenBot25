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

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn conversation_key(agent_id: &str, thread_id: &Option<String>) -> String {
    match thread_id {
        None => agent_id.to_string(),
        Some(thread) => format!("{agent_id}\u{0000}{thread}"),
    }
}

struct CursorEntry {
    agent_id: String,
    thread_id: Option<String>,
    cursor: String,
}

fn entries_of(request: &Value) -> Result<Vec<CursorEntry>, String> {
    let items = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut entries: Vec<CursorEntry> = Vec::new();
    for item in items {
        let Value::Object(record) = item else {
            return Err(invalid());
        };
        let agent_id = match record.get("agentId") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let thread_id = match record.get("threadId") {
            Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            _ => return Err(invalid()),
        };
        let cursor = match record.get("cursor") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        entries.push(CursorEntry {
            agent_id,
            thread_id,
            cursor,
        });
    }
    Ok(entries)
}

fn find_entry<'a>(entries: &'a [CursorEntry], key: &str) -> Option<&'a CursorEntry> {
    entries
        .iter()
        .find(|entry| conversation_key(&entry.agent_id, &entry.thread_id) == key)
}

fn key_op(request: &Value) -> Result<Value, String> {
    let agent_id = required_string(request, "agentId")?;
    let thread_id = optional_string(request, "threadId")?;
    let mut result = Map::new();
    result.insert(
        "key".to_string(),
        Value::String(conversation_key(&agent_id, &thread_id)),
    );
    Ok(Value::Object(result))
}

fn get_op(request: &Value) -> Result<Value, String> {
    let entries = entries_of(request)?;
    let agent_id = required_string(request, "agentId")?;
    let thread_id = optional_string(request, "threadId")?;
    let key = conversation_key(&agent_id, &thread_id);
    let cursor = find_entry(&entries, &key).map(|entry| entry.cursor.clone());
    let mut result = Map::new();
    result.insert(
        "cursor".to_string(),
        cursor.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn set_decision_op(request: &Value) -> Result<Value, String> {
    let entries = entries_of(request)?;
    let agent_id = required_string(request, "agentId")?;
    let thread_id = optional_string(request, "threadId")?;
    let cursor = optional_string(request, "cursor")?;
    let key = conversation_key(&agent_id, &thread_id);
    let current: Option<String> = find_entry(&entries, &key).map(|entry| entry.cursor.clone());
    let action = if current == cursor {
        "noop"
    } else if cursor.is_none() {
        "delete"
    } else {
        "set"
    };
    let mut result = Map::new();
    result.insert("key".to_string(), Value::String(key));
    result.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(result))
}

fn forget_op(request: &Value) -> Result<Value, String> {
    let entries = entries_of(request)?;
    let agent_id = required_string(request, "agentId")?;
    let mut keys: Vec<String> = Vec::new();
    for entry in &entries {
        if entry.agent_id == agent_id {
            keys.push(conversation_key(&entry.agent_id, &entry.thread_id));
        }
    }
    let changed = !keys.is_empty();
    let mut result = Map::new();
    result.insert("changed".to_string(), Value::Bool(changed));
    result.insert(
        "keys".to_string(),
        Value::Array(keys.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn dedupe_op(request: &Value) -> Result<Value, String> {
    let entries = entries_of(request)?;
    let mut keys: Vec<String> = Vec::new();
    let mut kept: Vec<CursorEntry> = Vec::new();
    for entry in entries {
        let key = conversation_key(&entry.agent_id, &entry.thread_id);
        match keys.iter().position(|known| *known == key) {
            Some(index) => {
                kept[index] = entry;
            }
            None => {
                keys.push(key);
                kept.push(entry);
            }
        }
    }
    let records: Vec<Value> = kept
        .into_iter()
        .map(|entry| {
            let mut record = Map::new();
            record.insert("agentId".to_string(), Value::String(entry.agent_id));
            record.insert(
                "threadId".to_string(),
                entry.thread_id.map_or(Value::Null, Value::String),
            );
            record.insert("cursor".to_string(), Value::String(entry.cursor));
            Value::Object(record)
        })
        .collect();
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(records));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "key" => key_op(&request),
        "get" => get_op(&request),
        "setDecision" => set_decision_op(&request),
        "forget" => forget_op(&request),
        "dedupe" => dedupe_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_memory_review_cursors_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_memory_review_cursors_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
