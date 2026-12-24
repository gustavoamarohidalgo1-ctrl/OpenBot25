use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const DELAYS_MS: [f64; 3] = [300_000.0, 900_000.0, 1_800_000.0];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn delay_for(request: &Value) -> Result<Value, String> {
    let attempts = match request.get("attempts") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if !attempts.is_finite() || attempts.fract() != 0.0 || attempts < 0.0 {
        return Err(invalid());
    }
    let repeat_last = bool_field(request, "repeatLast")?;
    let index = attempts as usize;
    let delay = if index < DELAYS_MS.len() {
        Some(DELAYS_MS[index])
    } else if repeat_last {
        DELAYS_MS.last().copied()
    } else {
        None
    };
    let mut result = Map::new();
    result.insert("hasDelay".to_string(), Value::Bool(delay.is_some()));
    result.insert(
        "delayMs".to_string(),
        match delay {
            Some(value) => serde_json::Number::from_f64(value)
                .map(Value::Number)
                .ok_or_else(invalid)?,
            None => Value::Null,
        },
    );
    Ok(Value::Object(result))
}

fn wait_predicate(request: &Value) -> Result<Value, String> {
    let has_timer = bool_field(request, "hasTimer")?;
    let provider_matches = bool_field(request, "providerMatches")?;
    let mut result = Map::new();
    result.insert("waiting".to_string(), Value::Bool(has_timer && provider_matches));
    Ok(Value::Object(result))
}

fn agent_waiting(request: &Value) -> Result<Value, String> {
    let agent_id = string_field(request, "agentId")?;
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut found = false;
    for entry in entries {
        let entry_agent = string_field(entry, "agentId")?;
        let has_timer = bool_field(entry, "hasTimer")?;
        if entry_agent == agent_id && has_timer {
            found = true;
            break;
        }
    }
    let mut result = Map::new();
    result.insert("waiting".to_string(), Value::Bool(found));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "delayFor" => delay_for(&request),
        "waitPredicate" => wait_predicate(&request),
        "agentWaiting" => agent_waiting(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_start_retry_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_start_retry_next(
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
