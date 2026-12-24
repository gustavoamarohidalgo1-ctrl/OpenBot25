use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, CatalogState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, CatalogState>>, String> {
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

fn models_of(input: &Map<String, Value>, key: &str) -> Result<Vec<Value>, String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)
}

fn model_provider(model: &Value) -> Option<&str> {
    model.get("provider").and_then(Value::as_str)
}

struct CatalogState {
    models: Vec<Value>,
    sources: IndexMap<String, Value>,
}

impl CatalogState {
    fn new() -> Self {
        Self {
            models: Vec::new(),
            sources: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "modelCatalog.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, CatalogState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "modelCatalog.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "modelCatalog.replaceModels" => {
            state.models = models_of(input, "models")?;
            Value::Null
        }
        "modelCatalog.list" => Value::Array(state.models.clone()),
        "modelCatalog.lists" => {
            let provider = text_field(input, "provider")?;
            let id = text_field(input, "id")?;
            Value::Bool(state.models.iter().any(|model| {
                model_provider(model) == Some(provider)
                    && model.get("id").and_then(Value::as_str) == Some(id)
            }))
        }
        "modelCatalog.modelsForProvider" => {
            let provider = text_field(input, "provider")?;
            Value::Array(
                state
                    .models
                    .iter()
                    .filter(|model| model_provider(model) == Some(provider))
                    .cloned()
                    .collect(),
            )
        }
        "modelCatalog.replaceProviderModels" => {
            let provider = text_field(input, "provider")?;
            let replacement = models_of(input, "models")?;
            let order = input
                .get("providerOrder")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut next_models = Vec::new();
            for entry in order {
                let id = entry.as_str().ok_or_else(invalid)?;
                if id == provider {
                    next_models.extend(replacement.iter().cloned());
                } else {
                    next_models.extend(
                        state
                            .models
                            .iter()
                            .filter(|model| model_provider(model) == Some(id))
                            .cloned(),
                    );
                }
            }
            state.models = next_models;
            Value::Null
        }
        "modelCatalog.sourceGet" => state
            .sources
            .get(text_field(input, "provider")?)
            .cloned()
            .unwrap_or(Value::Null),
        "modelCatalog.updateSource" => {
            let provider = text_field(input, "provider")?.to_string();
            let source = input.get("source").cloned().ok_or_else(invalid)?;
            let before = state
                .sources
                .get(&provider)
                .map(|value| serde_json::to_string(value).map_err(|_| invalid()))
                .transpose()?
                .unwrap_or_else(|| "null".to_string());
            if source.is_null() {
                state.sources.shift_remove(&provider);
            } else {
                state.sources.insert(provider, source.clone());
            }
            let after = serde_json::to_string(&source).map_err(|_| invalid())?;
            Value::Bool(before != after)
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
