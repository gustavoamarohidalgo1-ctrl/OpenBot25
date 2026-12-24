use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct RecordedError {
    name: String,
    message: String,
}

struct BrowserRecorderState {
    completed: HashMap<String, Value>,
    errors: HashMap<String, RecordedError>,
    starting: HashSet<String>,
    allowed_captures: HashSet<i64>,
}

impl BrowserRecorderState {
    fn new() -> Self {
        Self {
            completed: HashMap::new(),
            errors: HashMap::new(),
            starting: HashSet::new(),
            allowed_captures: HashSet::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, BrowserRecorderState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, BrowserRecorderState>>, String> {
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

fn i64_field(input: &Map<String, Value>, key: &str) -> Result<i64, String> {
    input.get(key).and_then(Value::as_i64).ok_or_else(invalid)
}

fn f64_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn string_array(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    Ok(items
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect())
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "browserRecorderState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, BrowserRecorderState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "browserRecorderState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "browserRecorderState.captureAllow" => {
            state.allowed_captures.insert(i64_field(input, "id")?);
            Value::Null
        }
        "browserRecorderState.captureHas" => {
            Value::Bool(state.allowed_captures.contains(&i64_field(input, "id")?))
        }
        "browserRecorderState.captureRevoke" => {
            Value::Bool(state.allowed_captures.remove(&i64_field(input, "id")?))
        }
        "browserRecorderState.completedHas" => {
            Value::Bool(state.completed.contains_key(text_field(input, "tabId")?))
        }
        "browserRecorderState.completedSet" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            let artifact = input.get("artifact").cloned().ok_or_else(invalid)?;
            state.completed.insert(tab_id, artifact);
            Value::Null
        }
        "browserRecorderState.completedTake" => state
            .completed
            .remove(text_field(input, "tabId")?)
            .unwrap_or(Value::Null),
        "browserRecorderState.completedDelete" => {
            Value::Bool(state.completed.remove(text_field(input, "tabId")?).is_some())
        }
        "browserRecorderState.errorSet" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            let name = text_field(input, "name")?.to_string();
            let message = text_field(input, "message")?.to_string();
            state.errors.insert(tab_id, RecordedError { name, message });
            Value::Null
        }
        "browserRecorderState.errorTake" => match state.errors.remove(text_field(input, "tabId")?) {
            Some(err) => json!({ "name": err.name, "message": err.message }),
            None => Value::Null,
        },
        "browserRecorderState.errorDelete" => {
            Value::Bool(state.errors.remove(text_field(input, "tabId")?).is_some())
        }
        "browserRecorderState.clearDone" => {
            state.completed.clear();
            state.errors.clear();
            Value::Null
        }
        "browserRecorderState.allTabIds" => {
            let mut ids = IndexSet::new();
            for active_id in string_array(input, "activeIds")? {
                ids.insert(active_id);
            }
            for id in state.completed.keys() {
                ids.insert(id.clone());
            }
            for id in state.errors.keys() {
                ids.insert(id.clone());
            }
            Value::Array(ids.into_iter().map(Value::String).collect())
        }
        "browserRecorderState.reserve" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            let active_ids = string_array(input, "activeIds")?;
            let max_concurrent = u64_field(input, "maxConcurrent")? as usize;
            let max_recording_bytes = f64_field(input, "maxRecordingBytes")?;
            let max_aggregate_bytes = f64_field(input, "maxAggregateBytes")?;
            if state.starting.contains(&tab_id) || active_ids.iter().any(|id| id == &tab_id) {
                json!({ "ok": false, "code": "duplicate" })
            } else {
                let mut combined = HashSet::new();
                for id in active_ids {
                    combined.insert(id);
                }
                for id in &state.starting {
                    combined.insert(id.clone());
                }
                let active_count = combined.len();
                if active_count >= max_concurrent {
                    json!({ "ok": false, "code": "concurrent" })
                } else {
                    let stored_bytes: f64 = state
                        .completed
                        .values()
                        .filter_map(|item| item.get("bytes").and_then(Value::as_f64))
                        .sum();
                    let reserved_bytes = (active_count as f64) * max_recording_bytes;
                    if stored_bytes + reserved_bytes + max_recording_bytes > max_aggregate_bytes {
                        json!({ "ok": false, "code": "aggregate" })
                    } else {
                        state.starting.insert(tab_id);
                        json!({ "ok": true })
                    }
                }
            }
        }
        "browserRecorderState.releaseStarting" => {
            state.starting.remove(text_field(input, "tabId")?);
            Value::Null
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
