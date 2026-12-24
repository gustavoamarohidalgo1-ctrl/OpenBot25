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

fn pinner_value(kind: &str, by_id: Option<String>, by_name: Option<String>) -> Value {
    let mut pinner = Map::new();
    let id_nonempty = matches!(&by_id, Some(id) if !id.is_empty());
    if kind == "agent" && id_nonempty {
        pinner.insert("kind".to_string(), Value::String("agent".to_string()));
        pinner.insert("agentId".to_string(), Value::String(by_id.unwrap()));
        return Value::Object(pinner);
    }
    pinner.insert("kind".to_string(), Value::String("person".to_string()));
    let sender = if let (Some(id), Some(name)) = (&by_id, &by_name) {
        if id.is_empty() {
            Value::Null
        } else {
            let mut sender = Map::new();
            sender.insert("id".to_string(), Value::String(id.clone()));
            sender.insert("name".to_string(), Value::String(name.clone()));
            Value::Object(sender)
        }
    } else {
        Value::Null
    };
    pinner.insert("sender".to_string(), sender);
    Value::Object(pinner)
}

fn pinned_row_head_op(request: &Value) -> Result<Value, String> {
    let Some(thread_id) = as_string(request.get("threadId")) else {
        return Ok(bad_column("thread_id"));
    };
    let Some(message_json) = as_string(request.get("messageJson")) else {
        return Ok(bad_column("message_json"));
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("threadId".to_string(), Value::String(thread_id));
    result.insert("messageJson".to_string(), Value::String(message_json));
    Ok(Value::Object(result))
}

fn pinned_row_tail_op(request: &Value) -> Result<Value, String> {
    let Some(pinned_at) = as_string(request.get("pinnedAt")) else {
        return Ok(bad_column("pinned_at"));
    };
    let Some(kind) = as_string(request.get("kind")) else {
        return Ok(bad_column("pinned_by_kind"));
    };
    let by_id = as_string(request.get("byId"));
    let by_name = as_string(request.get("byName"));
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("pinnedAt".to_string(), Value::String(pinned_at));
    result.insert("pinner".to_string(), pinner_value(&kind, by_id, by_name));
    Ok(Value::Object(result))
}

fn pinner_op(request: &Value) -> Result<Value, String> {
    let Some(kind) = as_string(request.get("kind")) else {
        return Ok(bad_column("pinned_by_kind"));
    };
    let by_id = as_string(request.get("byId"));
    let by_name = as_string(request.get("byName"));
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("pinner".to_string(), pinner_value(&kind, by_id, by_name));
    Ok(Value::Object(result))
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn pin_columns_op(request: &Value) -> Result<Value, String> {
    let kind = match request.get("kind") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let agent_id = optional_string(request, "agentId")?;
    let sender_id = optional_string(request, "senderId")?;
    let sender_name = optional_string(request, "senderName")?;
    let (id, name) = if kind == "agent" {
        (agent_id, None)
    } else {
        (sender_id, sender_name)
    };
    let mut result = Map::new();
    result.insert("id".to_string(), id.map_or(Value::Null, Value::String));
    result.insert("name".to_string(), name.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn pin_columns_from_op(request: &Value) -> Result<Value, String> {
    let pinned = request
        .get("pinnedBy")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let kind = pinned.get("kind").and_then(Value::as_str).ok_or_else(invalid)?;
    let (id, name) = if kind == "agent" {
        let agent_id = pinned
            .get("agentId")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        (Some(agent_id.to_string()), None)
    } else if kind == "person" {
        match pinned.get("sender") {
            Some(Value::Null) => (None, None),
            Some(Value::Object(sender)) => {
                let id = sender
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let name = sender
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                (Some(id.to_string()), Some(name.to_string()))
            }
            _ => return Err(invalid()),
        }
    } else {
        return Err(invalid());
    };
    let mut result = Map::new();
    result.insert("id".to_string(), id.map_or(Value::Null, Value::String));
    result.insert("name".to_string(), name.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pinnedRowHead" => pinned_row_head_op(&request),
        "pinnedRowTail" => pinned_row_tail_op(&request),
        "pinner" => pinner_op(&request),
        "pinColumns" => pin_columns_op(&request),
        "pinColumnsFrom" => pin_columns_from_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_pinned_thread_messages_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_pinned_thread_messages_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
