use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct ChannelServiceState {
    maps: HashMap<String, IndexMap<String, Value>>,
    sets: HashMap<String, IndexSet<String>>,
    held_behind: IndexMap<String, HashSet<String>>,
}

impl ChannelServiceState {
    fn new() -> Self {
        Self {
            maps: HashMap::new(),
            sets: HashMap::new(),
            held_behind: IndexMap::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, ChannelServiceState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ChannelServiceState>>, String> {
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

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "channelServiceState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, ChannelServiceState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "channelServiceState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "channelServiceState.mapGet" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            state
                .maps
                .get(bucket)
                .and_then(|map| map.get(key))
                .cloned()
                .unwrap_or(Value::Null)
        }
        "channelServiceState.mapHas" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            Value::Bool(
                state
                    .maps
                    .get(bucket)
                    .is_some_and(|map| map.contains_key(key)),
            )
        }
        "channelServiceState.mapSet" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let key = text_field(input, "key")?.to_string();
            let val = input.get("value").cloned().unwrap_or(Value::Null);
            state.maps.entry(bucket).or_default().insert(key, val);
            Value::Null
        }
        "channelServiceState.mapDelete" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            Value::Bool(
                state
                    .maps
                    .get_mut(bucket)
                    .and_then(|map| map.shift_remove(key))
                    .is_some(),
            )
        }
        "channelServiceState.mapTake" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            match state.maps.get_mut(bucket).and_then(|map| map.shift_remove(key)) {
                Some(val) => json!({ "found": true, "value": val }),
                None => json!({ "found": false, "value": Value::Null }),
            }
        }
        "channelServiceState.setHas" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            Value::Bool(state.sets.get(bucket).is_some_and(|set| set.contains(key)))
        }
        "channelServiceState.setAdd" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let key = text_field(input, "key")?.to_string();
            Value::Bool(state.sets.entry(bucket).or_default().insert(key))
        }
        "channelServiceState.setAddMany" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let keys = input
                .get("keys")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let set = state.sets.entry(bucket).or_default();
            for item in keys {
                if let Some(key) = item.as_str() {
                    set.insert(key.to_string());
                }
            }
            Value::Null
        }
        "channelServiceState.setDelete" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            Value::Bool(
                state
                    .sets
                    .get_mut(bucket)
                    .is_some_and(|set| set.shift_remove(key)),
            )
        }
        "channelServiceState.setDeleteMany" => {
            let bucket = text_field(input, "bucket")?;
            let keys = input
                .get("keys")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            if let Some(set) = state.sets.get_mut(bucket) {
                for item in keys {
                    if let Some(key) = item.as_str() {
                        set.shift_remove(key);
                    }
                }
            }
            Value::Null
        }
        "channelServiceState.setValues" => {
            let bucket = text_field(input, "bucket")?;
            let values: Vec<Value> = state
                .sets
                .get(bucket)
                .map(|set| set.iter().cloned().map(Value::String).collect())
                .unwrap_or_default();
            Value::Array(values)
        }
        "channelServiceState.setTakeAll" => {
            let bucket = text_field(input, "bucket")?;
            let values: Vec<Value> = state
                .sets
                .remove(bucket)
                .map(|set| set.into_iter().map(Value::String).collect())
                .unwrap_or_default();
            Value::Array(values)
        }
        "channelServiceState.heldBehindAdd" => {
            let waiter_id = text_field(input, "waiterId")?.to_string();
            let channel_id = text_field(input, "channelId")?.to_string();
            state
                .held_behind
                .entry(waiter_id)
                .or_default()
                .insert(channel_id);
            Value::Null
        }
        "channelServiceState.heldBehindEntries" => {
            let entries: Vec<Value> = state
                .held_behind
                .iter()
                .map(|(waiter_id, channels)| {
                    let list: Vec<Value> = channels.iter().cloned().map(Value::String).collect();
                    json!([waiter_id, list])
                })
                .collect();
            Value::Array(entries)
        }
        "channelServiceState.heldBehindDelete" => {
            let waiter_id = text_field(input, "waiterId")?;
            Value::Bool(state.held_behind.shift_remove(waiter_id).is_some())
        }
        "channelServiceState.clearDelivery" => {
            let delivery_id = text_field(input, "deliveryId")?;
            for bucket in ["deltas", "preparedChanges", "preparedFacts"] {
                if let Some(map) = state.maps.get_mut(bucket) {
                    map.shift_remove(delivery_id);
                }
            }
            if let Some(set) = state.sets.get_mut("resumedDeliveries") {
                set.shift_remove(delivery_id);
            }
            Value::Null
        }
        "channelServiceState.sendsDelta" => {
            let delivery_id = text_field(input, "deliveryId")?;
            let session_id = text_field(input, "sessionId")?;
            let matches = state
                .maps
                .get("deltas")
                .and_then(|map| map.get(delivery_id))
                .and_then(|entry| entry.get("sessionId"))
                .and_then(Value::as_str)
                == Some(session_id);
            if !matches
                && let Some(map) = state.maps.get_mut("deltas")
            {
                map.shift_remove(delivery_id);
            }
            Value::Bool(matches)
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
