use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, EchoState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, EchoState>>, String> {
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

fn classify(message: &str, op: &str) -> Result<Value, String> {
    openbot_provider_diagnostics::run(json!({
        "op": op,
        "message": message,
    }))
}

struct EchoState {
    open: bool,
    depth: i64,
    method: Option<String>,
    error: Option<String>,
}

impl EchoState {
    fn new() -> Self {
        Self {
            open: false,
            depth: 0,
            method: None,
            error: None,
        }
    }

    fn feed(&mut self, record: &str) -> Result<Value, String> {
        let value = openbot_provider_diagnostics::run(json!({
            "op": "echoFeed",
            "record": record,
            "open": self.open,
            "depth": self.depth,
            "method": self.method,
            "error": self.error,
        }))?;
        self.open = value.get("open").and_then(Value::as_bool).ok_or_else(invalid)?;
        self.depth = value.get("depth").and_then(Value::as_i64).ok_or_else(invalid)?;
        self.method = value.get("method").and_then(Value::as_str).map(str::to_string);
        self.error = value.get("error").and_then(Value::as_str).map(str::to_string);
        Ok(value)
    }
}

fn echo(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let record = text_field(input, "record")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    value_result(state.feed(record)?)
}

fn gemini_license_refused(input: &Map<String, Value>) -> Result<Value, String> {
    let message = text_field(input, "message")?;
    let license_text = text_field(input, "licenseText")?;
    let classification = classify(message, "classify2")?;
    let refused = classification.get("geminiLicenseRefused").and_then(Value::as_bool) == Some(true);
    let localized = message.starts_with(license_text.trim_end());
    value_result(Value::Bool(refused || localized))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "providerDiagnostics.classify" => {
            let message = text_field(input, "message")?;
            value_result(classify(message, "classify")?)
        }
        "providerDiagnostics.classify2" => {
            let message = text_field(input, "message")?;
            value_result(classify(message, "classify2")?)
        }
        "providerDiagnostics.resetDelay" => {
            let message = text_field(input, "message")?;
            let now_ms = input.get("nowMs").and_then(Value::as_i64).ok_or_else(invalid)?;
            let result = openbot_provider_diagnostics::run(json!({
                "op": "resetDelay",
                "message": message,
                "nowMs": now_ms,
            }))?;
            value_result(result.get("delayMs").cloned().unwrap_or(Value::Null))
        }
        "providerDiagnostics.geminiLicenseRefused" => gemini_license_refused(input),
        "providerDiagnostics.createEcho" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, EchoState::new());
            value_result(json!({ "instance": instance }))
        }
        "providerDiagnostics.echo" => echo(&request),
        "providerDiagnostics.drop" => {
            let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
            instances()?.remove(&instance);
            value_result(Value::Null)
        }
        _ => Err(invalid()),
    }
}
