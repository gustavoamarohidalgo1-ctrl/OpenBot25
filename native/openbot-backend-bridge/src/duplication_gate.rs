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

struct GateState {
    duplicating_agents: IndexMap<String, bool>,
    pending_agents: IndexMap<String, bool>,
    pending_operations: IndexMap<String, (String, String)>,
}

impl GateState {
    fn new() -> Self {
        Self {
            duplicating_agents: IndexMap::new(),
            pending_agents: IndexMap::new(),
            pending_operations: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "duplicationGate.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, GateState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "duplicationGate.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "duplicationGate.mayDrain" => {
            let agent_id = text_field(input, "agentId")?;
            Value::Bool(
                !state.pending_agents.contains_key(agent_id)
                    && !state.duplicating_agents.contains_key(agent_id),
            )
        }
        "duplicationGate.duplicatingHas" => Value::Bool(
            state.duplicating_agents.contains_key(text_field(input, "agentId")?),
        ),
        "duplicationGate.duplicatingAdd" => {
            state
                .duplicating_agents
                .insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "duplicationGate.duplicatingDelete" => {
            state
                .duplicating_agents
                .shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "duplicationGate.pendingHas" => Value::Bool(
            state.pending_agents.contains_key(text_field(input, "agentId")?),
        ),
        "duplicationGate.pendingAdd" => {
            state
                .pending_agents
                .insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "duplicationGate.pendingDelete" => {
            state.pending_agents.shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "duplicationGate.pendingKeys" => Value::Array(
            state
                .pending_agents
                .keys()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
        "duplicationGate.operationSet" => {
            state.pending_operations.insert(
                text_field(input, "agentId")?.to_string(),
                (
                    text_field(input, "operationId")?.to_string(),
                    text_field(input, "sourceAgentId")?.to_string(),
                ),
            );
            Value::Null
        }
        "duplicationGate.operationGet" => match state
            .pending_operations
            .get(text_field(input, "agentId")?)
        {
            Some((operation_id, source_agent_id)) => {
                json!({ "operationId": operation_id, "sourceAgentId": source_agent_id })
            }
            None => Value::Null,
        },
        "duplicationGate.operationDelete" => {
            state
                .pending_operations
                .shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
