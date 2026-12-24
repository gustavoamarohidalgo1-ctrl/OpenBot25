use crate::js_text::{js_trim, utf16_slice};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const NAME_LIMIT: usize = 256;
const RECENT_LIMIT: usize = 200;
const MENU_LIMIT: usize = 200;
const DETAIL_LIMIT: usize = 500;

struct WhatsAppChatsState {
    names: HashMap<String, String>,
    group_names: HashMap<String, String>,
    recent: Vec<Value>,
    menus: IndexMap<String, Value>,
    keys: IndexMap<String, Value>,
    media_order: IndexSet<String>,
}

impl WhatsAppChatsState {
    fn new() -> Self {
        Self {
            names: HashMap::new(),
            group_names: HashMap::new(),
            recent: Vec::new(),
            menus: IndexMap::new(),
            keys: IndexMap::new(),
            media_order: IndexSet::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, WhatsAppChatsState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, WhatsAppChatsState>>, String> {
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

fn trim_name(value: Option<&Value>) -> Option<String> {
    let text = js_trim(value?.as_str()?);
    if text.is_empty() {
        None
    } else {
        Some(utf16_slice(text, 0, NAME_LIMIT))
    }
}

fn entry_str<'a>(entry: &'a Value, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Value::as_str)
}

fn strip_fields(entry: &Value, keys: &[&str]) -> Value {
    let Some(map) = entry.as_object() else {
        return entry.clone();
    };
    let mut out = Map::with_capacity(map.len());
    for (key, value) in map {
        if !keys.contains(&key.as_str()) {
            out.insert(key.clone(), value.clone());
        }
    }
    Value::Object(out)
}

fn lru_insert(map: &mut IndexMap<String, Value>, key: String, value: Value, limit: usize) {
    map.shift_remove(&key);
    map.insert(key, value);
    while map.len() > limit {
        map.shift_remove_index(0);
    }
}

fn find_message_index(recent: &[Value], chat_jid: &str, message_id: &str, author_id: &str) -> Option<usize> {
    recent.iter().position(|entry| {
        entry_str(entry, "chatJid") == Some(chat_jid)
            && entry_str(entry, "id") == Some(message_id)
            && entry_str(entry, "authorId") == Some(author_id)
    })
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "whatsappChatsState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, WhatsAppChatsState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "whatsappChatsState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "whatsappChatsState.nameGet" => {
            let key = text_field(input, "key")?;
            state
                .names
                .get(key)
                .cloned()
                .map(Value::String)
                .unwrap_or(Value::Null)
        }
        "whatsappChatsState.nameSet" => {
            let key = text_field(input, "key")?;
            if let Some(name) = trim_name(input.get("value")) {
                state.names.insert(key.to_string(), name);
            }
            Value::Null
        }
        "whatsappChatsState.groupNameGet" => {
            let key = text_field(input, "key")?;
            state
                .group_names
                .get(key)
                .cloned()
                .map(Value::String)
                .unwrap_or(Value::Null)
        }
        "whatsappChatsState.groupNameSet" => {
            let key = text_field(input, "key")?;
            if let Some(name) = trim_name(input.get("value")) {
                state.group_names.insert(key.to_string(), name);
            }
            Value::Null
        }
        "whatsappChatsState.rememberMessage" => {
            let entry = input.get("entry").ok_or_else(invalid)?;
            let id = entry_str(entry, "id").ok_or_else(invalid)?;
            let chat_jid = entry_str(entry, "chatJid").ok_or_else(invalid)?;
            let exists = state
                .recent
                .iter()
                .any(|item| entry_str(item, "id") == Some(id) && entry_str(item, "chatJid") == Some(chat_jid));
            if exists {
                Value::Bool(false)
            } else {
                state.recent.push(entry.clone());
                if state.recent.len() > RECENT_LIMIT {
                    state.recent.remove(0);
                }
                Value::Bool(true)
            }
        }
        "whatsappChatsState.recentSnapshot" => Value::Array(state.recent.clone()),
        "whatsappChatsState.historyEntries" => {
            let chat_jid = text_field(input, "chatJid")?;
            let thread_key = text_field(input, "threadKey")?;
            let after_id = input.get("afterId").and_then(Value::as_str);
            let before_id = text_field(input, "beforeId")?;
            let filtered: Vec<&Value> = state
                .recent
                .iter()
                .filter(|entry| {
                    entry_str(entry, "chatJid") == Some(chat_jid)
                        && entry_str(entry, "threadKey") == Some(thread_key)
                })
                .collect();
            let before_idx = filtered
                .iter()
                .position(|entry| entry_str(entry, "id") == Some(before_id));
            let after_idx = match after_id {
                None => None,
                Some(id) => filtered
                    .iter()
                    .position(|entry| entry_str(entry, "id") == Some(id)),
            };
            let start = after_idx.map(|idx| idx + 1).unwrap_or(0);
            let end = before_idx.unwrap_or(filtered.len());
            if start >= end {
                Value::Array(Vec::new())
            } else {
                let items = filtered[start..end]
                    .iter()
                    .map(|entry| strip_fields(entry, &["chatJid", "threadKey", "authorId"]))
                    .collect();
                Value::Array(items)
            }
        }
        "whatsappChatsState.selectRecent" => {
            let chat_jid = text_field(input, "chatJid")?;
            let thread_key = input.get("threadKey").and_then(Value::as_str);
            let limit_raw = input.get("limit").and_then(Value::as_i64).unwrap_or(0);
            let matches = input
                .get("matches")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut matched: Vec<Value> = Vec::new();
            for (index, entry) in state.recent.iter().enumerate() {
                if entry_str(entry, "chatJid") != Some(chat_jid) {
                    continue;
                }
                if let Some(thread) = thread_key
                    && entry_str(entry, "threadKey") != Some(thread)
                {
                    continue;
                }
                if matches.get(index).and_then(Value::as_bool) != Some(true) {
                    continue;
                }
                matched.push(strip_fields(entry, &["chatJid", "threadKey"]));
            }
            let keep = if limit_raw <= 0 {
                matched.len()
            } else {
                limit_raw as usize
            };
            let start = matched.len().saturating_sub(keep);
            Value::Array(matched.split_off(start))
        }
        "whatsappChatsState.forgetMessage" => {
            let chat_jid = text_field(input, "chatJid")?;
            let message_id = text_field(input, "messageId")?;
            let author_id = text_field(input, "authorId")?;
            if let Some(index) = find_message_index(&state.recent, chat_jid, message_id, author_id) {
                state.recent.remove(index);
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "whatsappChatsState.editMessage" => {
            let chat_jid = text_field(input, "chatJid")?;
            let message_id = text_field(input, "messageId")?;
            let author_id = text_field(input, "authorId")?;
            let text = text_field(input, "text")?;
            if let Some(index) = find_message_index(&state.recent, chat_jid, message_id, author_id) {
                if let Some(map) = state.recent[index].as_object_mut() {
                    map.insert("text".to_string(), Value::String(text.to_string()));
                }
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "whatsappChatsState.keyRemember" => {
            let key = text_field(input, "key")?.to_string();
            let val = input.get("value").cloned().ok_or_else(invalid)?;
            lru_insert(&mut state.keys, key, val, DETAIL_LIMIT);
            Value::Null
        }
        "whatsappChatsState.keyGet" => {
            let key = text_field(input, "key")?;
            state.keys.get(key).cloned().unwrap_or(Value::Null)
        }
        "whatsappChatsState.mediaTrack" => {
            let key = text_field(input, "key")?.to_string();
            state.media_order.shift_remove(&key);
            state.media_order.insert(key);
            let mut evicted: Vec<Value> = Vec::new();
            while state.media_order.len() > DETAIL_LIMIT {
                if let Some(removed) = state.media_order.shift_remove_index(0) {
                    evicted.push(Value::String(removed));
                }
            }
            Value::Array(evicted)
        }
        "whatsappChatsState.menuRemember" => {
            let key = text_field(input, "key")?.to_string();
            let val = input.get("value").cloned().ok_or_else(invalid)?;
            lru_insert(&mut state.menus, key, val, MENU_LIMIT);
            Value::Null
        }
        "whatsappChatsState.menuGet" => {
            let key = text_field(input, "key")?;
            state.menus.get(key).cloned().unwrap_or(Value::Null)
        }
        "whatsappChatsState.menuForget" => {
            let key = text_field(input, "key")?;
            state.menus.shift_remove(key);
            Value::Null
        }
        "whatsappChatsState.menuSnapshot" => {
            let pairs: Vec<Value> = state
                .menus
                .iter()
                .map(|(k, v)| json!([k, v]))
                .collect();
            Value::Array(pairs)
        }
        "whatsappChatsState.latestMenu" => {
            let chat_jid = text_field(input, "chatJid")?;
            let thread_key = text_field(input, "threadKey")?;
            state
                .menus
                .iter()
                .rev()
                .find(|(_, menu)| {
                    entry_str(menu, "chatJid") == Some(chat_jid)
                        && entry_str(menu, "threadKey") == Some(thread_key)
                })
                .map(|(message_id, menu)| json!({ "messageId": message_id, "menu": menu }))
                .unwrap_or(Value::Null)
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
