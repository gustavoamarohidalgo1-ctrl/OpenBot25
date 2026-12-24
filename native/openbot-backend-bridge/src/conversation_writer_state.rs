use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const REMEMBERED_STREAMED_EVENTS: usize = 1024;

struct StreamedEventState {
    sequences: IndexMap<String, i64>,
}

impl StreamedEventState {
    fn new() -> Self {
        Self {
            sequences: IndexMap::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, StreamedEventState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, StreamedEventState>>, String> {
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

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn i64_field(input: &Map<String, Value>, key: &str) -> Result<i64, String> {
    input.get(key).and_then(Value::as_i64).ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "conversationWriterState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, StreamedEventState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "conversationWriterState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "conversationWriterState.get" => {
            let key = text_field(input, "key")?;
            state
                .sequences
                .get(key)
                .copied()
                .map(|seq| Value::Number(seq.into()))
                .unwrap_or(Value::Null)
        }
        "conversationWriterState.set" => {
            let key = text_field(input, "key")?.to_string();
            let sequence = i64_field(input, "sequence")?;
            state.sequences.shift_remove(&key);
            state.sequences.insert(key, sequence);
            while state.sequences.len() > REMEMBERED_STREAMED_EVENTS {
                state.sequences.shift_remove_index(0);
            }
            Value::Null
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
