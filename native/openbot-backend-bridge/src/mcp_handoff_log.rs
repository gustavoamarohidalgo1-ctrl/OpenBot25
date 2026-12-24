use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, HandoffState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, HandoffState>>, String> {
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

fn values_of(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = input.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    items
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

struct HandoffState {
    names: IndexMap<String, bool>,
    values: IndexMap<String, bool>,
}

impl HandoffState {
    fn new() -> Self {
        Self {
            names: IndexMap::new(),
            values: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "mcpHandoffLog.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, HandoffState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "mcpHandoffLog.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "mcpHandoffLog.namesAdd" => {
            state.names.insert(text_field(input, "name")?.to_string(), true);
            Value::Null
        }
        "mcpHandoffLog.namesAddMany" => {
            for name in values_of(input, "names")? {
                state.names.insert(name, true);
            }
            Value::Null
        }
        "mcpHandoffLog.namesList" => Value::Array(
            state.names.keys().cloned().map(Value::String).collect(),
        ),
        "mcpHandoffLog.valuesAdd" => {
            state.values.insert(text_field(input, "value")?.to_string(), true);
            Value::Null
        }
        "mcpHandoffLog.valuesAddMany" => {
            for value in values_of(input, "values")? {
                state.values.insert(value, true);
            }
            Value::Null
        }
        "mcpHandoffLog.recordSecret" => {
            let secret = text_field(input, "value")?;
            if secret.chars().count() >= 4 {
                state.values.insert(secret.to_string(), true);
            }
            Value::Null
        }
        "mcpHandoffLog.valuesList" => Value::Array(
            state.values.keys().cloned().map(Value::String).collect(),
        ),
        "mcpHandoffLog.valueHas" => Value::Bool(
            state.values.contains_key(text_field(input, "value")?),
        ),
        _ => return Err(invalid()),
    };
    value_result(value)
}
