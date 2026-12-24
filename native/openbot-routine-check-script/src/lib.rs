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

fn trim_ascii(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
}

fn says_skip_op(request: &Value) -> Result<Value, String> {
    let stdout = required_string(request, "stdout")?;
    let mut last_line: Option<&str> = None;
    for line in stdout.split('\n') {
        let trimmed = trim_ascii(line);
        if !trimmed.is_empty() {
            last_line = Some(trimmed);
        }
    }
    let skip = match last_line {
        None => false,
        Some(line) => match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(record)) => record.get("wakeAgent") == Some(&Value::Bool(false)),
            _ => false,
        },
    };
    let mut result = Map::new();
    result.insert("skip".to_string(), Value::Bool(skip));
    Ok(Value::Object(result))
}

fn script_env_op(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let agent_id = required_string(request, "agentId")?;
    let routine_id = required_string(request, "routineId")?;
    let scheduled_for = required_string(request, "scheduledFor")?;
    let mut pairs: Vec<(String, String)> = Vec::new();
    let push = |pairs: &mut Vec<(String, String)>, key: String, value: String| {
        match pairs.iter_mut().find(|(existing, _)| *existing == key) {
            Some(slot) => {
                slot.1 = value;
            }
            None => pairs.push((key, value)),
        }
    };
    for entry in &entries {
        let Value::Object(record) = entry else {
            return Err(invalid());
        };
        let name = match record.get("name") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let value = match record.get("value") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        push(&mut pairs, name, value);
    }
    push(&mut pairs, "OPENBOT_AGENT_ID".to_string(), agent_id);
    push(&mut pairs, "OPENBOT_ROUTINE_ID".to_string(), routine_id);
    push(
        &mut pairs,
        "OPENBOT_ROUTINE_SCHEDULED_FOR".to_string(),
        scheduled_for,
    );
    let serialized: Vec<Value> = pairs
        .into_iter()
        .map(|(key, value)| Value::Array(vec![Value::String(key), Value::String(value)]))
        .collect();
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(serialized));
    Ok(Value::Object(result))
}

fn rc_op_spawn_target(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut result = Map::new();
    if !flag("enforced") {
        result.insert("value".to_string(), record.get("plainTarget").cloned().unwrap_or(Value::Null));
    } else if !flag("canConfine") || !flag("confinedPresent") {
        result.insert("value".to_string(), Value::Null);
    } else {
        result.insert("value".to_string(), record.get("confinedTarget").cloned().unwrap_or(Value::Null));
    }
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "spawnTarget" => rc_op_spawn_target(&request),
        "saysSkip" => says_skip_op(&request),
        "scriptEnv" => script_env_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_check_script_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_check_script_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
