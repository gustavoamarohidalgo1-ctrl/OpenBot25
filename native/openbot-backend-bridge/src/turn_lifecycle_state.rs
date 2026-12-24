use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const CLEAR_MAPS: &[&str] = &[
    "failedTurns",
    "observedCompactions",
    "itemTurns",
    "turnErrors",
    "turnCauses",
    "lastResults",
    "limitedTurns",
    "failoverTurns",
    "compactionFailures",
    "safetyBlockedTurns",
    "turnPlanMarks",
    "heldNoAnswerNotices",
    "openBotStops",
    "stopNotes",
    "reportedFailures",
];

const CLEAR_SETS: &[&str] = &[
    "freshSessionTurns",
    "contextFullTurns",
    "noUpdateTurns",
    "taskStartTurns",
    "quietChannelTurns",
    "quietEmptyAnswers",
    "quietStops",
    "skippedWelcomes",
    "quietRepeats",
];

const CLEAR_NESTED_MAPS: &[&str] = &["unreadReports", "heldQuietAnswers"];
const CLEAR_NESTED_SETS: &[&str] = &["noUpdateSteps"];

struct TurnLifecycleState {
    maps: HashMap<String, IndexMap<String, Value>>,
    sets: HashMap<String, HashSet<String>>,
    nested_maps: HashMap<String, HashMap<String, IndexMap<String, Value>>>,
    nested_sets: HashMap<String, HashMap<String, HashSet<String>>>,
    stop_note_ids: HashMap<String, u64>,
    next_stop_note_id: u64,
}

impl TurnLifecycleState {
    fn new() -> Self {
        Self {
            maps: HashMap::new(),
            sets: HashMap::new(),
            nested_maps: HashMap::new(),
            nested_sets: HashMap::new(),
            stop_note_ids: HashMap::new(),
            next_stop_note_id: 1,
        }
    }

