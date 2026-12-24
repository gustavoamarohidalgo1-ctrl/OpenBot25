use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, RecoveryState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, RecoveryState>>, String> {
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

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn text_list(input: &Map<String, Value>, key: &str) -> Result<HashSet<String>, String> {
    let items = input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut values = HashSet::new();
    for item in items {
        values.insert(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(values)
}

struct RecoveryState {
    orphaned: IndexMap<String, bool>,
    lost: IndexMap<String, bool>,
    unreadable: IndexMap<String, bool>,
    history_compacted: bool,
    thread_events_compacted: bool,
    message_search_backfilling: bool,
}

impl RecoveryState {
    fn new() -> Self {
        Self {
            orphaned: IndexMap::new(),
            lost: IndexMap::new(),
            unreadable: IndexMap::new(),
            history_compacted: false,
            thread_events_compacted: false,
            message_search_backfilling: false,
        }
    }
}

impl RecoveryState {
    fn prepare(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let entries = input
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        let mut keep = HashSet::with_capacity(entries.len());
        let mut lanes: IndexMap<&str, Vec<&str>> = IndexMap::new();
        for value in entries {
            let entry = object(value)?;
            let id = text_field(entry, "id")?;
            let first = keep.insert(id);
            if first
                && text_field(entry, "status")? == "starting"
                && entry
                    .get("turnId")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
            {
                lanes
                    .entry(text_field(entry, "lane")?)
                    .or_default()
                    .push(id);
            }
        }
        self.orphaned.retain(|id, _| keep.contains(id.as_str()));
        self.lost.retain(|id, _| keep.contains(id.as_str()));
        Ok(json!(lanes.into_iter().collect::<Vec<_>>()))
    }

    fn orphan_deliveries(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let ids = input
            .get("ids")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?
            .iter()
            .map(|value| value.as_str().ok_or_else(invalid))
            .collect::<Result<Vec<_>, _>>()?;
        let exited = bool_field(input, "exited")?;
        for id in ids {
            if self.orphaned.insert(id.to_owned(), true).is_none() && exited {
                self.lost.insert(id.to_owned(), true);
            }
        }
        Ok(Value::Null)
    }

    fn maintenance(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let flag = match text_field(input, "job")? {
            "history" => &mut self.history_compacted,
            "events" => &mut self.thread_events_compacted,
            "search" => &mut self.message_search_backfilling,
            _ => return Err(invalid()),
        };
        let active = bool_field(input, "active")?;
        Ok(Value::Bool(std::mem::replace(flag, active) != active))
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "bootRecovery.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, RecoveryState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "bootRecovery.drop" {
        let instance = input
            .get("instance")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "bootRecovery.prepare" => state.prepare(input)?,
        "bootRecovery.maintenance" => state.maintenance(input)?,
        "bootRecovery.orphanDeliveries" => state.orphan_deliveries(input)?,
        "bootRecovery.settled" => {
            let id = text_field(input, "deliveryId")?;
            if id != text_field(input, "current")? {
                state.orphaned.shift_remove(id);
            }
            state.lost.shift_remove(id);
            Value::Null
        }
        "bootRecovery.orphanForProviderExit" => {
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            if state.orphaned.contains_key(&delivery_id) {
                Value::Bool(false)
            } else {
                state.orphaned.insert(delivery_id.clone(), true);
                state.lost.insert(delivery_id, true);
                Value::Bool(true)
            }
        }
        "bootRecovery.orphanAdd" => {
            state
                .orphaned
                .insert(text_field(input, "deliveryId")?.to_string(), true);
            Value::Null
        }
        "bootRecovery.orphanHas" => Value::Bool(
            state
                .orphaned
                .contains_key(text_field(input, "deliveryId")?),
        ),
        "bootRecovery.orphanDelete" => Value::Bool(
            state
                .orphaned
                .shift_remove(text_field(input, "deliveryId")?)
                .is_some(),
        ),
        "bootRecovery.orphanKeys" => {
            Value::Array(state.orphaned.keys().cloned().map(Value::String).collect())
        }
        "bootRecovery.orphanRetain" => {
            let keep = text_list(input, "ids")?;
            state.orphaned.retain(|id, _| keep.contains(id));
            Value::Null
        }
        "bootRecovery.lostHas" => {
            Value::Bool(state.lost.contains_key(text_field(input, "deliveryId")?))
        }
        "bootRecovery.lostDelete" => {
            state.lost.shift_remove(text_field(input, "deliveryId")?);
            Value::Null
        }
        "bootRecovery.lostRetain" => {
            let keep = text_list(input, "ids")?;
            state.lost.retain(|id, _| keep.contains(id));
            Value::Null
        }
        "bootRecovery.unreadableHas" => {
            Value::Bool(state.unreadable.contains_key(text_field(input, "key")?))
        }
        "bootRecovery.unreadableAdd" => {
            state
                .unreadable
                .insert(text_field(input, "key")?.to_string(), true);
            Value::Null
        }
        "bootRecovery.historyCompactedGet" => Value::Bool(state.history_compacted),
        "bootRecovery.historyCompactedSet" => {
            state.history_compacted = bool_field(input, "value")?;
            Value::Null
        }
        "bootRecovery.threadEventsCompactedGet" => Value::Bool(state.thread_events_compacted),
        "bootRecovery.threadEventsCompactedSet" => {
            state.thread_events_compacted = bool_field(input, "value")?;
            Value::Null
        }
        "bootRecovery.messageSearchBackfillingGet" => Value::Bool(state.message_search_backfilling),
        "bootRecovery.messageSearchBackfillingSet" => {
            state.message_search_backfilling = bool_field(input, "value")?;
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
