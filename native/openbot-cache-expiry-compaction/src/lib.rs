use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const FIRE_AT_TTL_SHARE: f64 = 0.9;
const LATE_LIMIT_MS: f64 = 60_000.0;
const MIN_TOKENS: f64 = 100_000.0;
const MIN_TTL_MS: f64 = 3_600_000.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_field(request: &Value, name: &str) -> Result<bool, String> {
    match request.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn number_field(request: &Value, name: &str) -> Result<f64, String> {
    match request.get(name) {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn optional_number_field(request: &Value, name: &str) -> Result<Option<f64>, String> {
    match request.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number.as_f64().map(Some).ok_or_else(invalid),
        Some(_) => Err(invalid()),
    }
}

fn idle_delay(request: &Value) -> Result<Value, String> {
    let enabled = bool_field(request, "enabled")?;
    let ttl_ms = optional_number_field(request, "ttlMs")?;
    let delay_override = optional_number_field(request, "delayOverride")?;
    let arm = enabled && ttl_ms.is_some_and(|ttl| ttl >= MIN_TTL_MS);
    let delay_ms = if !arm {
        0.0
    } else {
        match delay_override {
            Some(delay) => delay,
            None => (ttl_ms.unwrap_or(0.0) * FIRE_AT_TTL_SHARE).round(),
        }
    };
    let mut result = Map::new();
    result.insert("arm".to_string(), Value::Bool(arm));
    result.insert(
        "delayMs".to_string(),
        serde_json::Number::from_f64(delay_ms)
            .map(Value::Number)
            .ok_or_else(invalid)?,
    );
    Ok(Value::Object(result))
}

fn fire_gate(request: &Value) -> Result<Value, String> {
    let enabled = bool_field(request, "enabled")?;
    let now_ms = number_field(request, "nowMs")?;
    let due_at_ms = number_field(request, "dueAtMs")?;
    let used_tokens = optional_number_field(request, "usedTokens")?;
    let fire = enabled && now_ms - due_at_ms <= LATE_LIMIT_MS && used_tokens.unwrap_or(0.0) >= MIN_TOKENS;
    let mut result = Map::new();
    result.insert("fire".to_string(), Value::Bool(fire));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "idleDelay" => idle_delay(&request),
        "fireGate" => fire_gate(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_cache_expiry_compaction_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_cache_expiry_compaction_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
