use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const READ_INTERVAL_MS: f64 = 240_000.0;
const RETRY_MAX_MS: f64 = 3_600_000.0;
const RETRY_MS: f64 = 300_000.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn number_field(request: &Value, name: &str) -> Result<f64, String> {
    match request.get(name) {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn integer_field(request: &Value, name: &str, minimum: f64) -> Result<f64, String> {
    let value = number_field(request, name)?;
    if value.fract() != 0.0 || value < minimum {
        return Err(invalid());
    }
    Ok(value)
}

fn optional_bool_field(request: &Value, name: &str) -> Result<Option<bool>, String> {
    match request.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(invalid()),
    }
}

fn f64_value(value: f64) -> Result<Value, String> {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .ok_or_else(invalid)
}

fn due(request: &Value) -> Result<Value, String> {
    let now_ms = number_field(request, "nowMs")?;
    let next_read_at = number_field(request, "nextReadAt")?;
    let failures = integer_field(request, "failures", 0.0)?;
    let stale = optional_bool_field(request, "stale")?;
    let due = now_ms >= next_read_at || (failures == 0.0 && stale == Some(true));
    let mut result = Map::new();
    result.insert("due".to_string(), Value::Bool(due));
    Ok(Value::Object(result))
}

fn retry_delay(request: &Value) -> Result<Value, String> {
    let failures = integer_field(request, "failures", 1.0)?;
    let delay_ms = (RETRY_MS * 2_f64.powf(failures - 1.0)).min(RETRY_MAX_MS);
    let mut result = Map::new();
    result.insert("delayMs".to_string(), f64_value(delay_ms)?);
    Ok(Value::Object(result))
}

fn success_state(request: &Value) -> Result<Value, String> {
    let started_at = number_field(request, "startedAtMs")?;
    let now_ms = number_field(request, "nowMs")?;
    let mut result = Map::new();
    result.insert("failures".to_string(), Value::from(0));
    result.insert("readAt".to_string(), f64_value(started_at)?);
    result.insert("nextReadAt".to_string(), f64_value(now_ms + READ_INTERVAL_MS)?);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "due" => due(&request),
        "retryDelay" => retry_delay(&request),
        "successState" => success_state(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_usage_read_gate_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_usage_read_gate_next(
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
