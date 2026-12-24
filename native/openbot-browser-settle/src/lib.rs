use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const AFTER_LOAD_MS: f64 = 500.0;
const EMPTY_WAIT_MS: f64 = 1_000.0;
const YOUNG_DOCUMENT_MS: f64 = 2_500.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn finite_field(parent: &Value, name: &str) -> Result<f64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn f64_value(value: f64) -> Result<Value, String> {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .ok_or_else(invalid)
}

fn empty_wait(request: &Value) -> Result<Value, String> {
    let now_ms = finite_field(request, "nowMs")?;
    let load_end_ms = finite_field(request, "loadEndMs")?;
    let complete = bool_field(request, "complete")?;
    let wait = if now_ms >= YOUNG_DOCUMENT_MS {
        0.0
    } else if load_end_ms > 0.0 {
        (AFTER_LOAD_MS - (now_ms - load_end_ms)).max(0.0)
    } else if complete {
        0.0
    } else {
        EMPTY_WAIT_MS
    };
    let mut result = Map::new();
    result.insert("emptyWaitMs".to_string(), f64_value(wait)?);
    Ok(Value::Object(result))
}

fn settle_limit(request: &Value) -> Result<Value, String> {
    let timeout_ms = finite_field(request, "timeoutMs")?;
    let limit = timeout_ms.floor().max(1.0);
    let mut result = Map::new();
    result.insert("limitMs".to_string(), f64_value(limit)?);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "emptyWaitMs" => empty_wait(&request),
        "settleLimit" => settle_limit(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_settle_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_settle_next(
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
