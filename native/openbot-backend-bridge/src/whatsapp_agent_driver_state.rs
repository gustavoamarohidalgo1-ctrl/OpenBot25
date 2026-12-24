use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const RECENT_LIMIT: usize = 200;
const MENU_LIMIT: usize = 50;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

struct ConnectionState {
    owner_id: Option<String>,
    offset: Option<u64>,
    names: HashMap<String, String>,
    menus: IndexMap<String, Value>,
    recent: Vec<Value>,
}

impl ConnectionState {
    fn new(owner_id: Option<String>, offset_raw: Option<&str>) -> Self {
        Self {
            owner_id: owner_id.filter(|value| !value.is_empty()),
            offset: parse_offset(offset_raw),
            names: HashMap::new(),
            menus: IndexMap::new(),
            recent: Vec::new(),
        }
    }
}

struct RuntimeState {
    states: HashMap<String, ConnectionState>,
}

impl RuntimeState {
    fn new() -> Self {
        Self {
            states: HashMap::new(),
        }
    }

    fn ensure(&mut self, workspace_id: &str) -> &mut ConnectionState {
        self.states
            .entry(workspace_id.to_string())
            .or_insert_with(|| ConnectionState::new(None, None))
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, RuntimeState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, RuntimeState>>, String> {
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

fn parse_offset(raw: Option<&str>) -> Option<u64> {
    let text = raw?;
    if text.is_empty() {
        return None;
    }
    let parsed: f64 = text.trim().parse().ok()?;
    if !parsed.is_finite() || parsed < 0.0 || parsed.fract() != 0.0 {
        return None;
    }
    let value = parsed as u64;
    if value <= MAX_SAFE_INTEGER {
        Some(value)
    } else {
        None
    }
}

fn entry_str<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry.get(key).and_then(Value::as_str).unwrap_or("")
}

fn approval_decision(text: &str) -> Option<&'static str> {
    let trimmed = text.trim().to_ascii_lowercase();
    match trimmed.as_str() {
        "1" | "approve" | "yes" => Some("accept"),
        "2" | "deny" | "no" => Some("decline"),
        _ => None,
    }
}

fn latest_menu_for<'a>(state: &'a ConnectionState, chat_id: &str) -> Option<(&'a String, &'a Value)> {
    state
        .menus
        .iter()
        .rev()
        .find(|(_, menu)| menu.get("chatId").and_then(Value::as_str) == Some(chat_id))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "whatsappAgentDriverState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, RuntimeState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "whatsappAgentDriverState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    if op == "whatsappAgentDriverState.shouldReport" {
        let previous = input.get("previous").and_then(Value::as_str);
        let next = text_field(input, "next")?;
        let has_detail = input
            .get("hasDetail")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        return value_result(Value::Bool(!(previous == Some(next) && !has_detail)));
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let runtime = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "whatsappAgentDriverState.ensureState" => {
            let workspace_id = text_field(input, "workspaceId")?;
            if !runtime.states.contains_key(workspace_id) {
                let owner_id = input
                    .get("ownerId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let offset_raw = input.get("offsetRaw").and_then(Value::as_str);
                runtime
                    .states
                    .insert(workspace_id.to_string(), ConnectionState::new(owner_id, offset_raw));
            }
            Value::Null
        }
        "whatsappAgentDriverState.forget" => {
            let workspace_id = text_field(input, "workspaceId")?;
            runtime.states.remove(workspace_id);
            Value::Null
        }
        "whatsappAgentDriverState.ownerGet" => {
            let workspace_id = text_field(input, "workspaceId")?;
            runtime
                .states
                .get(workspace_id)
                .and_then(|state| state.owner_id.clone())
                .map(Value::String)
                .unwrap_or(Value::Null)
        }
        "whatsappAgentDriverState.ownerSet" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let owner_id = input
                .get("ownerId")
                .and_then(Value::as_str)
                .map(str::to_string);
            let state = runtime.ensure(workspace_id);
            let changed = state.owner_id != owner_id;
            state.owner_id = owner_id;
            Value::Bool(changed)
        }
        "whatsappAgentDriverState.offsetGet" => {
            let workspace_id = text_field(input, "workspaceId")?;
            runtime
                .states
                .get(workspace_id)
                .and_then(|state| state.offset)
                .map(|offset| Value::Number(offset.into()))
                .unwrap_or(Value::Null)
        }
        "whatsappAgentDriverState.offsetSet" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let offset = input.get("offset").and_then(Value::as_u64);
            let state = runtime.ensure(workspace_id);
            let changed = state.offset != offset;
            state.offset = offset;
            Value::Bool(changed)
        }
        "whatsappAgentDriverState.nameGet" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let user_id = text_field(input, "userId")?;
            runtime
                .states
                .get(workspace_id)
                .and_then(|state| state.names.get(user_id))
                .cloned()
                .map(Value::String)
                .unwrap_or(Value::Null)
        }
        "whatsappAgentDriverState.namesMerge" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let entries = input
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let state = runtime.ensure(workspace_id);
            for item in entries {
                if let Some(pair) = item.as_array()
                    && pair.len() >= 2
                    && let (Some(user_id), Some(name)) = (pair[0].as_str(), pair[1].as_str())
                {
                    state.names.insert(user_id.to_string(), name.to_string());
                }
            }
            Value::Null
        }
        "whatsappAgentDriverState.remember" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let entry = input.get("entry").cloned().ok_or_else(invalid)?;
            let state = runtime.ensure(workspace_id);
            state.recent.push(entry);
            if state.recent.len() > RECENT_LIMIT {
                let excess = state.recent.len() - RECENT_LIMIT;
                state.recent.drain(0..excess);
            }
            Value::Null
        }
        "whatsappAgentDriverState.rememberMenu" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let message_id = text_field(input, "messageId")?.to_string();
            let menu = input.get("menu").cloned().ok_or_else(invalid)?;
            let state = runtime.ensure(workspace_id);
            state.menus.insert(message_id, menu);
            while state.menus.len() > MENU_LIMIT {
                state.menus.shift_remove_index(0);
            }
            Value::Null
        }
        "whatsappAgentDriverState.menuDelete" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let message_id = text_field(input, "messageId")?;
            if let Some(state) = runtime.states.get_mut(workspace_id) {
                state.menus.shift_remove(message_id);
            }
            Value::Null
        }
        "whatsappAgentDriverState.latestMenu" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let chat_id = text_field(input, "chatId")?;
            runtime
                .states
                .get(workspace_id)
                .and_then(|state| latest_menu_for(state, chat_id))
                .map(|(message_id, menu)| json!({ "messageId": message_id, "menu": menu }))
                .unwrap_or(Value::Null)
        }
        "whatsappAgentDriverState.filterRecent" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let limit = input.get("limit").and_then(Value::as_i64).unwrap_or(0);
            let before = input.get("before").and_then(Value::as_str);
            let query = input.get("query").and_then(Value::as_str).unwrap_or("");
            let words: Vec<String> = query
                .to_lowercase()
                .split_whitespace()
                .map(str::to_string)
                .collect();
            let mut matched: Vec<Value> = Vec::new();
            if let Some(state) = runtime.states.get(workspace_id) {
                for entry in &state.recent {
                    if let Some(cutoff) = before
                        && !cutoff.is_empty()
                        && entry_str(entry, "sentAt") >= cutoff
                    {
                        continue;
                    }
                    if !words.is_empty() {
                        let text = format!(
                            "{} {}",
                            entry_str(entry, "authorName"),
                            entry_str(entry, "text")
                        )
                        .to_lowercase();
                        if !words.iter().all(|word| text.contains(word.as_str())) {
                            continue;
                        }
                    }
                    matched.push(entry.clone());
                }
            }
            let start = if limit <= 0 {
                0
            } else {
                matched.len().saturating_sub(limit as usize)
            };
            Value::Array(matched.split_off(start))
        }
        "whatsappAgentDriverState.matchApproval" => {
            let workspace_id = text_field(input, "workspaceId")?;
            let chat_id = text_field(input, "chatId")?;
            let text = text_field(input, "text")?;
            let has_files = input
                .get("hasFiles")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if has_files {
                Value::Null
            } else if let Some(decision) = approval_decision(text) {
                let Some(state) = runtime.states.get(workspace_id) else {
                    return value_result(Value::Null);
                };
                let Some((message_id, menu)) = latest_menu_for(state, chat_id) else {
                    return value_result(Value::Null);
                };
                let token = menu
                    .get("buttons")
                    .and_then(Value::as_array)
                    .and_then(|buttons| {
                        buttons.iter().find(|button| {
                            button.get("action").and_then(Value::as_str) == Some(decision)
                        })
                    })
                    .and_then(|button| button.get("token"))
                    .and_then(Value::as_str);
                match token {
                    Some(token) => json!({
                        "decision": decision,
                        "token": token,
                        "platformMessageId": message_id
                    }),
                    None => Value::Null,
                }
            } else {
                Value::Null
            }
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
