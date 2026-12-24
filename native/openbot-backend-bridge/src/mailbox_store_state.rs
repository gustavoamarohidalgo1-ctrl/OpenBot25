use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct EditHold {
    edit_id: String,
    started_at: f64,
}

#[derive(Clone)]
struct MailboxChanges {
    message_ids: IndexSet<String>,
    delivery_ids: IndexSet<String>,
    draft_ids: IndexSet<String>,
    generated_attachment_ids: IndexSet<String>,
    reaction_keys: IndexSet<String>,
    idempotency_upserts: HashMap<String, String>,
    idempotency_deletes: IndexSet<String>,
    idempotency_revision: i64,
}

impl MailboxChanges {
    fn new() -> Self {
        Self {
            message_ids: IndexSet::new(),
            delivery_ids: IndexSet::new(),
            draft_ids: IndexSet::new(),
            generated_attachment_ids: IndexSet::new(),
            reaction_keys: IndexSet::new(),
            idempotency_upserts: HashMap::new(),
            idempotency_deletes: IndexSet::new(),
            idempotency_revision: 0,
        }
    }

    fn clear_sets(&mut self) {
        self.message_ids.clear();
        self.delivery_ids.clear();
        self.draft_ids.clear();
        self.generated_attachment_ids.clear();
        self.reaction_keys.clear();
        self.idempotency_upserts.clear();
        self.idempotency_deletes.clear();
    }

    fn has_any(&self) -> bool {
        !self.message_ids.is_empty()
            || !self.delivery_ids.is_empty()
            || !self.draft_ids.is_empty()
            || !self.generated_attachment_ids.is_empty()
            || !self.reaction_keys.is_empty()
            || !self.idempotency_upserts.is_empty()
            || !self.idempotency_deletes.is_empty()
    }

    fn export_json(&self) -> Value {
        let upserts: Vec<Value> = self
            .idempotency_upserts
            .iter()
            .map(|(k, v)| json!([k, v]))
            .collect();
        json!({
            "messageIds": self.message_ids.iter().cloned().map(Value::String).collect::<Vec<_>>(),
            "deliveryIds": self.delivery_ids.iter().cloned().map(Value::String).collect::<Vec<_>>(),
            "draftIds": self.draft_ids.iter().cloned().map(Value::String).collect::<Vec<_>>(),
            "generatedAttachmentIds": self.generated_attachment_ids.iter().cloned().map(Value::String).collect::<Vec<_>>(),
            "reactionKeys": self.reaction_keys.iter().cloned().map(Value::String).collect::<Vec<_>>(),
            "idempotencyUpserts": upserts,
            "idempotencyDeletes": self.idempotency_deletes.iter().cloned().map(Value::String).collect::<Vec<_>>(),
            "idempotencyRevision": self.idempotency_revision,
        })
    }
}

struct MailboxStoreState {
    queue_updates: HashSet<String>,
    drafts_in_use: HashMap<String, i64>,
    edit_holds: HashMap<String, EditHold>,
    reported_missing_messages: HashSet<String>,
    staged_generated_attachments: HashMap<String, Value>,
    state_generation: i64,
    initialized: bool,
    changes: MailboxChanges,
    snapshots: HashMap<u64, MailboxChanges>,
    next_snapshot_id: u64,
}

impl MailboxStoreState {
    fn new() -> Self {
        Self {
            queue_updates: HashSet::new(),
            drafts_in_use: HashMap::new(),
            edit_holds: HashMap::new(),
            reported_missing_messages: HashSet::new(),
            staged_generated_attachments: HashMap::new(),
            state_generation: 0,
            initialized: false,
            changes: MailboxChanges::new(),
            snapshots: HashMap::new(),
            next_snapshot_id: 1,
        }
    }

