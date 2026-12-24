use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, BrowsingState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, BrowsingState>>, String> {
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

fn steps_field(input: &Map<String, Value>) -> Result<Value, String> {
    let steps = input.get("steps").cloned().ok_or_else(invalid)?;
    if !steps.is_array() {
        return Err(invalid());
    }
    Ok(steps)
}

struct BrowsingState {
    steps: IndexMap<String, Value>,
}

impl BrowsingState {
    fn new() -> Self {
        Self {
            steps: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "userBrowsingLog.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, BrowsingState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "userBrowsingLog.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "userBrowsingLog.stepsGet" => state
            .steps
            .get(text_field(input, "agentId")?)
            .cloned()
            .unwrap_or(Value::Null),
        "userBrowsingLog.stepsSet" => {
            let agent_id = text_field(input, "agentId")?.to_string();
            let steps = steps_field(input)?;
            state.steps.insert(agent_id, steps);
            Value::Null
        }
        "userBrowsingLog.stepsDelete" => Value::Bool(
            state
                .steps
                .shift_remove(text_field(input, "agentId")?)
                .is_some(),
        ),
        "userBrowsingLog.stepsClear" => {
            state.steps.clear();
            Value::Null
        }
        "userBrowsingLog.entries" => Value::Array(
            state
                .steps
                .iter()
                .map(|(agent_id, steps)| json!([agent_id, steps]))
                .collect(),
        ),
        _ => return Err(invalid()),
    };
    value_result(value)
}
