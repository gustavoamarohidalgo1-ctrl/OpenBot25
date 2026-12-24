use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct LatestReply {
    agent_id: String,
    revision: f64,
    message: Value,
}

struct ConversationQueriesState {
    search_state_loaded: bool,
    message_search_backfilled: bool,
    backfill_after_rowid: i64,
    latest_replies: HashMap<String, LatestReply>,
}

impl ConversationQueriesState {
    fn new() -> Self {
        Self {
            search_state_loaded: false,
            message_search_backfilled: false,
            backfill_after_rowid: 0,
            latest_replies: HashMap::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, ConversationQueriesState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ConversationQueriesState>>, String> {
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

fn f64_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn i64_field(input: &Map<String, Value>, key: &str) -> Result<i64, String> {
    input.get(key).and_then(Value::as_i64).ok_or_else(invalid)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "conversationQueriesState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, ConversationQueriesState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "conversationQueriesState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "conversationQueriesState.invalidateSearchState" => {
            state.search_state_loaded = false;
            state.message_search_backfilled = false;
            state.backfill_after_rowid = 0;
            Value::Null
        }
        "conversationQueriesState.searchState" => json!({
            "loaded": state.search_state_loaded,
            "backfilled": state.message_search_backfilled,
            "afterRowid": state.backfill_after_rowid,
        }),
        "conversationQueriesState.saveSearchState" => {
            state.message_search_backfilled = bool_field(input, "backfilled")?;
            state.backfill_after_rowid = i64_field(input, "afterRowid")?;
            state.search_state_loaded = true;
            Value::Null
        }
        "conversationQueriesState.latestReplyGet" => {
            let thread_id = text_field(input, "threadId")?;
            let agent_id = text_field(input, "agentId")?;
            let revision = f64_field(input, "revision")?;
            match state.latest_replies.get(thread_id) {
                Some(entry) if entry.agent_id == agent_id && entry.revision == revision => {
                    json!({ "hit": true, "message": entry.message })
                }
                _ => json!({ "hit": false }),
            }
        }
        "conversationQueriesState.latestReplySet" => {
            let thread_id = text_field(input, "threadId")?.to_string();
            let agent_id = text_field(input, "agentId")?.to_string();
            let revision = f64_field(input, "revision")?;
            let message = input.get("message").cloned().unwrap_or(Value::Null);
            state.latest_replies.insert(
                thread_id,
                LatestReply {
                    agent_id,
                    revision,
                    message,
                },
            );
            Value::Null
        }
        "conversationQueriesState.latestReplyDelete" => {
            state.latest_replies.remove(text_field(input, "threadId")?);
            Value::Null
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
