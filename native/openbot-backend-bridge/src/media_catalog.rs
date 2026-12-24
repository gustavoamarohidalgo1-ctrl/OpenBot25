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

fn number_field(input: &Map<String, Value>, key: &str) -> Result<Value, String> {
    let value = input.get(key).ok_or_else(invalid)?;
    if value.is_number() {
        Ok(value.clone())
    } else {
        Err(invalid())
    }
}

struct PriceEntry {
    at: Value,
    ttl: Value,
    credits: Value,
}

impl PriceEntry {
    fn to_value(&self) -> Value {
        json!({ "at": self.at, "ttl": self.ttl, "credits": self.credits })
    }
}

struct CatalogState {
    prices: IndexMap<String, PriceEntry>,
}

impl CatalogState {
    fn new() -> Self {
        Self {
            prices: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "mediaCatalog.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, CatalogState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "mediaCatalog.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "mediaCatalog.priceGet" => state
            .prices
            .get(text_field(input, "key")?)
            .map_or(Value::Null, PriceEntry::to_value),
        "mediaCatalog.priceSet" => {
            let key = text_field(input, "key")?.to_string();
            let at = number_field(input, "at")?;
            let ttl = number_field(input, "ttl")?;
            let credits_value = input.get("credits").cloned().ok_or_else(invalid)?;
            if !(credits_value.is_number() || credits_value.is_null()) {
                return Err(invalid());
            }
            let limit = input.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            if state.prices.len() as u64 >= limit && !state.prices.is_empty() {
                state.prices.shift_remove_index(0);
            }
            state.prices.insert(
                key,
                PriceEntry {
                    at,
                    ttl,
                    credits: credits_value,
                },
            );
            Value::Null
        }
        "mediaCatalog.priceClear" => {
            state.prices.clear();
            Value::Null
        }
        "mediaCatalog.priceSize" => Value::from(state.prices.len()),
        _ => return Err(invalid()),
    };
    value_result(value)
}
