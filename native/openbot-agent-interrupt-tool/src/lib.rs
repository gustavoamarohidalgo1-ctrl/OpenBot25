use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn sent_by(entry: &Value, agent_id: &str) -> bool {
    entry.get("senderKind").and_then(Value::as_str) == Some("agent")
        && entry.get("senderAgentId").and_then(Value::as_str) == Some(agent_id)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "ownedBy" => {
            let caller = request.get("callerAgentId").and_then(Value::as_str).ok_or_else(invalid)?;
            let deliveries = request.get("deliveries").and_then(Value::as_array).ok_or_else(invalid)?;
            bool_result(!deliveries.is_empty() && deliveries.iter().all(|entry| sent_by(entry, caller)))
        }
        "anySentBy" => {
            let caller = request.get("callerAgentId").and_then(Value::as_str).ok_or_else(invalid)?;
            let deliveries = request.get("deliveries").and_then(Value::as_array).ok_or_else(invalid)?;
            bool_result(deliveries.iter().any(|entry| sent_by(entry, caller)))
        }
        "queuedIds" => {
            let caller = request.get("callerAgentId").and_then(Value::as_str).ok_or_else(invalid)?;
            let deliveries = request.get("deliveries").and_then(Value::as_array).ok_or_else(invalid)?;
            let ids: Vec<Value> = deliveries
                .iter()
                .filter(|entry| {
                    entry.get("status").and_then(Value::as_str) == Some("queued")
                        && sent_by(entry, caller)
                        && !(entry.get("replyToMessageId").and_then(Value::as_str).is_some()
                            && entry.get("expectsReply").and_then(Value::as_bool) == Some(false))
                })
                .filter_map(|entry| entry.get("id").and_then(Value::as_str).map(str::to_string))
                .map(Value::String)
                .collect();
            let mut result = Map::new();
            result.insert("ids".to_string(), Value::Array(ids));
            Ok(Value::Object(result))
        }
        "activeTurnPick" => {
            let snapshot = request
                .get("snapshotTurnId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty());
            let found: Option<String> = match snapshot {
                Some(value) => Some(value.to_string()),
                None => {
                    let agent_id = request.get("agentId").and_then(Value::as_str).ok_or_else(invalid)?;
                    let deliveries = request.get("deliveries").and_then(Value::as_array).ok_or_else(invalid)?;
                    deliveries
                        .iter()
                        .find(|entry| {
                            entry.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
                                && entry.get("turnId").and_then(Value::as_str).is_some_and(|turn| !turn.is_empty())
                                && entry.get("laneNull").and_then(Value::as_bool) == Some(true)
                        })
                        .and_then(|entry| entry.get("turnId").and_then(Value::as_str).map(str::to_string))
                }
            };
            let mut result = Map::new();
            result.insert("turnId".to_string(), found.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "notifyText" => {
            let mut parts: Vec<String> = Vec::new();
            match request.get("messageId").and_then(Value::as_str) {
                Some(message_id) => parts.push(format!("I interrupted your turn for my message {message_id}.")),
                None => parts.push("I interrupted the turn that you ran for my message.".to_string()),
            }
            if let Some(reason) = request.get("reason").and_then(Value::as_str)
                && !reason.is_empty()
            {
                parts.push(format!("Reason: {reason}"));
            }
            parts.push(
                "Do not resume that work unless I send you a new request. I do not need a result for it, and I do not need a reply to this notice."
                    .to_string(),
            );
            string_result(&parts.join("\n"))
        }
        "firstMessageId" => {
            let deliveries = request.get("deliveries").and_then(Value::as_array).ok_or_else(invalid)?;
            let found = deliveries
                .first()
                .and_then(|entry| entry.get("messageId").and_then(Value::as_str).map(str::to_string));
            let mut result = Map::new();
            result.insert("messageId".to_string(), found.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_interrupt_tool_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_interrupt_tool_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
