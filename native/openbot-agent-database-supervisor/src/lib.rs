use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn ads_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn ads_op_pump_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("guardBlocked") {
        "guardReturn"
    } else if flag("waitingToRetry") {
        "settleAllFailed"
    } else if !flag("hostReady") {
        "hostNotReady"
    } else if !flag("nextPresent") {
        "noNext"
    } else if flag("timedOut") {
        "timedOut"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    ads_value_result(Value::Object(out))
}

fn ads_op_abandon_start_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let next_failures = record
        .get("nextFailures")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let base_delay = record.get("baseDelayMs").and_then(Value::as_f64).unwrap_or(0.0);
    let max_delay = record.get("maxDelayMs").and_then(Value::as_f64).unwrap_or(0.0);
    let retry_after = if next_failures < 2.0 {
        0.0
    } else {
        (base_delay * 2f64.powf(next_failures - 2.0)).min(max_delay)
    };
    let mut out = Map::new();
    out.insert(
        "proceed".to_string(),
        Value::Bool(flag("generationMatches") && !flag("disposed")),
    );
    out.insert("retryAfterMs".to_string(), Value::from(retry_after));
    out.insert(
        "messageKind".to_string(),
        Value::String(if retry_after == 0.0 { "notStarted" } else { "unavailable" }.to_string()),
    );
    ads_value_result(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "abandonStartDecision" => ads_op_abandon_start_decision(&request),
        "pumpDecision" => ads_op_pump_decision(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_database_supervisor_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_database_supervisor_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
