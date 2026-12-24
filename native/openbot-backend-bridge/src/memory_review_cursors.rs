use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, CursorsState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, CursorsState>>, String> {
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

fn optional_text(input: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn conversation_key(agent_id: &str, thread_id: Option<&str>) -> String {
    match thread_id {
        None => agent_id.to_string(),
        Some(thread) => format!("{agent_id}\u{0000}{thread}"),
    }
}

struct CursorEntry {
    agent_id: String,
    thread_id: Option<String>,
    cursor: String,
}

impl CursorEntry {
    fn to_value(&self) -> Value {
        json!({
            "agentId": self.agent_id,
            "threadId": self.thread_id,
            "cursor": self.cursor,
        })
    }
}

fn entries_of(input: &Map<String, Value>, key: &str) -> Result<Vec<CursorEntry>, String> {
    let items = input.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    let mut entries = Vec::with_capacity(items.len());
    for item in items {
        let record = object(item)?;
        entries.push(CursorEntry {
            agent_id: text_field(record, "agentId")?.to_string(),
            thread_id: optional_text(record, "threadId")?,
            cursor: text_field(record, "cursor")?.to_string(),
        });
    }
    Ok(entries)
}

struct CursorsState {
    cursors: IndexMap<String, CursorEntry>,
}

impl CursorsState {
    fn new() -> Self {
        Self {
            cursors: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "memoryReviewCursors.key" {
        let agent_id = text_field(input, "agentId")?;
        let thread_id = optional_text(input, "threadId")?;
        return value_result(Value::String(conversation_key(agent_id, thread_id.as_deref())));
    }
    if op == "memoryReviewCursors.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, CursorsState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "memoryReviewCursors.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "memoryReviewCursors.replaceAll" => {
            let entries = entries_of(input, "cursors")?;
            state.cursors.clear();
            for entry in entries {
                let key = conversation_key(&entry.agent_id, entry.thread_id.as_deref());
                state.cursors.insert(key, entry);
            }
            Value::Null
        }
        "memoryReviewCursors.get" => {
            let agent_id = text_field(input, "agentId")?;
            let thread_id = optional_text(input, "threadId")?;
            let key = conversation_key(agent_id, thread_id.as_deref());
            state
                .cursors
                .get(&key)
                .map_or(Value::Null, |entry| Value::String(entry.cursor.clone()))
        }
        "memoryReviewCursors.set" => {
            let agent_id = text_field(input, "agentId")?.to_string();
            let thread_id = optional_text(input, "threadId")?;
            let cursor = optional_text(input, "cursor")?;
            let key = conversation_key(&agent_id, thread_id.as_deref());
            let current = state.cursors.get(&key).map(|entry| entry.cursor.clone());
            if current == cursor {
                Value::Bool(false)
            } else {
                match cursor {
                    None => {
                        state.cursors.shift_remove(&key);
                    }
                    Some(text) => {
                        state.cursors.insert(
                            key,
                            CursorEntry {
                                agent_id,
                                thread_id,
                                cursor: text,
                            },
                        );
                    }
                }
                Value::Bool(true)
            }
        }
        "memoryReviewCursors.forgetAgent" => {
            let agent_id = text_field(input, "agentId")?;
            let before = state.cursors.len();
            state.cursors.retain(|_, entry| entry.agent_id != agent_id);
            Value::Bool(state.cursors.len() != before)
        }
        "memoryReviewCursors.values" => Value::Array(
            state
                .cursors
                .values()
                .map(CursorEntry::to_value)
                .collect(),
        ),
        _ => return Err(invalid()),
    };
    value_result(value)
}
