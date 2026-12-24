use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct ProviderRuntimeState {
    off: IndexSet<String>,
    installed_chosen: HashSet<String>,
    installed_fallback: HashSet<String>,
}

impl ProviderRuntimeState {
    fn new(off: Vec<String>, installed_chosen: Vec<String>) -> Self {
        Self {
            off: off.into_iter().collect(),
            installed_chosen: installed_chosen.into_iter().collect(),
            installed_fallback: HashSet::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, ProviderRuntimeState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ProviderRuntimeState>>, String> {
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

fn string_list(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "providerRuntimeState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        let off = string_list(input, "offProviders");
        let chosen = string_list(input, "installedCliProviders");
        instances()?.insert(instance, ProviderRuntimeState::new(off, chosen));
        return value_result(json!({ "instance": instance }));
    }
    if op == "providerRuntimeState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "providerRuntimeState.offHas" => {
            Value::Bool(state.off.contains(text_field(input, "provider")?))
        }
        "providerRuntimeState.offAdd" => {
            Value::Bool(state.off.insert(text_field(input, "provider")?.to_string()))
        }
        "providerRuntimeState.offDelete" => {
            Value::Bool(state.off.shift_remove(text_field(input, "provider")?))
        }
        "providerRuntimeState.offList" => {
            Value::Array(state.off.iter().cloned().map(Value::String).collect())
        }
        "providerRuntimeState.installedAny" => {
            let provider = text_field(input, "provider")?;
            Value::Bool(
                state.installed_chosen.contains(provider)
                    || state.installed_fallback.contains(provider),
            )
        }
        "providerRuntimeState.installedChosenHas" => {
            Value::Bool(state.installed_chosen.contains(text_field(input, "provider")?))
        }
        "providerRuntimeState.installedChosenAdd" => Value::Bool(
            state
                .installed_chosen
                .insert(text_field(input, "provider")?.to_string()),
        ),
        "providerRuntimeState.installedChosenDelete" => {
            Value::Bool(state.installed_chosen.remove(text_field(input, "provider")?))
        }
        "providerRuntimeState.installedFallbackHas" => {
            Value::Bool(state.installed_fallback.contains(text_field(input, "provider")?))
        }
        "providerRuntimeState.installedFallbackAdd" => Value::Bool(
            state
                .installed_fallback
                .insert(text_field(input, "provider")?.to_string()),
        ),
        "providerRuntimeState.installedFallbackDelete" => {
            Value::Bool(state.installed_fallback.remove(text_field(input, "provider")?))
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
