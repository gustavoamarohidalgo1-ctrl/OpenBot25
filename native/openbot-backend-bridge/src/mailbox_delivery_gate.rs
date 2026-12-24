use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, GateState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, GateState>>, String> {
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

fn text_list(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = input.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    items
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

struct GateState {
    blocked_agents: IndexMap<String, bool>,
    versions: IndexMap<String, i64>,
}

impl GateState {
    fn new() -> Self {
        Self {
            blocked_agents: IndexMap::new(),
            versions: IndexMap::new(),
        }
    }

    fn version(&self, agent_id: &str) -> i64 {
        self.versions.get(agent_id).copied().unwrap_or(0)
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "mailboxDeliveryGate.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, GateState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "mailboxDeliveryGate.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "mailboxDeliveryGate.block" => {
            let agent_id = text_field(input, "agentId")?.to_string();
            state.blocked_agents.insert(agent_id.clone(), true);
            let next = state.version(&agent_id) + 1;
            state.versions.insert(agent_id, next);
            Value::Null
        }
        "mailboxDeliveryGate.version" => Value::from(state.version(text_field(input, "agentId")?)),
        "mailboxDeliveryGate.unblock" => {
            state.blocked_agents.shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "mailboxDeliveryGate.validate" => {
            let agent_ids = text_list(input, "agentIds")?;
            let versions = input
                .get("versions")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let valid = agent_ids.len() == versions.len()
                && agent_ids.iter().enumerate().all(|(index, agent_id)| {
                    !state.blocked_agents.contains_key(agent_id)
                        && versions[index].as_i64() == Some(state.version(agent_id))
                });
            Value::Bool(valid)
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
