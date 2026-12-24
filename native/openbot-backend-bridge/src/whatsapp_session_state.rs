use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct CachedGroup {
    metadata: Value,
    at: f64,
}

struct WhatsAppSessionState {
    groups: HashMap<String, CachedGroup>,
    last_send: HashMap<String, f64>,
    unread: Vec<Value>,
    started: bool,
    browser_name: String,
    opened_at: f64,
    history_sent_at_open: bool,
    last_frame_at: f64,
}

impl WhatsAppSessionState {
    fn new() -> Self {
        Self {
            groups: HashMap::new(),
            last_send: HashMap::new(),
            unread: Vec::new(),
            started: false,
            browser_name: "OpenBot".to_string(),
            opened_at: 0.0,
            history_sent_at_open: false,
            last_frame_at: 0.0,
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, WhatsAppSessionState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, WhatsAppSessionState>>, String> {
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

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn normalize_session_state(raw: &str) -> &'static str {
    match raw {
        "connecting" => "connecting",
        "open" => "open",
        "reconnecting" => "reconnecting",
        "failing" => "failing",
        "logged_out" => "logged_out",
        "replaced" => "replaced",
        "unreachable" => "unreachable",
        _ => "stopped",
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "whatsappSessionState.sessionStateOf" => {
            let value = text_field(input, "value")?;
            return value_result(Value::String(normalize_session_state(value).to_string()));
        }
        "whatsappSessionState.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, WhatsAppSessionState::new());
            return value_result(json!({ "instance": instance }));
        }
        "whatsappSessionState.drop" => {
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
        "whatsappSessionState.start" => {
            state.started = true;
            state.browser_name = text_field(input, "browserName")?.to_string();
            Value::Null
        }
        "whatsappSessionState.setStarted" => {
            state.started = bool_field(input, "started")?;
            Value::Null
        }
        "whatsappSessionState.isStarted" => Value::Bool(state.started),
        "whatsappSessionState.browserName" => Value::String(state.browser_name.clone()),
        "whatsappSessionState.recordOpen" => {
            let opened_at = f64_field(input, "openedAt")?;
            state.opened_at = opened_at;
            state.history_sent_at_open = bool_field(input, "historySentAtOpen")?;
            state.last_frame_at = opened_at;
            Value::Null
        }
        "whatsappSessionState.openedAt" => json!(state.opened_at),
        "whatsappSessionState.upsertWindow" => {
            let now = f64_field(input, "now")?;
            json!({
                "openedAt": state.opened_at,
                "synced": state.history_sent_at_open,
                "now": now,
            })
        }
        "whatsappSessionState.setLastFrameAt" => {
            state.last_frame_at = f64_field(input, "at")?;
            Value::Null
        }
        "whatsappSessionState.lastFrameAt" => json!(state.last_frame_at),
        "whatsappSessionState.groupGet" => {
            let jid = text_field(input, "jid")?;
            let now = f64_field(input, "now")?;
            let max_age_ms = f64_field(input, "maxAgeMs")?;
            match state.groups.get(jid) {
                Some(entry) if now - entry.at < max_age_ms => entry.metadata.clone(),
                _ => Value::Null,
            }
        }
        "whatsappSessionState.groupSet" => {
            let jid = text_field(input, "jid")?.to_string();
            let metadata = input.get("metadata").cloned().ok_or_else(invalid)?;
            let at = f64_field(input, "at")?;
            state.groups.insert(jid, CachedGroup { metadata, at });
            Value::Null
        }
        "whatsappSessionState.groupSetMany" => {
            let at = f64_field(input, "at")?;
            let entries = input
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            for entry in entries {
                if let Some(obj) = entry.as_object()
                    && let Some(id) = obj.get("id").and_then(Value::as_str)
                {
                    state.groups.insert(
                        id.to_string(),
                        CachedGroup {
                            metadata: entry.clone(),
                            at,
                        },
                    );
                }
            }
            Value::Null
        }
        "whatsappSessionState.sendGapMs" => {
            let jid = text_field(input, "jid")?;
            let now = f64_field(input, "now")?;
            let pacing_ms = f64_field(input, "pacingMs")?;
            let random = f64_field(input, "random")?;
            let last = state.last_send.get(jid).copied().unwrap_or(0.0);
            json!(pacing_ms * (1.0 + random / 2.0) - (now - last))
        }
        "whatsappSessionState.recordSend" => {
            let jid = text_field(input, "jid")?.to_string();
            let at = f64_field(input, "at")?;
            state.last_send.insert(jid, at);
            Value::Null
        }
        "whatsappSessionState.unreadPush" => {
            let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(200) as usize;
            if state.unread.len() < limit {
                let event = input.get("event").cloned().ok_or_else(invalid)?;
                state.unread.push(event);
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "whatsappSessionState.unreadDrain" => {
            let drained: Vec<Value> = state.unread.drain(..).collect();
            Value::Array(drained)
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
