use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, BridgeState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, BridgeState>>, String> {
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

fn number_field(input: &Map<String, Value>, key: &str) -> Result<i64, String> {
    input.get(key).and_then(Value::as_i64).ok_or_else(invalid)
}

struct TrafficEvent {
    at: i64,
    kind: String,
}

struct BridgeState {
    shared: IndexMap<String, String>,
    traffic_events: Vec<TrafficEvent>,
}

impl BridgeState {
    fn new() -> Self {
        Self {
            shared: IndexMap::new(),
            traffic_events: Vec::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "localMcpBridge.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, BridgeState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "localMcpBridge.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "localMcpBridge.sharedGet" => state
            .shared
            .get(text_field(input, "key")?)
            .map_or(Value::Null, |token| Value::String(token.clone())),
        "localMcpBridge.sharedSet" => {
            state.shared.insert(
                text_field(input, "key")?.to_string(),
                text_field(input, "value")?.to_string(),
            );
            Value::Null
        }
        "localMcpBridge.sharedDelete" => {
            state.shared.shift_remove(text_field(input, "key")?);
            Value::Null
        }
        "localMcpBridge.sharedClear" => {
            state.shared.clear();
            Value::Null
        }
        "localMcpBridge.sharedKeys" => Value::Array(
            state.shared.keys().cloned().map(Value::String).collect(),
        ),
        "localMcpBridge.trafficEventAdd" => {
            let at = number_field(input, "at")?;
            let kind = text_field(input, "kind")?.to_string();
            let limit = number_field(input, "limit")?;
            state.traffic_events.push(TrafficEvent { at, kind });
            if limit > 0 && state.traffic_events.len() as i64 > limit {
                let excess = state.traffic_events.len() - limit as usize;
                state.traffic_events.drain(0..excess);
            }
            Value::Null
        }
        "localMcpBridge.trafficCountSince" => {
            let kind = text_field(input, "kind")?;
            let from = number_field(input, "from")?;
            let count = state
                .traffic_events
                .iter()
                .filter(|event| event.kind == kind && event.at >= from)
                .count();
            Value::from(count)
        }
        "localMcpBridge.trafficClear" => {
            state.traffic_events.clear();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
