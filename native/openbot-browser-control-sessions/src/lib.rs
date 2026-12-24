use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn sorted_ids(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut rows: Vec<(String, String)> = Vec::with_capacity(entries.len());
    for entry in entries {
        rows.push((string_field(entry, "id")?, string_field(entry, "startedAt")?));
    }
    rows.sort_by(|left, right| left.1.cmp(&right.1));
    let ids: Vec<Value> = rows.into_iter().map(|(id, _)| Value::String(id)).collect();
    let mut result = Map::new();
    result.insert("ids".to_string(), Value::Array(ids));
    Ok(Value::Object(result))
}

fn begin_fields(request: &Value) -> Result<Value, String> {
    let tab_id = nullable_string_field(request, "tabId")?;
    let previous_started_at = nullable_string_field(request, "previousStartedAt")?;
    let mut result = Map::new();
    result.insert(
        "tabId".to_string(),
        tab_id.map(Value::String).unwrap_or(Value::Null),
    );
    let is_new = previous_started_at.is_none();
    result.insert(
        "previousStartedAt".to_string(),
        previous_started_at.map(Value::String).unwrap_or(Value::Null),
    );
    result.insert("isNew".to_string(), Value::Bool(is_new));
    Ok(Value::Object(result))
}

fn ready(request: &Value) -> Result<Value, String> {
    let present = bool_field(request, "present")?;
    let call_matches = bool_field(request, "callMatches")?;
    let mut result = Map::new();
    result.insert("ready".to_string(), Value::Bool(present && call_matches));
    Ok(Value::Object(result))
}

fn grace_ready(request: &Value) -> Result<Value, String> {
    let phase = nullable_string_field(request, "phase")?;
    let call_matches = bool_field(request, "callMatches")?;
    let mut result = Map::new();
    result.insert(
        "ready".to_string(),
        Value::Bool(phase.as_deref() == Some("waiting") && call_matches),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "sortedIds" => sorted_ids(&request),
        "beginFields" => begin_fields(&request),
        "finishReady" => ready(&request),
        "graceReady" => grace_ready(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_control_sessions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_control_sessions_next(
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
