use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, HoldState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, HoldState>>, String> {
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

struct HoldState {
    told: IndexMap<String, bool>,
    release_failed: bool,
    releasing: bool,
    critical_released: bool,
}

impl HoldState {
    fn new() -> Self {
        Self {
            told: IndexMap::new(),
            release_failed: false,
            releasing: false,
            critical_released: false,
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "memoryHold.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, HoldState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "memoryHold.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "memoryHold.toldHas" => {
            Value::Bool(state.told.contains_key(text_field(input, "agentId")?))
        }
        "memoryHold.toldAdd" => {
            state.told.insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "memoryHold.toldClear" => {
            state.told.clear();
            Value::Null
        }
        "memoryHold.state" => json!({
            "criticalReleased": state.critical_released,
            "releasing": state.releasing,
            "releaseFailed": state.release_failed,
            "toldCount": state.told.len(),
        }),
        "memoryHold.setCriticalReleased" => {
            state.critical_released = bool_field(input, "value")?;
            Value::Null
        }
        "memoryHold.setReleasing" => {
            state.releasing = bool_field(input, "value")?;
            Value::Null
        }
        "memoryHold.setReleaseFailed" => {
            state.release_failed = bool_field(input, "value")?;
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
