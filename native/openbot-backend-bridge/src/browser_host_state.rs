use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct ProxyFailureEntry {
    failure: String,
    member_id: Option<String>,
}

struct TokenValue {
    token: u64,
    value: Value,
}

struct DownloadNoteEntry {
    id: u64,
    tab: Value,
    thread_id: Option<String>,
    text: String,
}

struct PageClosedTabEntry {
    owner_thread_id: Option<String>,
    owner_agent_id: Option<String>,
    shared_thread_ids: Vec<String>,
}

struct BrowserHostState {
    proxy_failures: HashMap<String, ProxyFailureEntry>,
    reserved_download_paths: HashSet<String>,
    download_notes: Vec<DownloadNoteEntry>,
    next_note_id: u64,
    active_downloads: i64,
    shared_locations: HashMap<String, TokenValue>,
    always_locations: HashMap<String, TokenValue>,
    answering_locations: HashSet<String>,
    takeover_tab_ids: HashSet<String>,
    takeover_sign_in_tab_ids: HashSet<String>,
    user_control_tab_ids: IndexMap<String, TokenValue>,
    page_closed_tabs: IndexMap<String, PageClosedTabEntry>,
    next_token: u64,
}

impl BrowserHostState {
    fn new() -> Self {
        Self {
            proxy_failures: HashMap::new(),
            reserved_download_paths: HashSet::new(),
            download_notes: Vec::new(),
            next_note_id: 1,
            active_downloads: 0,
            shared_locations: HashMap::new(),
            always_locations: HashMap::new(),
            answering_locations: HashSet::new(),
            takeover_tab_ids: HashSet::new(),
            takeover_sign_in_tab_ids: HashSet::new(),
            user_control_tab_ids: IndexMap::new(),
            page_closed_tabs: IndexMap::new(),
            next_token: 1,
        }
    }

