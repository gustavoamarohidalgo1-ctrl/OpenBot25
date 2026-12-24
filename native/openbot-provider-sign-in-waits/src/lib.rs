use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(request: &Value, name: &str) -> Result<String, String> {
    match request.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(request: &Value, name: &str) -> Result<Option<String>, String> {
    match request.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(request: &Value, name: &str) -> Result<bool, String> {
    match request.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn note_changed(request: &Value) -> Result<Value, String> {
    let current = nullable_string_field(request, "current")?;
    let provider = string_field(request, "provider")?;
    let changed = current.as_deref() != Some(provider.as_str());
    let mut result = Map::new();
    result.insert("changed".to_string(), Value::Bool(changed));
    Ok(Value::Object(result))
}

fn clear_selection(request: &Value) -> Result<Value, String> {
    let raw = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut cleared: Vec<Value> = Vec::new();
    let mut needs: Vec<Value> = Vec::new();
    for item in raw {
        let agent_id = string_field(item, "agentId")?;
        let available = bool_field(item, "available")?;
        let exists = match item.get("exists") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(value)) => Some(*value),
            Some(_) => return Err(invalid()),
        };
        if available || exists == Some(false) {
            cleared.push(Value::String(agent_id));
        } else if exists.is_none() {
            needs.push(Value::String(agent_id));
        }
    }
    let mut result = Map::new();
    result.insert("clearedIds".to_string(), Value::Array(cleared));
    result.insert("needsIds".to_string(), Value::Array(needs));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "noteChanged" => note_changed(&request),
        "clearSelection" => clear_selection(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_sign_in_waits_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_sign_in_waits_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
