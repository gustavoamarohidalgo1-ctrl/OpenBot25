use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, SessionsState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, SessionsState>>, String> {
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

struct SessionsState {
    sessions: IndexMap<String, Value>,
}

impl SessionsState {
    fn new() -> Self {
        Self {
            sessions: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "browserControlSessions.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, SessionsState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "browserControlSessions.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "browserControlSessions.get" => state
            .sessions
            .get(text_field(input, "id")?)
            .cloned()
            .unwrap_or(Value::Null),
        "browserControlSessions.set" => {
            let id = text_field(input, "id")?.to_string();
            let session = input.get("session").cloned().ok_or_else(invalid)?;
            if !session.is_object() {
                return Err(invalid());
            }
            state.sessions.insert(id, session);
            Value::Null
        }
        "browserControlSessions.delete" => Value::Bool(
            state
                .sessions
                .shift_remove(text_field(input, "id")?)
                .is_some(),
        ),
        "browserControlSessions.values" => Value::Array(state.sessions.values().cloned().collect()),
        "browserControlSessions.size" => Value::from(state.sessions.len()),
        "browserControlSessions.clear" => {
            state.sessions.clear();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
