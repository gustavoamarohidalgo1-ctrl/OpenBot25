use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, WaitsState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, WaitsState>>, String> {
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

struct WaitsState {
    waits: IndexMap<String, String>,
}

impl WaitsState {
    fn new() -> Self {
        Self {
            waits: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "providerSignInWaits.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, WaitsState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "providerSignInWaits.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "providerSignInWaits.get" => state
            .waits
            .get(text_field(input, "agentId")?)
            .map_or(Value::Null, |provider| Value::String(provider.clone())),
        "providerSignInWaits.note" => {
            let agent_id = text_field(input, "agentId")?.to_string();
            let provider = text_field(input, "provider")?.to_string();
            let changed = state.waits.get(&agent_id) != Some(&provider);
            if changed {
                state.waits.insert(agent_id, provider);
            }
            Value::Bool(changed)
        }
        "providerSignInWaits.delete" => {
            state.waits.shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "providerSignInWaits.entries" => Value::Array(
            state
                .waits
                .iter()
                .map(|(agent_id, provider)| json!([agent_id, provider]))
                .collect(),
        ),
        _ => return Err(invalid()),
    };
    value_result(value)
}
