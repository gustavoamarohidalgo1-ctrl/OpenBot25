use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, AccountsState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, AccountsState>>, String> {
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

struct AccountsState {
    removing: IndexMap<String, bool>,
    added: IndexMap<String, bool>,
    code_sign_ins: IndexMap<String, bool>,
    code_results: IndexMap<String, Value>,
    states: IndexMap<String, Value>,
    usage: IndexMap<String, Value>,
    models: IndexMap<String, Value>,
    models_revision: i64,
}

impl AccountsState {
    fn new() -> Self {
        Self {
            removing: IndexMap::new(),
            added: IndexMap::new(),
            code_sign_ins: IndexMap::new(),
            code_results: IndexMap::new(),
            states: IndexMap::new(),
            usage: IndexMap::new(),
            models: IndexMap::new(),
            models_revision: 0,
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "providerAccounts.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, AccountsState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "providerAccounts.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "providerAccounts.removingHas" => Value::Bool(
            state.removing.contains_key(text_field(input, "key")?),
        ),
        "providerAccounts.removingAdd" => {
            state.removing.insert(text_field(input, "key")?.to_string(), true);
            Value::Null
        }
        "providerAccounts.removingDelete" => {
            state.removing.shift_remove(text_field(input, "key")?);
            Value::Null
        }
        "providerAccounts.addedHas" => {
            Value::Bool(state.added.contains_key(text_field(input, "accountId")?))
        }
        "providerAccounts.addedAdd" => {
            state
                .added
                .insert(text_field(input, "accountId")?.to_string(), true);
            Value::Null
        }
        "providerAccounts.addedDelete" => {
            state.added.shift_remove(text_field(input, "accountId")?);
            Value::Null
        }
        "providerAccounts.codeSignInHas" => {
            Value::Bool(state.code_sign_ins.contains_key(text_field(input, "accountId")?))
        }
        "providerAccounts.codeSignInAdd" => {
            state
                .code_sign_ins
                .insert(text_field(input, "accountId")?.to_string(), true);
            Value::Null
        }
        "providerAccounts.codeSignInDelete" => {
            state
                .code_sign_ins
                .shift_remove(text_field(input, "accountId")?);
            Value::Null
        }
        "providerAccounts.codeResultGet" => state
            .code_results
            .get(text_field(input, "accountId")?)
            .cloned()
            .unwrap_or(Value::Null),
        "providerAccounts.codeResultSet" => {
            let account_id = text_field(input, "accountId")?.to_string();
            let result = input.get("value").cloned().ok_or_else(invalid)?;
            if !result.is_object() {
                return Err(invalid());
            }
            state.code_results.insert(account_id, result);
            Value::Null
        }
        "providerAccounts.codeResultDelete" => {
            state
                .code_results
                .shift_remove(text_field(input, "accountId")?);
            Value::Null
        }
        "providerAccounts.stateGet" => state
            .states
            .get(text_field(input, "accountId")?)
            .cloned()
            .unwrap_or(Value::Null),
        "providerAccounts.stateHas" => Value::Bool(
            state.states.contains_key(text_field(input, "accountId")?),
        ),
        "providerAccounts.stateSet" => {
            let account_id = text_field(input, "accountId")?.to_string();
            let state_value = input.get("state").cloned().ok_or_else(invalid)?;
            if !state_value.is_object() {
                return Err(invalid());
            }
            state.states.insert(account_id, state_value);
            Value::Null
        }
        "providerAccounts.stateDelete" => {
            state.states.shift_remove(text_field(input, "accountId")?);
            Value::Null
        }
        "providerAccounts.usageGet" => state
            .usage
            .get(text_field(input, "accountId")?)
            .cloned()
            .unwrap_or(Value::Null),
        "providerAccounts.usageSet" => {
            let account_id = text_field(input, "accountId")?.to_string();
            let value = input.get("value").cloned().ok_or_else(invalid)?;
            if !value.is_object() {
                return Err(invalid());
            }
            state.usage.insert(account_id, value);
            Value::Null
        }
        "providerAccounts.usageDelete" => {
            state.usage.shift_remove(text_field(input, "accountId")?);
            Value::Null
        }
        "providerAccounts.modelsGet" => state
            .models
            .get(text_field(input, "accountId")?)
            .cloned()
            .unwrap_or(Value::Null),
        "providerAccounts.modelsSet" => {
            let account_id = text_field(input, "accountId")?.to_string();
            let models = input.get("models").cloned().ok_or_else(invalid)?;
            if !models.is_array() {
                return Err(invalid());
            }
            let changed = state.models.get(&account_id) != Some(&models);
            if changed {
                state.models_revision += 1;
            }
            state.models.insert(account_id, models);
            Value::Bool(changed)
        }
        "providerAccounts.modelsDelete" => {
            let existed = state
                .models
                .shift_remove(text_field(input, "accountId")?)
                .is_some();
            if existed {
                state.models_revision += 1;
            }
            Value::Bool(existed)
        }
        "providerAccounts.modelsRevisionGet" => Value::from(state.models_revision),
        _ => return Err(invalid()),
    };
    value_result(value)
}