    fn change_set_mut(&mut self, bucket: &str) -> Option<&mut IndexSet<String>> {
        match bucket {
            "messageIds" => Some(&mut self.changes.message_ids),
            "deliveryIds" => Some(&mut self.changes.delivery_ids),
            "draftIds" => Some(&mut self.changes.draft_ids),
            "generatedAttachmentIds" => Some(&mut self.changes.generated_attachment_ids),
            "reactionKeys" => Some(&mut self.changes.reaction_keys),
            "idempotencyDeletes" => Some(&mut self.changes.idempotency_deletes),
            _ => None,
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, MailboxStoreState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, MailboxStoreState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn f64_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "mailboxStoreState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, MailboxStoreState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "mailboxStoreState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "mailboxStoreState.isInitialized" => Value::Bool(state.initialized),
        "mailboxStoreState.markInitialized" => {
            state.initialized = true;
            Value::Null
        }
        "mailboxStoreState.stateGeneration" => json!(state.state_generation),
        "mailboxStoreState.bumpGeneration" => {
            state.state_generation += 1;
            json!(state.state_generation)
        }
        "mailboxStoreState.idempotencyRevision" => json!(state.changes.idempotency_revision),
        "mailboxStoreState.bumpIdempotency" => {
            state.changes.idempotency_revision += 1;
            state.state_generation += 1;
            json!({
                "revision": state.changes.idempotency_revision,
                "generation": state.state_generation
            })
        }
        "mailboxStoreState.queueUpdateHas" => {
            Value::Bool(state.queue_updates.contains(text_field(input, "deliveryId")?))
        }
        "mailboxStoreState.queueUpdateAdd" => {
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            Value::Bool(state.queue_updates.insert(delivery_id))
        }
        "mailboxStoreState.queueUpdateDelete" => {
            Value::Bool(state.queue_updates.remove(text_field(input, "deliveryId")?))
        }
        "mailboxStoreState.draftInUseHas" => {
            Value::Bool(state.drafts_in_use.contains_key(text_field(input, "draftId")?))
        }
        "mailboxStoreState.draftHoldAcquire" => {
            for item in array_field(input, "draftIds")? {
                if let Some(id) = item.as_str() {
                    let count = state.drafts_in_use.entry(id.to_string()).or_insert(0);
                    *count += 1;
                }
            }
            Value::Null
        }
        "mailboxStoreState.draftHoldRelease" => {
            for item in array_field(input, "draftIds")? {
                if let Some(id) = item.as_str() {
                    let next = state.drafts_in_use.get(id).copied().unwrap_or(1) - 1;
                    if next > 0 {
                        state.drafts_in_use.insert(id.to_string(), next);
                    } else {
                        state.drafts_in_use.remove(id);
                    }
                }
            }
            Value::Null
        }
        "mailboxStoreState.editHoldSet" => {
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            let edit_id = text_field(input, "editId")?.to_string();
            let started_at = f64_field(input, "startedAt")?;
            state
                .edit_holds
                .insert(delivery_id, EditHold { edit_id, started_at });
            Value::Null
        }
        "mailboxStoreState.editHoldDelete" => {
            Value::Bool(state.edit_holds.remove(text_field(input, "deliveryId")?).is_some())
        }
        "mailboxStoreState.editHoldActive" => {
            let delivery_id = text_field(input, "deliveryId")?;
            let edit_id = text_field(input, "editId")?;
            let now = f64_field(input, "now")?;
            let max_age_ms = f64_field(input, "maxAgeMs")?;
            let active = state.edit_holds.get(delivery_id).is_some_and(|hold| {
                hold.edit_id == edit_id && now - hold.started_at < max_age_ms
            });
            Value::Bool(active)
        }
        "mailboxStoreState.editHoldIds" => {
            let mut seen = IndexSet::new();
            for hold in state.edit_holds.values() {
                seen.insert(hold.edit_id.clone());
            }
            Value::Array(seen.into_iter().map(Value::String).collect())
        }
        "mailboxStoreState.markMissingReported" => {
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            Value::Bool(state.reported_missing_messages.insert(delivery_id))
        }
        "mailboxStoreState.stagedPutMany" => {
            for entry in array_field(input, "attachments")? {
                if let Some(obj) = entry.as_object()
                    && let Some(id) = obj.get("id").and_then(Value::as_str)
                {
                    state
                        .staged_generated_attachments
                        .insert(id.to_string(), entry.clone());
                }
            }
            Value::Null
        }
        "mailboxStoreState.stagedGet" => state
            .staged_generated_attachments
            .get(text_field(input, "id")?)
            .cloned()
            .unwrap_or(Value::Null),
        "mailboxStoreState.stagedTakeMany" => {
            let mut removed = Vec::new();
            for item in array_field(input, "ids")? {
                if let Some(id) = item.as_str()
                    && let Some(value) = state.staged_generated_attachments.remove(id)
                {
                    removed.push(value);
                }
            }
            Value::Array(removed)
        }
        "mailboxStoreState.stagedDeleteMany" => {
            for item in array_field(input, "ids")? {
                if let Some(id) = item.as_str() {
                    state.staged_generated_attachments.remove(id);
                }
            }
            Value::Null
        }
        "mailboxStoreState.changeAdd" => {
            let bucket = text_field(input, "bucket")?;
            let id = text_field(input, "id")?.to_string();
            let set = state.change_set_mut(bucket).ok_or_else(invalid)?;
            set.insert(id);
            Value::Null
        }
        "mailboxStoreState.changeAddMany" => {
            let bucket = text_field(input, "bucket")?;
            let ids = array_field(input, "ids")?.clone();
            let set = state.change_set_mut(bucket).ok_or_else(invalid)?;
            for item in ids {
                if let Some(id) = item.as_str() {
                    set.insert(id.to_string());
                }
            }
            Value::Null
        }
        "mailboxStoreState.changeDelete" => {
            let bucket = text_field(input, "bucket")?;
            let id = text_field(input, "id")?;
            let set = state.change_set_mut(bucket).ok_or_else(invalid)?;
            set.shift_remove(id);
            Value::Null
        }
        "mailboxStoreState.changeDeleteMany" => {
            let bucket = text_field(input, "bucket")?;
            let ids = array_field(input, "ids")?.clone();
            let set = state.change_set_mut(bucket).ok_or_else(invalid)?;
            for item in ids {
                if let Some(id) = item.as_str() {
                    set.shift_remove(id);
                }
            }
            Value::Null
        }
        "mailboxStoreState.changeIdempotencyUpsert" => {
            let key = text_field(input, "key")?.to_string();
            let message_id = text_field(input, "messageId")?.to_string();
            state.changes.idempotency_deletes.shift_remove(&key);
            state.changes.idempotency_upserts.insert(key, message_id);
            Value::Null
        }
        "mailboxStoreState.changeIdempotencyDelete" => {
            let key = text_field(input, "key")?.to_string();
            state.changes.idempotency_upserts.remove(&key);
            state.changes.idempotency_deletes.insert(key);
            Value::Null
        }
        "mailboxStoreState.changesHasAny" => Value::Bool(state.changes.has_any()),
        "mailboxStoreState.changesDeliveryIds" => Value::Array(
            state
                .changes
                .delivery_ids
                .iter()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
        "mailboxStoreState.changesExport" => state.changes.export_json(),
        "mailboxStoreState.clearChanges" => {
            state.state_generation += 1;
            state.changes.clear_sets();
            json!(state.state_generation)
        }
        "mailboxStoreState.snapshotChanges" => {
            let id = state.next_snapshot_id;
            state.next_snapshot_id += 1;
            state.snapshots.insert(id, state.changes.clone());
            json!({ "snapshotId": id })
        }
        "mailboxStoreState.restoreChanges" => {
            let id = u64_field(input, "snapshotId")?;
            if let Some(snapshot) = state.snapshots.remove(&id) {
                state.changes = snapshot;
            }
            Value::Null
        }
        "mailboxStoreState.discardSnapshot" => {
            let id = u64_field(input, "snapshotId")?;
            state.snapshots.remove(&id);
            Value::Null
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
