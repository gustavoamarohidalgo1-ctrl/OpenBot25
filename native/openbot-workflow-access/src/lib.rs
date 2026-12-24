use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn required_rank(request: &Value, field: &str) -> Result<i64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn entries_of<'a>(request: &'a Value, field: &str) -> Result<&'a Vec<Value>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => Ok(items),
        _ => Err(invalid()),
    }
}

fn entry_map(item: &Value) -> Result<&Map<String, Value>, String> {
    match item {
        Value::Object(record) => Ok(record),
        _ => Err(invalid()),
    }
}

fn map_bool(record: &Map<String, Value>, field: &str) -> Result<bool, String> {
    match record.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn map_rank(record: &Map<String, Value>, field: &str) -> Result<i64, String> {
    match record.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn bool_result(name: &str, value: bool) -> Value {
    let mut result = Map::new();
    result.insert(name.to_string(), Value::Bool(value));
    Value::Object(result)
}

fn pair_map(request: &Value, field: &str) -> Result<HashMap<String, String>, String> {
    let entries = request.get(field).cloned().ok_or_else(invalid)?;
    let pairs: Vec<(String, String)> = serde_json::from_value(entries).map_err(|_| invalid())?;
    Ok(pairs.into_iter().collect())
}

fn changed_op(request: &Value) -> Result<Value, String> {
    let before = pair_map(request, "before")?;
    let after = pair_map(request, "after")?;
    let changed = after.iter().any(|(key, value)| before.get(key) != Some(value));
    Ok(bool_result("changed", changed))
}

fn sees_op(request: &Value) -> Result<Value, String> {
    let admin = required_bool(request, "admin")?;
    let entries = entries_of(request, "entries")?;
    for item in entries {
        let record = entry_map(item)?;
        let level_none = map_bool(record, "levelNone")?;
        let known = map_bool(record, "known")?;
        if level_none || !(admin || known) {
            return Ok(bool_result("sees", false));
        }
    }
    Ok(bool_result("sees", true))
}

fn can_use_op(request: &Value) -> Result<Value, String> {
    let required = required_rank(request, "requiredRank")?;
    let entries = entries_of(request, "entries")?;
    for item in entries {
        let record = entry_map(item)?;
        let rank = map_rank(record, "rank")?;
        if rank < required {
            return Ok(bool_result("canUse", false));
        }
    }
    Ok(bool_result("canUse", true))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "changed" => changed_op(&request),
        "sees" => sees_op(&request),
        "canUse" => can_use_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_access_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_access_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
