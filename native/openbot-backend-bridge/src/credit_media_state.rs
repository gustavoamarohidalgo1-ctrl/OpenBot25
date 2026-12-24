use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct ListedCache {
    at: f64,
    models: Option<Vec<(String, Value)>>,
    unavailable: Vec<Value>,
}

struct CreditMediaState {
    catalog: Option<ListedCache>,
    failed_jobs: HashMap<String, bool>,
}

impl CreditMediaState {
    fn new() -> Self {
        Self {
            catalog: None,
            failed_jobs: HashMap::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, CreditMediaState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, CreditMediaState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn number_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(invalid)
}

fn catalog_models(input: &Map<String, Value>) -> Result<Option<Vec<(String, Value)>>, String> {
    let value = input.get("models").ok_or_else(invalid)?;
    if value.is_null() {
        return Ok(None);
    }
    let items = value.as_array().ok_or_else(invalid)?;
    let mut models = Vec::with_capacity(items.len());
    for item in items {
        let pair = item.as_array().ok_or_else(invalid)?;
        if pair.len() != 2 {
            return Err(invalid());
        }
        let id = pair[0].as_str().ok_or_else(invalid)?.to_string();
        if !pair[1].is_object() {
            return Err(invalid());
        }
        models.push((id, pair[1].clone()));
    }
    Ok(Some(models))
}

fn catalog_unavailable(input: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let items = input
        .get("unavailable")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if items.iter().any(|item| !item.is_object()) {
        return Err(invalid());
    }
    Ok(items.clone())
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "creditMediaState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, CreditMediaState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "creditMediaState.drop" {
        let instance = input
            .get("instance")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "creditMediaState.catalogGet" => match &state.catalog {
            Some(cache) => {
                let models = match &cache.models {
                    Some(models) => Value::Array(
                        models
                            .iter()
                            .map(|(id, model)| {
                                Value::Array(vec![Value::String(id.clone()), model.clone()])
                            })
                            .collect(),
                    ),
                    None => Value::Null,
                };
                json!({
                    "at": cache.at,
                    "models": models,
                    "unavailable": cache.unavailable,
                })
            }
            None => Value::Null,
        },
        "creditMediaState.catalogSet" => {
            let at = number_field(input, "at")?;
            let models = catalog_models(input)?;
            let unavailable = catalog_unavailable(input)?;
            state.catalog = Some(ListedCache {
                at,
                models,
                unavailable,
            });
            Value::Null
        }
        "creditMediaState.failedAdd" => {
            let job_id = text_field(input, "jobId")?.to_string();
            state.failed_jobs.insert(job_id, true);
            Value::Null
        }
        "creditMediaState.failedHas" => {
            Value::Bool(state.failed_jobs.contains_key(text_field(input, "jobId")?))
        }
        "creditMediaState.failedDelete" => {
            state.failed_jobs.remove(text_field(input, "jobId")?);
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
