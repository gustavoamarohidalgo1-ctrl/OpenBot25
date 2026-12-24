use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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
pub unsafe extern "C" fn openbot_native_agent_database_supervisor_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn evaluates_supervisor_decisions() {
        let res = run(json!({ "op": "unknown_test_op" }));
        assert!(res.is_err());
    }
}
