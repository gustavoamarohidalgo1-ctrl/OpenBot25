use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct CachedScan {
    at: f64,
    scan: Value,
}

struct StorageUsageState {
    cache: HashMap<String, CachedScan>,
    running_tokens: HashMap<String, u64>,
    generation: u64,
    next_token: u64,
}

impl StorageUsageState {
    fn new() -> Self {
        Self {
            cache: HashMap::new(),
            running_tokens: HashMap::new(),
            generation: 0,
            next_token: 1,
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, StorageUsageState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, StorageUsageState>>, String> {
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

fn f64_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "storageUsageState.scopeKey" => {
            let scope = input.get("scope").cloned().unwrap_or(Value::Null);
            let agent_id = input.get("agentId").cloned().unwrap_or(Value::Null);
            let conversation_id = input.get("conversationId").cloned().unwrap_or(Value::Null);
            let channel_id = input.get("channelId").cloned().unwrap_or(Value::Null);
            let encoded =
                serde_json::to_string(&[scope, agent_id, conversation_id, channel_id])
                    .unwrap_or_default();
            return value_result(Value::String(encoded));
        }
        "storageUsageState.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, StorageUsageState::new());
            return value_result(json!({ "instance": instance }));
        }
        "storageUsageState.drop" => {
            let instance = u64_field(input, "instance")?;
            instances()?.remove(&instance);
            return value_result(Value::Null);
        }
        _ => {}
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "storageUsageState.cachedGet" => {
            let key = text_field(input, "key")?;
            let now = f64_field(input, "now")?;
            let ttl_ms = f64_field(input, "ttlMs")?;
            match state.cache.get(key) {
                Some(entry) if now - entry.at < ttl_ms => {
                    json!({ "hit": true, "scan": entry.scan })
                }
                _ => json!({ "hit": false }),
            }
        }
        "storageUsageState.beginRun" => {
            let key = text_field(input, "key")?.to_string();
            let token = state.next_token;
            state.next_token += 1;
            state.running_tokens.insert(key, token);
            json!({ "generation": state.generation, "token": token })
        }
        "storageUsageState.storeIfCurrent" => {
            let key = text_field(input, "key")?.to_string();
            let generation = u64_field(input, "generation")?;
            if state.generation == generation {
                let at = f64_field(input, "at")?;
                let scan = input.get("scan").cloned().ok_or_else(invalid)?;
                state.cache.insert(key, CachedScan { at, scan });
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "storageUsageState.endRun" => {
            let key = text_field(input, "key")?;
            let token = u64_field(input, "token")?;
            if state.running_tokens.get(key).copied() == Some(token) {
                state.running_tokens.remove(key);
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "storageUsageState.invalidate" => {
            state.generation += 1;
            state.cache.clear();
            state.running_tokens.clear();
            json!({ "generation": state.generation })
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
