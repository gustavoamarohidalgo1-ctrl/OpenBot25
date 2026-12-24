use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn required_number(row: &Map<String, Value>, key: &str) -> Result<f64, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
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

fn field(out: &mut Map<String, Value>, row: &Map<String, Value>, out_key: &str, row_key: &str) -> Result<(), String> {
    out.insert(out_key.to_string(), Value::String(required_string(row, row_key)?));
    Ok(())
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("connection") => {
            let platforms = string_list(record, "platforms")?;
            let platform = required_string(row, "platform")?;
            let mut out = Map::new();
            if !platforms.iter().any(|known| known == &platform) {
                out.insert("record".to_string(), Value::Null);
                return Ok(Value::Object(out));
            }
            let mut entry = Map::new();
            field(&mut entry, row, "connectionId", "connection_id")?;
            entry.insert("platform".to_string(), Value::String(platform));
            field(&mut entry, row, "workspaceId", "workspace_id")?;
            field(&mut entry, row, "workspaceName", "workspace_name")?;
            entry.insert(
                "enabled".to_string(),
                Value::Bool(required_number(row, "enabled")? == 1.0),
            );
            entry.insert("botUserId".to_string(), optional_string(row, "bot_user_id")?);
            entry.insert("appId".to_string(), optional_string(row, "app_id")?);
            entry.insert(
                "orchestratorAgentId".to_string(),
                optional_string(row, "orchestrator_agent_id")?,
            );
            entry.insert(
                "lastErrorCode".to_string(),
                optional_string(row, "last_error_code")?,
            );
            out.insert("record".to_string(), Value::Object(entry));
            Ok(Value::Object(out))
        }
        Some("link") => {
            let mut entry = Map::new();
            field(&mut entry, row, "linkId", "link_id")?;
            field(&mut entry, row, "connectionId", "connection_id")?;
            field(&mut entry, row, "agentId", "agent_id")?;
            field(&mut entry, row, "platformChannelId", "platform_channel_id")?;
            field(&mut entry, row, "threadKey", "thread_key")?;
            entry.insert(
                "isDirect".to_string(),
                Value::Bool(required_number(row, "is_direct")? == 1.0),
            );
            field(&mut entry, row, "threadId", "thread_id")?;
            field(&mut entry, row, "title", "title")?;
            entry.insert("historyCursor".to_string(), optional_string(row, "history_cursor")?);
            field(&mut entry, row, "updatedAt", "updated_at")?;
            let mut out = Map::new();
            out.insert("link".to_string(), Value::Object(entry));
            Ok(Value::Object(out))
        }
        Some("ping") => {
            let mut entry = Map::new();
            field(&mut entry, row, "userId", "user_id")?;
            field(&mut entry, row, "agentId", "agent_id")?;
            field(&mut entry, row, "text", "text")?;
            field(&mut entry, row, "createdAt", "created_at")?;
            let mut out = Map::new();
            out.insert("ping".to_string(), Value::Object(entry));
            Ok(Value::Object(out))
        }
        Some("role") => {
            let mut entry = Map::new();
            field(&mut entry, row, "id", "role_id")?;
            field(&mut entry, row, "name", "role_name")?;
            let mut out = Map::new();
            out.insert("role".to_string(), Value::Object(entry));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_messaging_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_messaging_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
