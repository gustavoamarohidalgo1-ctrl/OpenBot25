use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

#[derive(PartialEq)]
struct ReconciledKey {
    thread_id: String,
    revision: i64,
    message_change_sequence: Option<i64>,
    mailbox_generation: i64,
    live_revision: Option<i64>,
    live_message_count: Option<i64>,
}

struct MailboxSyncState {
    awaited_signatures: HashMap<String, String>,
    reconciled_keys: HashMap<String, ReconciledKey>,
}

impl MailboxSyncState {
    fn new() -> Self {
        Self {
            awaited_signatures: HashMap::new(),
            reconciled_keys: HashMap::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, MailboxSyncState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, MailboxSyncState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_str<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn parse_reconciled_key(value: &Value) -> Result<ReconciledKey, String> {
    let obj = value.as_object().ok_or_else(invalid)?;
    Ok(ReconciledKey {
        thread_id: text_field(obj, "threadId")?.to_string(),
        revision: obj.get("revision").and_then(Value::as_i64).ok_or_else(invalid)?,
        message_change_sequence: obj.get("messageChangeSequence").and_then(Value::as_i64),
        mailbox_generation: obj
            .get("mailboxGeneration")
            .and_then(Value::as_i64)
            .ok_or_else(invalid)?,
        live_revision: obj.get("liveRevision").and_then(Value::as_i64),
        live_message_count: obj.get("liveMessageCount").and_then(Value::as_i64),
    })
}

fn sync_delivery_decision(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "contextFound") || !flag(input, "messageFound") {
        return Ok(json!({ "code": "skip", "resolvedTurnId": null, "updateNotes": false }));
    }
    let resolved = opt_str(input, "planTurnId")
        .or_else(|| opt_str(input, "resumeTurnId"))
        .or_else(|| opt_str(input, "deliveryTurnId"));
    let delivery_id = text_field(input, "deliveryId")?;
    let Some(turn_id) = resolved else {
        return Ok(json!({ "code": "deleteTurnId", "resolvedTurnId": null, "updateNotes": false }));
    };
    Ok(json!({
        "code": "setTurnId",
        "resolvedTurnId": turn_id,
        "updateNotes": turn_id != delivery_id
    }))
}

fn has_open_outgoing(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let open = entries.iter().any(|entry| {
        entry.get("direction").and_then(Value::as_str) == Some("outgoing")
            && entry
                .get("statuses")
                .and_then(Value::as_array)
                .is_some_and(|statuses| {
                    statuses.iter().any(|status| {
                        matches!(status.as_str(), Some("queued" | "starting" | "running"))
                    })
                })
    });
    Ok(Value::Bool(open))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = request.as_object().ok_or_else(invalid)?;
    let op = text_field(input, "op")?;
    match op {
        "mailboxSyncState.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, MailboxSyncState::new());
            return value_result(json!({ "instance": instance }));
        }
        "mailboxSyncState.drop" => {
            let instance = input
                .get("instance")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            instances()?.remove(&instance);
            return value_result(Value::Null);
        }
        "mailboxSyncState.syncDeliveryDecision" => {
            return value_result(sync_delivery_decision(input)?);
        }
        "mailboxSyncState.refreshOpenDecision" => {
            return value_result(Value::Bool(
                flag(input, "directionOutgoing") && flag(input, "anyOpenStatus"),
            ));
        }
        "mailboxSyncState.reconcileThreadDecision" => {
            return value_result(Value::Bool(!flag(input, "sameContent")));
        }
        "mailboxSyncState.persistChangesGuard" => {
            let changed = input.get("changedCount").and_then(Value::as_u64).unwrap_or(0);
            let removed = input.get("removedCount").and_then(Value::as_u64).unwrap_or(0);
            return value_result(Value::Bool(changed > 0 || removed > 0));
        }
        "mailboxSyncState.emitQueueDecision" => {
            let code = if flag(input, "changed") {
                "emit"
            } else if !flag(input, "published") {
                "publish"
            } else {
                "none"
            };
            return value_result(Value::String(code.to_string()));
        }
        "mailboxSyncState.hasOpenOutgoing" => {
            return value_result(has_open_outgoing(input)?);
        }
        "mailboxSyncState.sameStoredJson" => {
            let left = text_field(input, "left")?;
            let right = text_field(input, "right")?;
            return value_result(Value::Bool(left == right));
        }
        _ => {}
    }
    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "mailboxSyncState.diffAwaited" => {
            let entries = input
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut next: HashMap<String, String> = HashMap::new();
            for entry in entries {
                let obj = entry.as_object().ok_or_else(invalid)?;
                let sender = text_field(obj, "senderAgentId")?;
                let delivery = text_field(obj, "deliveryId")?;
                let status = text_field(obj, "status")?;
                let entry_text = format!("{delivery}:{status};");
                next.entry(sender.to_string())
                    .and_modify(|existing| existing.push_str(&entry_text))
                    .or_insert(entry_text);
            }
            let previous = std::mem::replace(&mut state.awaited_signatures, next);
            let mut seen = HashSet::new();
            let mut changed = Vec::new();
            for key in previous.keys().chain(state.awaited_signatures.keys()) {
                if seen.insert(key) && previous.get(key) != state.awaited_signatures.get(key) {
                    changed.push(Value::String(key.clone()));
                }
            }
            Value::Array(changed)
        }
        "mailboxSyncState.matchesReconciled" => {
            let agent_id = text_field(input, "agentId")?;
            let same_live = flag(input, "sameLiveRef");
            let candidate = parse_reconciled_key(input.get("key").ok_or_else(invalid)?)?;
            let matches = same_live
                && state
                    .reconciled_keys
                    .get(agent_id)
                    .is_some_and(|existing| existing == &candidate);
            Value::Bool(matches)
        }
        "mailboxSyncState.setReconciled" => {
            let agent_id = text_field(input, "agentId")?.to_string();
            let key = parse_reconciled_key(input.get("key").ok_or_else(invalid)?)?;
            state.reconciled_keys.insert(agent_id, key);
            Value::Null
        }
        "mailboxSyncState.deleteReconciled" => {
            let agent_id = text_field(input, "agentId")?;
            state.reconciled_keys.remove(agent_id);
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
