use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

fn interrupt_marker(text: &str) -> bool {
    match text
        .trim_matches(is_js_whitespace)
        .strip_prefix("[Request interrupted by user")
    {
        Some(rest) => rest.ends_with(']') && !rest[..rest.len() - 1].contains(']'),
        None => false,
    }
}

fn claude_marker(op: &str, text: &str) -> Option<bool> {
    match op {
        "isClaudeTaskNotification" => Some(
            text.starts_with("<task-notification>") || text.starts_with("<openbot_lost_background_work>"),
        ),
        "isClaudeCompactionSummary" => Some(text.starts_with(
            "This session is being continued from a previous conversation that ran out of context.",
        )),
        "isClaudeLocalCommand" => {
            let trimmed = text.trim_start_matches(is_js_whitespace);
            Some(
                trimmed.starts_with("<command-name>")
                    || trimmed.starts_with("<local-command-stdout>")
                    || trimmed.starts_with("<local-command-stderr>"),
            )
        }
        "isClaudeInterruptMarker" => Some(interrupt_marker(text)),
        _ => None,
    }
}

fn run_mailbox_copy(request: &Value) -> Option<Value> {
    if request
        .get("deliveryPresent")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Some(json!({ "value": false }));
    }
    if request.get("exchangeId").and_then(Value::as_str).is_some() {
        let has_exchange = request
            .get("mailboxHasExchange")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        return Some(json!({ "value": has_exchange }));
    }
    if request.get("author").and_then(Value::as_str) != Some("user") {
        return Some(json!({ "value": false }));
    }
    let teammates = request.get("teammates")?.as_array()?;
    if teammates.is_empty() {
        return Some(json!({ "value": false }));
    }
    let matched = teammates.iter().all(|entry| {
        entry.get("exists").and_then(Value::as_bool) == Some(true)
            && entry.get("promptOf").and_then(Value::as_bool) == Some(true)
    });
    Some(json!({ "value": matched }))
}

fn run_incoming_exchange(request: &Value) -> Option<Value> {
    let message_id = request.get("messageId")?.as_str()?;
    let sender_agent_id = request.get("senderAgentId")?.as_str()?;
    let recipient_agent_id = request.get("recipientAgentId")?.as_str()?;
    let reply_to = match request.get("replyToMessageId") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Null) => Value::Null,
        _ => return None,
    };
    let mut exchange = Map::new();
    exchange.insert("direction".to_string(), Value::String("incoming".to_string()));
    exchange.insert("messageId".to_string(), Value::String(message_id.to_string()));
    exchange.insert("senderAgentId".to_string(), Value::String(sender_agent_id.to_string()));
    exchange.insert(
        "recipientAgentIds".to_string(),
        Value::Array(vec![Value::String(recipient_agent_id.to_string())]),
    );
    exchange.insert("replyToMessageId".to_string(), reply_to);
    exchange.insert("deliveries".to_string(), Value::Array(Vec::new()));
    if request.get("expectsReply") == Some(&Value::Bool(false)) {
        exchange.insert("expectsReply".to_string(), Value::Bool(false));
    }
    if let Some(Value::String(task_id)) = request.get("senderTaskId")
        && !task_id.is_empty()
    {
        exchange.insert("senderTaskId".to_string(), Value::String(task_id.clone()));
    }
    Some(json!({ "exchange": Value::Object(exchange) }))
}

fn handle(request: &Value) -> Option<Value> {
    let op = request.get("op")?.as_str()?;
    if let Some(matched) = claude_marker(op, request.get("text").and_then(Value::as_str).unwrap_or("")) {
        return Some(json!({ "value": matched }));
    }
    match op {
        "normalizeCompletionStatus" => {
            let normalized = match request.get("status").and_then(Value::as_str).unwrap_or("") {
                "failed" => "failed",
                "interrupted" => "interrupted",
                _ => "completed",
            };
            Some(json!({ "value": normalized }))
        }
        "isMailboxMessageCopy" => run_mailbox_copy(request),
        "threadTurnBaseTime" => {
            let chosen = ["deliveryMs", "startedAtMs"]
                .iter()
                .find_map(|key| request.get(*key).filter(|value| value.is_number()).cloned())
                .or_else(|| request.get("nowMs").filter(|value| value.is_number()).cloned())?;
            Some(json!({ "value": chosen }))
        }
        "newAssistantMessage" => Some(json!({
            "message": {
                "id": request.get("id").cloned().unwrap_or(Value::Null),
                "turnId": request.get("turnId").cloned().unwrap_or(Value::Null),
                "author": "assistant",
                "text": "",
                "createdAt": request.get("nowIso").cloned().unwrap_or(Value::Null),
                "status": "streaming",
                "itemType": "agentMessage"
            }
        })),
        "incomingAgentExchange" => run_incoming_exchange(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_conversation_merge_helpers_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_claude_markers_including_utf8() {
        assert_eq!(
            handle(&json!({
                "op": "isClaudeInterruptMarker",
                "text": "  [Request interrupted by user — café]  "
            }))
            .unwrap(),
            json!({ "value": true })
        );
        assert_eq!(
            handle(&json!({
                "op": "isClaudeLocalCommand",
                "text": "\n<command-name>/clear</command-name>"
            }))
            .unwrap(),
            json!({ "value": true })
        );
    }

    #[test]
    fn normalizes_completion_status_and_base_time() {
        assert_eq!(
            handle(&json!({ "op": "normalizeCompletionStatus", "status": "interrupted" })).unwrap(),
            json!({ "value": "interrupted" })
        );
        assert_eq!(
            handle(&json!({ "op": "normalizeCompletionStatus", "status": "other" })).unwrap(),
            json!({ "value": "completed" })
        );
        assert_eq!(
            handle(&json!({
                "op": "threadTurnBaseTime",
                "deliveryMs": null,
                "startedAtMs": 1234,
                "nowMs": 5678
            }))
            .unwrap(),
            json!({ "value": 1234 })
        );
    }

    #[test]
    fn builds_incoming_agent_exchange_and_assistant_message() {
        let exchange = handle(&json!({
            "op": "incomingAgentExchange",
            "messageId": "m1",
            "senderAgentId": "a1",
            "recipientAgentId": "a2",
            "replyToMessageId": null,
            "expectsReply": false,
            "senderTaskId": "task-1"
        }))
        .unwrap();
        assert_eq!(exchange["exchange"]["direction"], "incoming");
        assert_eq!(exchange["exchange"]["expectsReply"], false);
        assert_eq!(exchange["exchange"]["senderTaskId"], "task-1");

        let message = handle(&json!({
            "op": "newAssistantMessage",
            "id": "msg-1",
            "turnId": "turn-1",
            "nowIso": "2026-12-13T00:00:00Z"
        }))
        .unwrap();
        assert_eq!(message["message"]["status"], "streaming");
    }
}
