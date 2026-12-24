use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, RequestsState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, RequestsState>>, String> {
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

fn request_id(input: &Map<String, Value>) -> Result<(String, Value), String> {
    let value = input.get("id").ok_or_else(invalid)?.clone();
    let key = match &value {
        Value::String(text) => format!("s:{text}"),
        Value::Number(number) => format!("n:{number}"),
        _ => return Err(invalid()),
    };
    Ok((key, value))
}

struct RequestsState {
    pending: IndexMap<String, Value>,
}

impl RequestsState {
    fn new() -> Self {
        Self {
            pending: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "pendingServerRequests.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, RequestsState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "pendingServerRequests.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "pendingServerRequests.add" => {
            let (key, id) = request_id(input)?;
            state.pending.insert(key, id);
            Value::Null
        }
        "pendingServerRequests.remove" => {
            let (key, _) = request_id(input)?;
            Value::Bool(state.pending.shift_remove(&key).is_some())
        }
        "pendingServerRequests.has" => {
            let (key, _) = request_id(input)?;
            Value::Bool(state.pending.contains_key(&key))
        }
        "pendingServerRequests.list" => {
            Value::Array(state.pending.values().cloned().collect())
        }
        "pendingServerRequests.count" => Value::from(state.pending.len()),
        "pendingServerRequests.takeAll" => {
            let ids = state.pending.values().cloned().collect();
            state.pending.clear();
            Value::Array(ids)
        }
        "pendingServerRequests.clear" => {
            state.pending.clear();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