    fn mint_token(&mut self) -> u64 {
        let token = self.next_token;
        self.next_token += 1;
        token
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, BrowserHostState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, BrowserHostState>>, String> {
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

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn holder_matches_owner(holder: &Value, owner: &Value) -> bool {
    let Some(h) = holder.as_object() else {
        return false;
    };
    let Some(o) = owner.as_object() else {
        return false;
    };
    let h_kind = h.get("kind").and_then(Value::as_str).unwrap_or("");
    let o_kind = o.get("kind").and_then(Value::as_str).unwrap_or("");
    match o_kind {
        "local" => h_kind == "local",
        "session" => {
            h_kind == "member"
                && h.get("sessionId").and_then(Value::as_str)
                    == o.get("sessionId").and_then(Value::as_str)
        }
        "member" => {
            h_kind == "member"
                && h.get("memberId").and_then(Value::as_str)
                    == o.get("memberId").and_then(Value::as_str)
        }
        _ => false,
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "browserHostState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, BrowserHostState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "browserHostState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "browserHostState.proxyFailureGet" => state
            .proxy_failures
            .get(text_field(input, "proxyId")?)
            .map(|entry| Value::String(entry.failure.clone()))
            .unwrap_or(Value::Null),
        "browserHostState.proxyFailureSet" => {
            let proxy_id = text_field(input, "proxyId")?.to_string();
            let failure = optional_text(input, "failure");
            let member_id = optional_text(input, "memberId").map(str::to_string);
            let current = state
                .proxy_failures
                .get(&proxy_id)
                .map(|entry| entry.failure.as_str());
            if current == failure {
                Value::Bool(false)
            } else {
                match failure {
                    None => {
                        state.proxy_failures.remove(&proxy_id);
                    }
                    Some(text) => {
                        state.proxy_failures.insert(
                            proxy_id,
                            ProxyFailureEntry {
                                failure: text.to_string(),
                                member_id,
                            },
                        );
                    }
                }
                Value::Bool(true)
            }
        }
        "browserHostState.proxyFailureDelete" => {
            state.proxy_failures.remove(text_field(input, "proxyId")?);
            Value::Null
        }
        "browserHostState.proxyFailuresForgetMember" => {
            let member_id = text_field(input, "memberId")?;
            state
                .proxy_failures
                .retain(|_, entry| entry.member_id.as_deref() != Some(member_id));
            Value::Null
        }
        "browserHostState.downloadStart" => {
            let path = text_field(input, "path")?.to_string();
            state.reserved_download_paths.insert(path);
            state.active_downloads += 1;
            json!({ "active": state.active_downloads })
        }
        "browserHostState.downloadDone" => {
            let path = text_field(input, "path")?;
            state.reserved_download_paths.remove(path);
            state.active_downloads -= 1;
            json!({ "active": state.active_downloads })
        }
        "browserHostState.downloadSnapshot" => {
            json!({
                "reserved": state.reserved_download_paths.iter().cloned().map(Value::String).collect::<Vec<_>>(),
                "active": state.active_downloads,
            })
        }
        "browserHostState.downloadNoteUpsert" => {
            let existing_id = input.get("id").and_then(Value::as_u64);
            let text = text_field(input, "text")?.to_string();
            if let Some(id) = existing_id
                && let Some(entry) = state.download_notes.iter_mut().find(|entry| entry.id == id)
            {
                entry.text = text;
                json!({ "id": id })
            } else {
                let max_notes = input
                    .get("maxNotes")
                    .and_then(Value::as_u64)
                    .unwrap_or(20) as usize;
                let tab = input.get("tab").cloned().unwrap_or(Value::Null);
                let thread_id = optional_text(input, "threadId").map(str::to_string);
                let id = state.next_note_id;
                state.next_note_id += 1;
                state.download_notes.push(DownloadNoteEntry {
                    id,
                    tab,
                    thread_id,
                    text,
                });
                if state.download_notes.len() > max_notes {
                    let drop_count = state.download_notes.len() - max_notes;
                    state.download_notes.drain(0..drop_count);
                }
                json!({ "id": id })
            }
        }
        "browserHostState.downloadNotesForThread" => {
            let thread_id = text_field(input, "threadId")?;
            let notes: Vec<Value> = state
                .download_notes
                .iter()
                .filter(|entry| {
                    entry.thread_id.is_none() || entry.thread_id.as_deref() == Some(thread_id)
                })
                .map(|entry| json!({ "id": entry.id, "tab": entry.tab, "text": entry.text }))
                .collect();
            Value::Array(notes)
        }
        "browserHostState.downloadNotesRemove" => {
            let ids: HashSet<u64> = input
                .get("ids")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?
                .iter()
                .filter_map(Value::as_u64)
                .collect();
            state.download_notes.retain(|entry| !ids.contains(&entry.id));
            Value::Null
        }
        "browserHostState.answeringLocationBegin" => {
            let request_id = text_field(input, "requestId")?.to_string();
            Value::Bool(state.answering_locations.insert(request_id))
        }
        "browserHostState.answeringLocationEnd" => {
            state
                .answering_locations
                .remove(text_field(input, "requestId")?);
            Value::Null
        }
        "browserHostState.sharedLocationGet" => state
            .shared_locations
            .get(text_field(input, "tabId")?)
            .map(|entry| entry.value.clone())
            .unwrap_or(Value::Null),
        "browserHostState.sharedLocationSet" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            let value = input.get("value").cloned().ok_or_else(invalid)?;
            let token = state.mint_token();
            state
                .shared_locations
                .insert(tab_id, TokenValue { token, value });
            json!({ "token": token })
        }
        "browserHostState.sharedLocationDelete" => {
            Value::Bool(state.shared_locations.remove(text_field(input, "tabId")?).is_some())
        }
        "browserHostState.sharedLocationDeleteIfToken" => {
            let tab_id = text_field(input, "tabId")?;
            let token = u64_field(input, "token")?;
            let matches = state
                .shared_locations
                .get(tab_id)
                .is_some_and(|entry| entry.token == token);
            if matches {
                state.shared_locations.remove(tab_id);
            }
            Value::Bool(matches)
        }
        "browserHostState.sharedLocationMatchesToken" => {
            let tab_id = text_field(input, "tabId")?;
            let token = u64_field(input, "token")?;
            Value::Bool(
                state
                    .shared_locations
                    .get(tab_id)
                    .is_some_and(|entry| entry.token == token),
            )
        }
        "browserHostState.alwaysLocationGet" => state
            .always_locations
            .get(text_field(input, "key")?)
            .map(|entry| entry.value.clone())
            .unwrap_or(Value::Null),
        "browserHostState.alwaysLocationSwap" => {
            let key = text_field(input, "key")?.to_string();
            let value = input.get("value").cloned().ok_or_else(invalid)?;
            let previous = state.always_locations.get(&key).map(|entry| entry.value.clone());
            let token = state.mint_token();
            state
                .always_locations
                .insert(key, TokenValue { token, value });
            json!({ "token": token, "previous": previous })
        }
        "browserHostState.alwaysLocationRollback" => {
            let key = text_field(input, "key")?.to_string();
            let token = u64_field(input, "token")?;
            let matches = state
                .always_locations
                .get(&key)
                .is_some_and(|entry| entry.token == token);
            if matches {
                match input.get("previous") {
                    Some(previous) if !previous.is_null() => {
                        let next_token = state.mint_token();
                        state.always_locations.insert(
                            key,
                            TokenValue {
                                token: next_token,
                                value: previous.clone(),
                            },
                        );
                    }
                    _ => {
                        state.always_locations.remove(&key);
                    }
                }
            }
            Value::Bool(matches)
        }
        "browserHostState.takeoverHas" => {
            Value::Bool(state.takeover_tab_ids.contains(text_field(input, "tabId")?))
        }
        "browserHostState.takeoverBegin" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            state.takeover_tab_ids.insert(tab_id.clone());
            state.takeover_sign_in_tab_ids.remove(&tab_id);
            Value::Null
        }
        "browserHostState.takeoverEnd" => {
            let tab_id = text_field(input, "tabId")?;
            state.takeover_tab_ids.remove(tab_id);
            state.takeover_sign_in_tab_ids.remove(tab_id);
            Value::Null
        }
        "browserHostState.takeoverDelete" => {
            state.takeover_tab_ids.remove(text_field(input, "tabId")?);
            Value::Null
        }
        "browserHostState.takeoverSignInMark" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            if state.takeover_tab_ids.contains(&tab_id) {
                state.takeover_sign_in_tab_ids.insert(tab_id);
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "browserHostState.takeoverSignInHas" => Value::Bool(
            state
                .takeover_sign_in_tab_ids
                .contains(text_field(input, "tabId")?),
        ),
        "browserHostState.userControlHas" => {
            Value::Bool(state.user_control_tab_ids.contains_key(text_field(input, "tabId")?))
        }
        "browserHostState.userControlGet" => state
            .user_control_tab_ids
            .get(text_field(input, "tabId")?)
            .map(|entry| entry.value.clone())
            .unwrap_or(Value::Null),
        "browserHostState.userControlSet" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            let holder = input.get("holder").cloned().ok_or_else(invalid)?;
            let token = state.mint_token();
            state
                .user_control_tab_ids
                .insert(tab_id, TokenValue { token, value: holder });
            json!({ "token": token })
        }
        "browserHostState.userControlMatchesToken" => {
            let tab_id = text_field(input, "tabId")?;
            let token = u64_field(input, "token")?;
            Value::Bool(
                state
                    .user_control_tab_ids
                    .get(tab_id)
                    .is_some_and(|entry| entry.token == token),
            )
        }
        "browserHostState.userControlDelete" => {
            Value::Bool(
                state
                    .user_control_tab_ids
                    .shift_remove(text_field(input, "tabId")?)
                    .is_some(),
            )
        }
        "browserHostState.userControlEntries" => {
            let entries: Vec<Value> = state
                .user_control_tab_ids
                .iter()
                .map(|(tab_id, entry)| json!({ "tabId": tab_id, "holder": entry.value }))
                .collect();
            Value::Array(entries)
        }
        "browserHostState.userControlTabsForOwner" => {
            let owner = input.get("owner").ok_or_else(invalid)?;
            let tabs: Vec<Value> = state
                .user_control_tab_ids
                .iter()
                .filter(|(_, entry)| holder_matches_owner(&entry.value, owner))
                .map(|(tab_id, _)| Value::String(tab_id.clone()))
                .collect();
            Value::Array(tabs)
        }
        "browserHostState.tabHeldOrTakeover" => {
            let tab_id = text_field(input, "tabId")?;
            Value::Bool(
                state.takeover_tab_ids.contains(tab_id)
                    || state.user_control_tab_ids.contains_key(tab_id),
            )
        }
        "browserHostState.clearTabControls" => {
            let tab_id = text_field(input, "tabId")?;
            state.takeover_tab_ids.remove(tab_id);
            state.takeover_sign_in_tab_ids.remove(tab_id);
            state.user_control_tab_ids.shift_remove(tab_id);
            Value::Null
        }
        "browserHostState.clearDestroyState" => {
            state.shared_locations.clear();
            state.always_locations.clear();
            state.user_control_tab_ids.clear();
            Value::Null
        }
        "browserHostState.pageClosedGet" => {
            let tab_id = text_field(input, "tabId")?;
            match state.page_closed_tabs.get(tab_id) {
                Some(entry) => json!({
                    "ownerThreadId": entry.owner_thread_id,
                    "ownerAgentId": entry.owner_agent_id,
                    "sharedThreadIds": entry.shared_thread_ids,
                }),
                None => Value::Null,
            }
        }
        "browserHostState.pageClosedPut" => {
            let tab_id = text_field(input, "tabId")?.to_string();
            let owner_thread_id = optional_text(input, "ownerThreadId").map(str::to_string);
            let owner_agent_id = optional_text(input, "ownerAgentId").map(str::to_string);
            let shared_thread_ids: Vec<String> = input
                .get("sharedThreadIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(32) as usize;
            state.page_closed_tabs.insert(
                tab_id,
                PageClosedTabEntry {
                    owner_thread_id,
                    owner_agent_id,
                    shared_thread_ids,
                },
            );
            if state.page_closed_tabs.len() > limit {
                state.page_closed_tabs.shift_remove_index(0);
            }
            Value::Null
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
