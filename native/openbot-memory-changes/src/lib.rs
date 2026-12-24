use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

const ACTIONS: [&str; 4] = ["saved", "updated", "forgotten", "notChanged"];

struct PreparedChange {
    memory_id: String,
    action: String,
    text: String,
    previous_text: Option<String>,
}

fn required_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    match record.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn memory_changes(request: &Value) -> Result<Value, String> {
    let limit_raw = match request.get("limit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let limit = usize::try_from(limit_raw).map_err(|_| invalid())?;
    let raw_changes = match request.get("changes") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut result = Map::new();
    if raw_changes.is_empty() {
        result.insert("kind".to_string(), Value::String("empty".to_string()));
        return Ok(Value::Object(result));
    }
    let mut prepared: Vec<PreparedChange> = Vec::new();
    for item in raw_changes.iter().take(limit) {
        let Value::Object(record) = item else { return Err(invalid()) };
        let action = required_string(record, "action")?;
        if !ACTIONS.contains(&action.as_str()) {
            return Err(invalid());
        }
        let previous_text = match record.get("previousText") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Option::Some(text.clone()),
            Some(_) => return Err(invalid()),
        };
        prepared.push(PreparedChange {
            memory_id: required_string(record, "memoryId")?,
            action,
            text: required_string(record, "text")?,
            previous_text,
        });
    }
    let mut counts = Map::new();
    for action in ACTIONS {
        counts.insert(action.to_string(), Value::Number(0.into()));
    }
    let mut changes_out: Vec<Value> = Vec::with_capacity(prepared.len());
    for change in &prepared {
        if let Some(Value::Number(current)) = counts.get_mut(change.action.as_str()) {
            *current = (current.as_u64().unwrap_or(0) + 1).into();
        }
        let mut entry = Map::new();
        entry.insert("memoryId".to_string(), Value::String(change.memory_id.clone()));
        entry.insert("action".to_string(), Value::String(change.action.clone()));
        entry.insert("text".to_string(), Value::String(change.text.clone()));
        if let Some(previous) = &change.previous_text {
            entry.insert("previousText".to_string(), Value::String(previous.clone()));
        }
        changes_out.push(Value::Object(entry));
    }
    result.insert("kind".to_string(), Value::String("message".to_string()));
    result.insert("memoryChanges".to_string(), Value::Array(changes_out));
    result.insert("counts".to_string(), Value::Object(counts));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "memoryChanges" => memory_changes(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_memory_changes_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_memory_changes_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
