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

fn get_bool(request: &Value, key: &str) -> bool {
    request.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn ms_op_sync_mailbox_messages(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let messages: Vec<Value> = record
        .get("messages")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).map(|info| Value::Object(info.clone())).collect())
        .unwrap_or_default();
    let mailbox_copies: Vec<Value> = record
        .get("mailboxCopies")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).map(|info| Value::Object(info.clone())).collect())
        .unwrap_or_default();
    let incoming: Vec<Value> = record
        .get("incomingMailboxMessages")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).map(|info| Value::Object(info.clone())).collect())
        .unwrap_or_default();
    let copy_flags: Vec<bool> = record
        .get("copyFlags")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item == &Value::Bool(true)).collect())
        .unwrap_or_default();
    let reactions_map = record.get("reactionsById").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut merged: Vec<Value> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if copy_flags.get(index).copied().unwrap_or(false) {
            continue;
        }
        merged.push(message.clone());
    }
    let mut indexes: Vec<(String, usize)> = merged
        .iter()
        .enumerate()
        .map(|(index, message)| (text_of(message, "id"), index))
        .collect();
    for mailbox_message in &incoming {
        let id = text_of(mailbox_message, "id");
        match indexes.iter().position(|known| known.0 == id) {
            Some(at) => merged[at] = mailbox_message.clone(),
            None => {
                indexes.push((id, merged.len()));
                merged.push(mailbox_message.clone());
            }
        }
    }
    let read_ids: Vec<String> = mailbox_copies.iter().map(|message| text_of(message, "id")).collect();
    let refresh_ids: Vec<Value> = merged
        .iter()
        .filter(|message| !read_ids.iter().any(|known| known == &text_of(message, "id")))
        .map(|message| Value::String(text_of(message, "id")))
        .collect();
    let mut reactions_of = |message: &Value| -> Vec<Value> {
        let id = text_of(message, "id");
        reactions_map
            .iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .and_then(|entry| entry.get("list").and_then(Value::as_array).cloned())
            .unwrap_or_default()
    };
    let final_messages: Vec<Value> = merged
        .iter()
        .map(|message| {
            let mut entry = message.as_object().cloned().unwrap_or_default();
            let list = reactions_of(message);
            let reaction = list
                .iter()
                .find(|item| item.get("actor").and_then(Value::as_object).and_then(|actor| actor.get("kind")).and_then(Value::as_str) == Some("user"))
                .and_then(|item| item.get("emoji").and_then(Value::as_str).map(|text| Value::String(text.to_string())))
                .unwrap_or(Value::Null);
            entry.insert("reactions".to_string(), Value::Array(list));
            entry.insert("reaction".to_string(), reaction);
            Value::Object(entry)
        })
        .collect();
    let mut out = Map::new();
    out.insert("messages".to_string(), Value::Array(final_messages));
    out.insert("refreshIds".to_string(), Value::Array(refresh_ids));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ms_op_reconcile_thread_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let same = record.get("sameContent") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("persist".to_string(), Value::Bool(!same));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ms_op_emit_queue_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("signatureChanged") {
        "emit"
    } else if !flag("hasPublished") {
        "publish"
    } else {
        "none"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ms_op_persist_changes_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let changed = record.get("changedCount").and_then(Value::as_f64).unwrap_or(0.0);
    let removed = record.get("removedCount").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert(
        "persist".to_string(),
        Value::Bool(changed > 0.0 || removed > 0.0),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ms_op_refresh_open_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let proceed = flag("directionOutgoing") && flag("anyOpenStatus");
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ms_op_sync_delivery_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|value| value.to_string())
    };
    let resolved = text("planTurnId")
        .or_else(|| text("resumeTurnId"))
        .or_else(|| text("deliveryTurnId"));
    let delivery_id = text("deliveryId").unwrap_or_default();
    let code = if !flag("contextFound") || !flag("messageFound") {
        "skip"
    } else if resolved.is_none() {
        "deleteTurnId"
    } else {
        "setTurnId"
    };
    let update_notes = resolved.is_some() && resolved.as_deref() != Some(delivery_id.as_str());
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "resolvedTurnId".to_string(),
        resolved.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert("updateNotes".to_string(), Value::Bool(update_notes));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "syncDeliveryDecision" => ms_op_sync_delivery_decision(&request),
        "refreshOpenDecision" => ms_op_refresh_open_decision(&request),
        "persistChangesGuard" => ms_op_persist_changes_guard(&request),
        "emitQueueDecision" => ms_op_emit_queue_decision(&request),
        "reconcileThreadDecision" => ms_op_reconcile_thread_decision(&request),
        "syncMailboxMessages" => ms_op_sync_mailbox_messages(&request),
        "sameThreadKey" => bool_result(
            request.get("threadId") == request.get("otherThreadId")
                && request.get("revision") == request.get("otherRevision")
                && request.get("messageChangeSequence") == request.get("otherMessageChangeSequence")
                && request.get("mailboxGeneration") == request.get("otherMailboxGeneration")
                && get_bool(&request, "liveSame")
                && request.get("liveRevision") == request.get("otherLiveRevision")
                && request.get("liveMessageCount") == request.get("otherLiveMessageCount"),
        ),
        "hasOpenOutgoing" => {
            let messages = request.get("messages").and_then(Value::as_array).ok_or_else(invalid)?;
            let open = ["queued", "starting", "running"];
            bool_result(messages.iter().any(|message| {
                message.get("direction").and_then(Value::as_str) == Some("outgoing")
                    && message
                        .get("statuses")
                        .and_then(Value::as_array)
                        .is_some_and(|statuses| {
                            statuses
                                .iter()
                                .any(|status| status.as_str().is_some_and(|entry| open.contains(&entry)))
                        })
            }))
        }
        "sameStoredJson" => {
            let left: Value = serde_json::from_str(
                request.get("leftJson").and_then(Value::as_str).ok_or_else(invalid)?,
            )
            .map_err(|_| invalid())?;
            let right: Value = serde_json::from_str(
                request.get("rightJson").and_then(Value::as_str).ok_or_else(invalid)?,
            )
            .map_err(|_| invalid())?;
            bool_result(left == right)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mailbox_sync_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mailbox_sync_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
