use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::sync::{LazyLock, Mutex, MutexGuard};

static LISTED_MODELS: LazyLock<Mutex<IndexMap<String, Value>>> = LazyLock::new(|| Mutex::new(IndexMap::new()));

fn models() -> Result<MutexGuard<'static, IndexMap<String, Value>>, String> {
    LISTED_MODELS.lock().map_err(|_| "internal".to_string())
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

fn number_field(input: &Map<String, Value>, key: &str) -> Result<i64, String> {
    input.get(key).and_then(Value::as_i64).ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "codexApiModels.get" => {
            let listing = text_field(input, "listing")?;
            let guard = models()?;
            guard.get(listing).cloned().unwrap_or(Value::Null)
        }
        "codexApiModels.put" => {
            let listing = text_field(input, "listing")?.to_string();
            let at = number_field(input, "at")?;
            let ttl = number_field(input, "ttlMs")?;
            let models_value = input.get("models").cloned().ok_or_else(invalid)?;
            if !models_value.is_array() {
                return Err(invalid());
            }
            let mut guard = models()?;
            guard.retain(|_, entry| {
                entry
                    .get("at")
                    .and_then(Value::as_i64)
                    .is_some_and(|entry_at| at - entry_at < ttl)
            });
            guard.insert(listing, json!({ "at": at, "models": models_value }));
            Value::Null
        }
        "codexApiModels.clear" => {
            models()?.clear();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
