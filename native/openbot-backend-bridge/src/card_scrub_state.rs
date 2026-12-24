use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct CardScrubState {
    numbers: IndexSet<String>,
    document_values: IndexSet<String>,
    document_secret_shown: bool,
}

impl CardScrubState {
    fn new() -> Self {
        Self {
            numbers: IndexSet::new(),
            document_values: IndexSet::new(),
            document_secret_shown: false,
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, CardScrubState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, CardScrubState>>, String> {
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

fn is_ascii_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "cardScrubState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, CardScrubState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "cardScrubState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "cardScrubState.addCard" => {
            let number = text_field(input, "number")?;
            let security_code = text_field(input, "securityCode")?;
            let digits: String = number.chars().filter(|ch| ch.is_ascii_digit()).collect();
            if digits.len() >= 12 {
                state.numbers.insert(digits);
            }
            if (3..=4).contains(&security_code.len()) && is_ascii_digits(security_code) {
                state.document_values.insert(security_code.to_string());
            }
            Value::Null
        }
        "cardScrubState.addDocumentSecret" => {
            let shown = input
                .get("shown")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.document_secret_shown |= shown;
            let forms = input
                .get("forms")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            for item in forms {
                if let Some(form) = item.as_str()
                    && !form.is_empty()
                {
                    state.document_values.insert(form.to_string());
                }
            }
            Value::Null
        }
        "cardScrubState.endDocument" => {
            state.document_values.clear();
            state.document_secret_shown = false;
            Value::Null
        }
        "cardScrubState.documentSecretShown" => Value::Bool(state.document_secret_shown),
        "cardScrubState.active" => {
            Value::Bool(!state.numbers.is_empty() || !state.document_values.is_empty())
        }
        "cardScrubState.spec" => {
            let numbers: Vec<Value> = state
                .numbers
                .iter()
                .cloned()
                .map(Value::String)
                .collect();
            let document_values: Vec<Value> = state
                .document_values
                .iter()
                .map(|value| {
                    let kind = if is_ascii_digits(value) {
                        "digits"
                    } else if value.encode_utf16().count() < 4 {
                        "word"
                    } else {
                        "plain"
                    };
                    json!({ "value": value, "kind": kind })
                })
                .collect();
            json!({ "numbers": numbers, "documentValues": document_values })
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
