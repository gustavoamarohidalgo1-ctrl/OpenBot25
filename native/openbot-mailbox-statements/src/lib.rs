use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn statement_for(key: &str) -> Option<&'static str> {
    match key {
        "olderEventsDelete" => Some(
            "DELETE FROM orchestration_events\n       WHERE aggregate_type = 'mailbox' AND aggregate_id = 'mailbox' AND sequence < ?\n       RETURNING command_id",
        ),
        "messageUpsert" => Some(
            "\n      INSERT INTO projection_mailbox_messages\n        (message_id, sender_kind, sender_agent_id, text, reply_to_message_id, created_at, message_json, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(message_id) DO UPDATE SET\n        sender_kind = excluded.sender_kind,\n        sender_agent_id = excluded.sender_agent_id,\n        text = excluded.text,\n        reply_to_message_id = excluded.reply_to_message_id,\n        created_at = excluded.created_at,\n        message_json = excluded.message_json,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_mailbox_messages.message_json IS NOT excluded.message_json\n    ",
        ),
        "messageDelete" => Some("DELETE FROM projection_mailbox_messages WHERE message_id = ?"),
        "messageJson" => Some("SELECT message_json FROM projection_mailbox_messages WHERE message_id = ?"),
        "deliveryUpsert" => Some(
            "\n      INSERT INTO projection_deliveries\n        (delivery_id, message_id, recipient_agent_id, status, turn_id, error, created_at, delivery_json, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(delivery_id) DO UPDATE SET\n        message_id = excluded.message_id,\n        recipient_agent_id = excluded.recipient_agent_id,\n        status = excluded.status,\n        turn_id = excluded.turn_id,\n        error = excluded.error,\n        created_at = excluded.created_at,\n        delivery_json = excluded.delivery_json,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_deliveries.delivery_json IS NOT excluded.delivery_json\n    ",
        ),
        "deliveryDelete" => Some("DELETE FROM projection_deliveries WHERE delivery_id = ?"),
        "queueUpsert" => Some(
            "\n      INSERT INTO projection_queue_state\n        (agent_id, paused, metadata_json, last_event_sequence) VALUES (?, ?, ?, ?)\n      ON CONFLICT(agent_id) DO UPDATE SET\n        paused = excluded.paused,\n        metadata_json = excluded.metadata_json,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_queue_state.paused IS NOT excluded.paused\n        OR projection_queue_state.metadata_json IS NOT excluded.metadata_json\n    ",
        ),
        "queueStateDelete" => Some(
            "DELETE FROM projection_queue_state WHERE agent_id NOT IN (SELECT value FROM json_each(?))",
        ),
        "reactionUpsert" => Some(
            "\n      INSERT INTO projection_reactions\n        (agent_id, message_id, actor_kind, actor_agent_id, emoji, updated_at, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(agent_id, message_id, actor_kind, actor_agent_id) DO UPDATE SET\n        emoji = excluded.emoji,\n        updated_at = excluded.updated_at,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_reactions.emoji IS NOT excluded.emoji\n        OR projection_reactions.updated_at IS NOT excluded.updated_at\n    ",
        ),
        "reactionDelete" => Some(
            "DELETE FROM projection_reactions\n       WHERE agent_id = ? AND message_id = ? AND actor_kind = ? AND actor_agent_id = ?",
        ),
        "attachmentUpsert" => Some(
            "\n      INSERT INTO projection_attachments\n        (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(attachment_id) DO UPDATE SET\n        owner_kind = excluded.owner_kind,\n        owner_id = excluded.owner_id,\n        name = excluded.name,\n        path = excluded.path,\n        metadata_json = excluded.metadata_json,\n        created_at = excluded.created_at,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_attachments.owner_kind IS NOT excluded.owner_kind\n        OR projection_attachments.owner_id IS NOT excluded.owner_id\n        OR projection_attachments.name IS NOT excluded.name\n        OR projection_attachments.path IS NOT excluded.path\n        OR projection_attachments.metadata_json IS NOT excluded.metadata_json\n    ",
        ),
        "attachmentDelete" => Some(
            "DELETE FROM projection_attachments WHERE attachment_id = ? AND owner_kind = ? AND owner_id = ?",
        ),
        "idempotencyUpsert" => Some(
            "\n      INSERT INTO projection_mailbox_idempotency (idempotency_key, message_id)\n      VALUES (?, ?)\n      ON CONFLICT(idempotency_key) DO UPDATE SET\n        message_id = excluded.message_id\n      WHERE projection_mailbox_idempotency.message_id IS NOT excluded.message_id\n    ",
        ),
        "idempotencyDelete" => Some(
            "DELETE FROM projection_mailbox_idempotency WHERE idempotency_key = ?",
        ),
        "outboxInsert" => Some(
            "\n      INSERT OR IGNORE INTO file_deletion_outbox\n        (id, path, reason, created_at, attempts, last_error)\n      VALUES (?, ?, ?, ?, 0, NULL)\n    ",
        ),
        _ => None,
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "mailboxStatementAll" => {
            let key = request
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let stored = match statement_for(key) {
                Some(sql) => Value::String(sql.to_string()),
                None => Value::Null,
            };
            value_result(stored)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mailbox_statements_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mailbox_statements_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
