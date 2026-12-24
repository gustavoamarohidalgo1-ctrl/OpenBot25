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

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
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

fn guards_op(request: &Value) -> Result<Value, String> {
    let includes_self = required_bool(request, "includesSelf")?;
    let requested_by_person = required_bool(request, "requestedByPerson")?;
    let action = if includes_self {
        "self"
    } else if !requested_by_person {
        "person"
    } else {
        "ok"
    };
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(result))
}

fn card_label_op(request: &Value) -> Result<Value, String> {
    let agent_id = required_string(request, "agentId")?;
    let name = required_string(request, "name")?;
    let others = match request.get("others") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut shared = false;
    for other in &others {
        let Value::Object(record) = other else {
            return Err(invalid());
        };
        let other_id = match record.get("id") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let other_name = match record.get("name") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        if other_id != agent_id && other_name == name {
            shared = true;
        }
    }
    let label = if shared {
        format!("{name} ({agent_id})")
    } else {
        name
    };
    let mut result = Map::new();
    result.insert("label".to_string(), Value::String(label));
    Ok(Value::Object(result))
}

fn busy_message_op(request: &Value) -> Result<Value, String> {
    let busy = match request.get("busy") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut records: Vec<Value> = Vec::new();
    for item in &busy {
        let Value::Object(record) = item else {
            return Err(invalid());
        };
        let mut entry = Map::new();
        for field in ["agentId", "name", "error"] {
            let value = match record.get(field) {
                Some(Value::String(text)) => text.clone(),
                _ => return Err(invalid()),
            };
            entry.insert(field.to_string(), Value::String(value));
        }
        records.push(Value::Object(entry));
    }
    let serialized = serde_json::to_string(&Value::Array(records)).map_err(|_| invalid())?;
    let text = format!(
        "No agent was deleted, and no card was shown. These agents cannot be deleted now: {serialized}. Tell the user, or retry without them."
    );
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn delete_summary_op(request: &Value) -> Result<Value, String> {
    let oks = match request.get("oks") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut deleted: i64 = 0;
    for item in &oks {
        match item {
            Value::Bool(true) => deleted += 1,
            Value::Bool(false) => {}
            _ => return Err(invalid()),
        }
    }
    let failed = (oks.len() as i64) - deleted;
    let mut result = Map::new();
    result.insert("deleted".to_string(), Value::Number(deleted.into()));
    result.insert("failed".to_string(), Value::Number(failed.into()));
    result.insert("hasNext".to_string(), Value::Bool(failed > 0));
    Ok(Value::Object(result))
}

fn join_comma_op(request: &Value) -> Result<Value, String> {
    let items = string_list(request, "items")?;
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(items.join(", ")));
    Ok(Value::Object(result))
}

fn is_error_code(code: &str) -> bool {
    (2..=41).contains(&code.len())
        && code.starts_with(|letter: char| letter.is_ascii_uppercase())
        && code.chars().all(|letter| letter.is_ascii_uppercase() || letter.is_ascii_digit() || letter == '_')
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "removalErrorCode" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            for entry in entries {
                if let Some(code) = entry.get("code").and_then(Value::as_str).filter(|code| is_error_code(code)) {
                    result.insert("code".to_string(), Value::String(code.to_string()));
                    if let Some(errcode) = entry.get("errcode").and_then(Value::as_f64) {
                        result.insert("errcode".to_string(), serde_json::json!(errcode));
                    }
                    break;
                }
            }
            Ok(Value::Object(result))
        }
        "guards" => guards_op(&request),
        "cardLabel" => card_label_op(&request),
        "busyMessage" => busy_message_op(&request),
        "deleteSummary" => delete_summary_op(&request),
        "joinComma" => join_comma_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_delete_agent_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_delete_agent_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
