use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct TaskCounts {
    running: f64,
    open: f64,
}

struct ChannelStoreState {
    completed_message_changes: HashMap<String, i64>,
    unread_counts: HashMap<String, HashMap<String, f64>>,
    task_counts: HashMap<String, TaskCounts>,
    counts_data_version: Option<Value>,
    member_folders: HashMap<String, Vec<String>>,
}

impl ChannelStoreState {
    fn new() -> Self {
        Self {
            completed_message_changes: HashMap::new(),
            unread_counts: HashMap::new(),
            task_counts: HashMap::new(),
            counts_data_version: None,
            member_folders: HashMap::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, ChannelStoreState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ChannelStoreState>>, String> {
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

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn f64_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn merge_member_folders(sources: &[Value]) -> Result<HashMap<String, Vec<String>>, String> {
    let mut merged: HashMap<String, Vec<String>> = HashMap::new();
    for source in sources {
        let record = object(source)?;
        let agent_ids = array_field(record, "agentIds")?;
        let folders = array_field(record, "folders")?;
        for agent_val in agent_ids {
            let Some(agent_id) = agent_val.as_str() else {
                continue;
            };
            let known = merged.entry(agent_id.to_string()).or_default();
            for folder_val in folders {
                let Some(folder) = folder_val.as_str() else {
                    continue;
                };
                if !known.iter().any(|existing| existing == folder) {
                    known.push(folder.to_string());
                }
            }
        }
    }
    Ok(merged)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "channelStoreState.dedupStrings" => {
            let mut seen = IndexSet::new();
            for group in array_field(input, "groups")? {
                if let Some(items) = group.as_array() {
                    for item in items {
                        if let Some(text) = item.as_str() {
                            seen.insert(text.to_string());
                        }
                    }
                }
            }
            return value_result(Value::Array(seen.into_iter().map(Value::String).collect()));
        }
        "channelStoreState.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, ChannelStoreState::new());
            return value_result(json!({ "instance": instance }));
        }
        "channelStoreState.drop" => {
            let instance = input
                .get("instance")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            instances()?.remove(&instance);
            return value_result(Value::Null);
        }
        _ => {}
    }

    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "channelStoreState.syncCountsVersion" => {
            let connection_changed = bool_field(input, "connectionChanged")?;
            let data_version = input.get("dataVersion").cloned().unwrap_or(Value::Null);
            let version_changed = state.counts_data_version.as_ref() != Some(&data_version);
            if connection_changed || version_changed {
                state.unread_counts.clear();
                state.task_counts.clear();
                state.counts_data_version = Some(data_version);
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "channelStoreState.forgetCounts" => {
            let channel_id = text_field(input, "channelId")?;
            state.unread_counts.remove(channel_id);
            state.task_counts.remove(channel_id);
            Value::Null
        }
        "channelStoreState.unreadClearChannel" => {
            let channel_id = text_field(input, "channelId")?;
            state.unread_counts.remove(channel_id);
            Value::Null
        }
        "channelStoreState.unreadGet" => {
            let channel_id = text_field(input, "channelId")?;
            let key = text_field(input, "key")?;
            state
                .unread_counts
                .get(channel_id)
                .and_then(|map| map.get(key))
                .copied()
                .map(|count| json!(count))
                .unwrap_or(Value::Null)
        }
        "channelStoreState.unreadSet" => {
            let channel_id = text_field(input, "channelId")?.to_string();
            let key = text_field(input, "key")?.to_string();
            let count = f64_field(input, "count")?;
            state
                .unread_counts
                .entry(channel_id)
                .or_default()
                .insert(key, count);
            Value::Null
        }
        "channelStoreState.taskCountsGet" => {
            let channel_id = text_field(input, "channelId")?;
            match state.task_counts.get(channel_id) {
                Some(counts) => json!({ "running": counts.running, "open": counts.open }),
                None => Value::Null,
            }
        }
        "channelStoreState.taskCountsSet" => {
            let channel_id = text_field(input, "channelId")?.to_string();
            let running = f64_field(input, "running")?;
            let open = f64_field(input, "open")?;
            state
                .task_counts
                .insert(channel_id, TaskCounts { running, open });
            Value::Null
        }
        "channelStoreState.completedChangesGet" => {
            let channel_id = text_field(input, "channelId")?;
            json!(
                state
                    .completed_message_changes
                    .get(channel_id)
                    .copied()
                    .unwrap_or(0)
            )
        }
        "channelStoreState.completedChangesIncrement" => {
            let channel_id = text_field(input, "channelId")?.to_string();
            let entry = state.completed_message_changes.entry(channel_id).or_insert(0);
            *entry += 1;
            json!(*entry)
        }
        "channelStoreState.memberFoldersSet" => {
            let sources = array_field(input, "sources")?;
            let agent_id = text_field(input, "agentId")?;
            let merged = merge_member_folders(sources)?;
            let selected = merged.get(agent_id).cloned().unwrap_or_default();
            if input.get("store").and_then(Value::as_bool).unwrap_or(false) {
                state.member_folders = merged;
            }
            Value::Array(selected.into_iter().map(Value::String).collect())
        }
        "channelStoreState.memberFoldersGet" => {
            let agent_id = text_field(input, "agentId")?;
            let selected = state
                .member_folders
                .get(agent_id)
                .cloned()
                .unwrap_or_default();
            Value::Array(selected.into_iter().map(Value::String).collect())
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