    fn clear_disposable(&mut self) {
        for bucket in CLEAR_MAPS {
            self.maps.remove(*bucket);
        }
        for bucket in CLEAR_SETS {
            self.sets.remove(*bucket);
        }
        for bucket in CLEAR_NESTED_MAPS {
            self.nested_maps.remove(*bucket);
        }
        for bucket in CLEAR_NESTED_SETS {
            self.nested_sets.remove(*bucket);
        }
        self.stop_note_ids.clear();
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, TurnLifecycleState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, TurnLifecycleState>>, String> {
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

fn usize_field(input: &Map<String, Value>, key: &str) -> Result<usize, String> {
    Ok(u64_field(input, key)? as usize)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "turnLifecycleState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, TurnLifecycleState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "turnLifecycleState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "turnLifecycleState.clearAll" => {
            state.clear_disposable();
            Value::Null
        }
        "turnLifecycleState.mapGet" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            state
                .maps
                .get(bucket)
                .and_then(|map| map.get(key))
                .cloned()
                .unwrap_or(Value::Null)
        }
        "turnLifecycleState.mapHas" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            Value::Bool(
                state
                    .maps
                    .get(bucket)
                    .is_some_and(|map| map.contains_key(key)),
            )
        }
        "turnLifecycleState.mapSet" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let key = text_field(input, "key")?.to_string();
            let val = input.get("value").cloned().unwrap_or(Value::Null);
            state.maps.entry(bucket).or_default().insert(key, val);
            Value::Null
        }
        "turnLifecycleState.mapSetBounded" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let key = text_field(input, "key")?.to_string();
            let val = input.get("value").cloned().unwrap_or(Value::Null);
            let limit = usize_field(input, "limit")?;
            let map = state.maps.entry(bucket).or_default();
            map.shift_remove(&key);
            map.insert(key, val);
            while map.len() > limit {
                map.shift_remove_index(0);
            }
            Value::Null
        }
        "turnLifecycleState.mapDelete" => {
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
        "turnLifecycleState.mapTake" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            match state.maps.get_mut(bucket).and_then(|map| map.shift_remove(key)) {
                Some(val) => json!({ "found": true, "value": val }),
                None => json!({ "found": false, "value": Value::Null }),
            }
        }
        "turnLifecycleState.mapEntries" => {
            let bucket = text_field(input, "bucket")?;
            let entries: Vec<Value> = state
                .maps
                .get(bucket)
                .map(|map| map.iter().map(|(k, v)| json!([k, v])).collect())
                .unwrap_or_default();
            Value::Array(entries)
        }
        "turnLifecycleState.mapKeys" => {
            let bucket = text_field(input, "bucket")?;
            let keys: Vec<Value> = state
                .maps
                .get(bucket)
                .map(|map| map.keys().cloned().map(Value::String).collect())
                .unwrap_or_default();
            Value::Array(keys)
        }
        "turnLifecycleState.mapDeleteByValue" => {
            let bucket = text_field(input, "bucket")?;
            let target = input.get("value").ok_or_else(invalid)?;
            let mut removed = 0u64;
            if let Some(map) = state.maps.get_mut(bucket) {
                let before = map.len();
                map.retain(|_, val| val != target);
                removed = (before - map.len()) as u64;
            }
            Value::Number(removed.into())
        }
        "turnLifecycleState.mapDeleteKeys" => {
            let bucket = text_field(input, "bucket")?;
            let keys = input
                .get("keys")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            if let Some(map) = state.maps.get_mut(bucket) {
                for item in keys {
                    if let Some(key) = item.as_str() {
                        map.shift_remove(key);
                    }
                }
            }
            Value::Null
        }
        "turnLifecycleState.setHas" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            Value::Bool(state.sets.get(bucket).is_some_and(|set| set.contains(key)))
        }
        "turnLifecycleState.setAdd" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let key = text_field(input, "key")?.to_string();
            Value::Bool(state.sets.entry(bucket).or_default().insert(key))
        }
        "turnLifecycleState.setDelete" => {
            let bucket = text_field(input, "bucket")?;
            let key = text_field(input, "key")?;
            Value::Bool(state.sets.get_mut(bucket).is_some_and(|set| set.remove(key)))
        }
        "turnLifecycleState.nestedMapGet" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            let inner = text_field(input, "inner")?;
            state
                .nested_maps
                .get(bucket)
                .and_then(|outer_map| outer_map.get(outer))
                .and_then(|inner_map| inner_map.get(inner))
                .cloned()
                .unwrap_or(Value::Null)
        }
        "turnLifecycleState.nestedMapHas" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            let inner = text_field(input, "inner")?;
            Value::Bool(
                state
                    .nested_maps
                    .get(bucket)
                    .and_then(|outer_map| outer_map.get(outer))
                    .is_some_and(|inner_map| inner_map.contains_key(inner)),
            )
        }
        "turnLifecycleState.nestedMapSet" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let outer = text_field(input, "outer")?.to_string();
            let inner = text_field(input, "inner")?.to_string();
            let val = input.get("value").cloned().unwrap_or(Value::Null);
            state
                .nested_maps
                .entry(bucket)
                .or_default()
                .entry(outer)
                .or_default()
                .insert(inner, val);
            Value::Null
        }
        "turnLifecycleState.nestedMapDelete" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            let inner = text_field(input, "inner")?;
            let mut removed = false;
            if let Some(outer_map) = state.nested_maps.get_mut(bucket) {
                let mut remove_outer = false;
                if let Some(inner_map) = outer_map.get_mut(outer) {
                    removed = inner_map.shift_remove(inner).is_some();
                    remove_outer = inner_map.is_empty();
                }
                if remove_outer {
                    outer_map.remove(outer);
                }
            }
            Value::Bool(removed)
        }
        "turnLifecycleState.nestedMapDeleteOuter" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            Value::Bool(
                state
                    .nested_maps
                    .get_mut(bucket)
                    .and_then(|outer_map| outer_map.remove(outer))
                    .is_some(),
            )
        }
        "turnLifecycleState.nestedMapTakeOuter" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            match state
                .nested_maps
                .get_mut(bucket)
                .and_then(|outer_map| outer_map.remove(outer))
            {
                Some(inner_map) => {
                    let entries: Vec<Value> = inner_map.iter().map(|(k, v)| json!([k, v])).collect();
                    Value::Array(entries)
                }
                None => Value::Null,
            }
        }
        "turnLifecycleState.nestedMapValues" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            let values: Vec<Value> = state
                .nested_maps
                .get(bucket)
                .and_then(|outer_map| outer_map.get(outer))
                .map(|inner_map| inner_map.values().cloned().collect())
                .unwrap_or_default();
            Value::Array(values)
        }
        "turnLifecycleState.nestedMapDeleteKeys" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            let keys = input
                .get("keys")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            if let Some(outer_map) = state.nested_maps.get_mut(bucket) {
                let mut remove_outer = false;
                if let Some(inner_map) = outer_map.get_mut(outer) {
                    for item in keys {
                        if let Some(key) = item.as_str() {
                            inner_map.shift_remove(key);
                        }
                    }
                    remove_outer = inner_map.is_empty();
                }
                if remove_outer {
                    outer_map.remove(outer);
                }
            }
            Value::Null
        }
        "turnLifecycleState.nestedSetAdd" => {
            let bucket = text_field(input, "bucket")?.to_string();
            let outer = text_field(input, "outer")?.to_string();
            let inner = text_field(input, "inner")?.to_string();
            state
                .nested_sets
                .entry(bucket)
                .or_default()
                .entry(outer)
                .or_default()
                .insert(inner);
            Value::Null
        }
        "turnLifecycleState.nestedSetTakeOuter" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            match state
                .nested_sets
                .get_mut(bucket)
                .and_then(|outer_map| outer_map.remove(outer))
            {
                Some(set) => Value::Array(set.into_iter().map(Value::String).collect()),
                None => Value::Null,
            }
        }
        "turnLifecycleState.nestedSetDeleteOuter" => {
            let bucket = text_field(input, "bucket")?;
            let outer = text_field(input, "outer")?;
            Value::Bool(
                state
                    .nested_sets
                    .get_mut(bucket)
                    .and_then(|outer_map| outer_map.remove(outer))
                    .is_some(),
            )
        }
        "turnLifecycleState.stopNoteSet" => {
            let thread_id = text_field(input, "threadId")?.to_string();
            let note = input.get("note").cloned().ok_or_else(invalid)?;
            let id = state.next_stop_note_id;
            state.next_stop_note_id += 1;
            state
                .maps
                .entry("stopNotes".to_string())
                .or_default()
                .insert(thread_id.clone(), note);
            state.stop_note_ids.insert(thread_id, id);
            Value::Number(id.into())
        }
        "turnLifecycleState.stopNoteGet" => {
            let thread_id = text_field(input, "threadId")?;
            let note = state
                .maps
                .get("stopNotes")
                .and_then(|map| map.get(thread_id));
            match (note, state.stop_note_ids.get(thread_id)) {
                (Some(val), Some(id)) => json!({ "id": id, "note": val }),
                _ => Value::Null,
            }
        }
        "turnLifecycleState.stopNoteClearIfId" => {
            let thread_id = text_field(input, "threadId")?;
            let expected_id = u64_field(input, "expectedId")?;
            if state.stop_note_ids.get(thread_id).copied() == Some(expected_id) {
                state.stop_note_ids.remove(thread_id);
                if let Some(map) = state.maps.get_mut("stopNotes") {
                    map.shift_remove(thread_id);
                }
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "turnLifecycleState.stopNoteDelete" => {
            let thread_id = text_field(input, "threadId")?;
            state.stop_note_ids.remove(thread_id);
            Value::Bool(
                state
                    .maps
                    .get_mut("stopNotes")
                    .and_then(|map| map.shift_remove(thread_id))
                    .is_some(),
            )
        }
        "turnLifecycleState.stopNoteEntries" => {
            let entries: Vec<Value> = state
                .maps
                .get("stopNotes")
                .map(|map| map.iter().map(|(k, v)| json!([k, v])).collect())
                .unwrap_or_default();
            Value::Array(entries)
        }
        "turnLifecycleState.takeStoppedTaskDeliveriesForAgent" => {
            let agent_id = text_field(input, "agentId")?;
            let mut taken: Vec<Value> = Vec::new();
            if let Some(map) = state.maps.get_mut("stoppedTaskDeliveries") {
                let mut remove_keys: Vec<String> = Vec::new();
                for (delivery_id, stop) in map.iter() {
                    if stop.get("agentId").and_then(Value::as_str) == Some(agent_id) {
                        let thread_id = stop
                            .get("threadId")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        taken.push(json!([delivery_id, thread_id]));
                        remove_keys.push(delivery_id.clone());
                    }
                }
                for key in remove_keys {
                    map.shift_remove(&key);
                }
            }
            Value::Array(taken)
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
