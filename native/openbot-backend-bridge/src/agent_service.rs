mod dispatch;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, ServiceState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ServiceState>>, String> {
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

struct ServiceState {
    stopped_turns: IndexMap<String, String>,
    welcome_skips: IndexMap<String, bool>,
    failed_stops: IndexMap<String, String>,
    requested_new_chats: IndexMap<String, bool>,
    settling_stale_task_turns: IndexMap<String, bool>,
    threads_without_github: IndexMap<String, i64>,
    unsaved_turn_ends: IndexMap<String, String>,
    steers_after_turn_start: IndexMap<String, Value>,
    pool_reads: IndexMap<String, i64>,
    pool_reading: IndexMap<String, bool>,
    from_chrome: IndexMap<String, bool>,
    live_voice_relayed: IndexMap<String, Value>,
    sign_in_providers: IndexMap<String, bool>,
}

impl ServiceState {
    fn new() -> Self {
        Self {
            stopped_turns: IndexMap::new(),
            welcome_skips: IndexMap::new(),
            failed_stops: IndexMap::new(),
            requested_new_chats: IndexMap::new(),
            settling_stale_task_turns: IndexMap::new(),
            threads_without_github: IndexMap::new(),
            unsaved_turn_ends: IndexMap::new(),
            steers_after_turn_start: IndexMap::new(),
            pool_reads: IndexMap::new(),
            pool_reading: IndexMap::new(),
            from_chrome: IndexMap::new(),
            live_voice_relayed: IndexMap::new(),
            sign_in_providers: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "agentService.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, ServiceState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "agentService.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "agentService.stoppedTurnGet" => state
            .stopped_turns
            .get(text_field(input, "agentId")?)
            .map_or(Value::Null, |text| Value::String(text.clone())),
        "agentService.stoppedTurnSet" => {
            state.stopped_turns.insert(
                text_field(input, "agentId")?.to_string(),
                text_field(input, "turnId")?.to_string(),
            );
            Value::Null
        }
        "agentService.welcomeSkipAdd" => {
            state.welcome_skips.insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "agentService.welcomeSkipDelete" => {
            Value::Bool(state.welcome_skips.shift_remove(text_field(input, "agentId")?).is_some())
        }
        "agentService.failedStopGet" => state
            .failed_stops
            .get(text_field(input, "key")?)
            .map_or(Value::Null, |text| Value::String(text.clone())),
        "agentService.failedStopSet" => {
            state.failed_stops.insert(
                text_field(input, "key")?.to_string(),
                text_field(input, "value")?.to_string(),
            );
            Value::Null
        }
        "agentService.failedStopDelete" => {
            state.failed_stops.shift_remove(text_field(input, "key")?);
            Value::Null
        }
        "agentService.requestedNewChatHas" => Value::Bool(
            state.requested_new_chats.contains_key(text_field(input, "agentId")?),
        ),
        "agentService.requestedNewChatAdd" => {
            state.requested_new_chats.insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "agentService.requestedNewChatDelete" => {
            Value::Bool(state.requested_new_chats.shift_remove(text_field(input, "agentId")?).is_some())
        }
        "agentService.settlingTaskHas" => Value::Bool(
            state.settling_stale_task_turns.contains_key(text_field(input, "agentId")?),
        ),
        "agentService.settlingTaskAdd" => {
            state
                .settling_stale_task_turns
                .insert(text_field(input, "agentId")?.to_string(), true);
            Value::Null
        }
        "agentService.settlingTaskDelete" => {
            state
                .settling_stale_task_turns
                .shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "agentService.threadsWithoutGithubClear" => {
            state.threads_without_github.clear();
            Value::Null
        }
        "agentService.threadsWithoutGithubSet" => {
            state.threads_without_github.insert(
                text_field(input, "threadId")?.to_string(),
                input.get("mark").and_then(Value::as_i64).ok_or_else(invalid)?,
            );
            Value::Null
        }
        "agentService.threadsWithoutGithubGet" => state
            .threads_without_github
            .get(text_field(input, "threadId")?)
            .map_or(Value::Null, |mark| Value::from(*mark)),
        "agentService.threadsWithoutGithubDelete" => {
            state
                .threads_without_github
                .shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "agentService.unsavedTurnEndHas" => Value::Bool(
            state.unsaved_turn_ends.contains_key(text_field(input, "turnId")?),
        ),
        "agentService.unsavedTurnEndGet" => state
            .unsaved_turn_ends
            .get(text_field(input, "turnId")?)
            .map_or(Value::Null, |text| Value::String(text.clone())),
        "agentService.unsavedTurnEndSet" => {
            state.unsaved_turn_ends.insert(
                text_field(input, "turnId")?.to_string(),
                text_field(input, "queued")?.to_string(),
            );
            Value::Null
        }
        "agentService.unsavedTurnEndDelete" => {
            state.unsaved_turn_ends.shift_remove(text_field(input, "turnId")?);
            Value::Null
        }
        "agentService.steerSet" => {
            state.steers_after_turn_start.insert(
                text_field(input, "deliveryId")?.to_string(),
                input.get("value").cloned().ok_or_else(invalid)?,
            );
            Value::Null
        }
        "agentService.steerDelete" => {
            state.steers_after_turn_start.shift_remove(text_field(input, "deliveryId")?);
            Value::Null
        }
        "agentService.steerEntries" => Value::Array(
            state
                .steers_after_turn_start
                .iter()
                .map(|(key, value)| json!([key, value]))
                .collect(),
        ),
        "agentService.poolReadGet" => state
            .pool_reads
            .get(text_field(input, "provider")?)
            .map_or(Value::Null, |mark| Value::from(*mark)),
        "agentService.poolReadSet" => {
            state.pool_reads.insert(
                text_field(input, "provider")?.to_string(),
                input.get("mark").and_then(Value::as_i64).ok_or_else(invalid)?,
            );
            Value::Null
        }
        "agentService.poolReadDelete" => {
            state.pool_reads.shift_remove(text_field(input, "provider")?);
            Value::Null
        }
        "agentService.poolReadingHas" => Value::Bool(
            state.pool_reading.contains_key(text_field(input, "provider")?),
        ),
        "agentService.poolReadingAdd" => {
            state.pool_reading.insert(text_field(input, "provider")?.to_string(), true);
            Value::Null
        }
        "agentService.poolReadingDelete" => {
            state.pool_reading.shift_remove(text_field(input, "provider")?);
            Value::Null
        }
        "agentService.fromChromeAdd" => {
            state.from_chrome.insert(text_field(input, "deliveryId")?.to_string(), true);
            Value::Null
        }
        "agentService.fromChromeHas" => Value::Bool(
            state.from_chrome.contains_key(text_field(input, "deliveryId")?),
        ),
        "agentService.fromChromeDelete" => {
            state.from_chrome.shift_remove(text_field(input, "deliveryId")?);
            Value::Null
        }
        "agentService.fromChromeKeys" => Value::Array(
            state.from_chrome.keys().cloned().map(Value::String).collect(),
        ),
        "agentService.fromChromeSize" => Value::from(state.from_chrome.len()),
        "agentService.liveVoiceGet" => state
            .live_voice_relayed
            .get(text_field(input, "deliveryId")?)
            .cloned()
            .unwrap_or(Value::Null),
        "agentService.liveVoiceSet" => {
            state.live_voice_relayed.insert(
                text_field(input, "deliveryId")?.to_string(),
                input.get("value").cloned().ok_or_else(invalid)?,
            );
            Value::Null
        }
        "agentService.liveVoiceDelete" => {
            state.live_voice_relayed.shift_remove(text_field(input, "deliveryId")?);
            Value::Null
        }
        "agentService.liveVoiceKeys" => Value::Array(
            state.live_voice_relayed.keys().cloned().map(Value::String).collect(),
        ),
        "agentService.liveVoiceSize" => Value::from(state.live_voice_relayed.len()),
        "agentService.signInProviderHas" => Value::Bool(
            state.sign_in_providers.contains_key(text_field(input, "provider")?),
        ),
        "agentService.signInProvidersReplace" => {
            state.sign_in_providers.clear();
            for provider in input.get("providers").and_then(Value::as_array).ok_or_else(invalid)? {
                let provider = provider.as_str().ok_or_else(invalid)?;
                state.sign_in_providers.insert(provider.to_string(), true);
            }
            Value::Null
        }
        "agentService.signInProviderKeys" => Value::Array(
            state.sign_in_providers.keys().cloned().map(Value::String).collect(),
        ),
        "agentService.clear" => {
            state.stopped_turns.clear();
            state.welcome_skips.clear();
            state.failed_stops.clear();
            state.requested_new_chats.clear();
            state.settling_stale_task_turns.clear();
            state.threads_without_github.clear();
            state.unsaved_turn_ends.clear();
            state.steers_after_turn_start.clear();
            state.pool_reads.clear();
            state.pool_reading.clear();
            state.from_chrome.clear();
            state.live_voice_relayed.clear();
            state.sign_in_providers.clear();
            Value::Null
        }
        operation if operation.starts_with("agentService.dispatch.") => {
            dispatch::run(operation, state, input)?
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
