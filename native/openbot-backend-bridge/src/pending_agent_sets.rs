use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, AgentSetState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, AgentSetState>>, String> {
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

struct AgentSetState {
    agents: IndexMap<String, bool>,
}

impl AgentSetState {
    fn new() -> Self {
        Self {
            agents: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let (prefix, action) = op.split_once('.').ok_or_else(invalid)?;
    if prefix != "profileSave" && prefix != "sessionSettings" {
        return Err(invalid());
    }
    if action == "create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, AgentSetState::new());
        return value_result(json!({ "instance": instance }));
    }
    if action == "drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match action {
        "has" => Value::Bool(state.agents.contains_key(text_field(input, "agentId")?)),
        "add" => {
            state
                .agents
                .insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "delete" => Value::Bool(
            state
                .agents
                .shift_remove(text_field(input, "agentId")?)
                .is_some(),
        ),
        "clear" => {
            state.agents.clear();
            Value::Null
        }
        "list" => Value::Array(
            state
                .agents
                .keys()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
        _ => return Err(invalid()),
    };
    value_result(value)
}
