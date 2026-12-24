use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn nullable_string(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(other) => Value::String(js_string(Some(other))),
    }
}

fn attempts_number(value: Option<&Value>) -> Result<f64, String> {
    match value {
        None => Err("invalidRequest".to_string()),
        Some(Value::Null) => Ok(0.0),
        Some(Value::Bool(flag)) => Ok(if *flag { 1.0 } else { 0.0 }),
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(0.0);
            }
            let parsed: f64 = trimmed.parse().map_err(|_| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        Some(Value::Array(_) | Value::Object(_)) => Err("invalidRequest".to_string()),
    }
}

fn attempts_value(value: Option<&Value>) -> Result<Value, String> {
    let number = attempts_number(value)?;
    if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_992.0 {
        return Ok(Value::Number(serde_json::Number::from(number as i64)));
    }
    serde_json::Number::from_f64(number)
        .map(Value::Number)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn row_of(record: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn destination(row: &Map<String, Value>, platforms: &[String]) -> Value {
    let platform = match row.get("platform") {
        Some(Value::String(text)) if platforms.iter().any(|known| known == text) => text.clone(),
        _ => "slack".to_string(),
    };
    let mut out = Map::new();
    out.insert(
        "connectionId".to_string(),
        Value::String(js_string(row.get("connection_id"))),
    );
    out.insert("platform".to_string(), Value::String(platform));
    out.insert(
        "connectionName".to_string(),
        Value::String(js_string(row.get("connection_name"))),
    );
    out.insert(
        "placeId".to_string(),
        Value::String(js_string(row.get("place_id"))),
    );
    out.insert(
        "placeName".to_string(),
        Value::String(js_string(row.get("place_name"))),
    );
    Value::Object(out)
}

fn delivery(
    row: &Map<String, Value>,
    platforms: &[String],
    statuses: &[String],
    reasons: &[String],
) -> Result<Value, String> {
    let status = match row.get("status") {
        Some(Value::String(text)) if statuses.iter().any(|known| known == text) => text.clone(),
        _ => "failed".to_string(),
    };
    let reason = match row.get("reason") {
        Some(Value::String(text)) if reasons.iter().any(|known| known == text) => {
            Value::String(text.clone())
        }
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert(
        "runId".to_string(),
        Value::String(js_string(row.get("run_id"))),
    );
    out.insert("status".to_string(), Value::String(status));
    out.insert("reason".to_string(), reason);
    out.insert(
        "attempts".to_string(),
        attempts_value(row.get("attempts"))?,
    );
    out.insert("destination".to_string(), destination(row, platforms));
    out.insert(
        "updatedAt".to_string(),
        Value::String(js_string(row.get("updated_at"))),
    );
    out.insert("sentAt".to_string(), nullable_string(row.get("sent_at")));
    Ok(Value::Object(out))
}

fn rrs_op_runs_without_delivery_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let has = record.get("hasDestinations") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("hasDestinations".to_string(), Value::Bool(has));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("runsWithoutDeliveryGuard") => return rrs_op_runs_without_delivery_guard(&request),
        _ => {}
    }
    let row = row_of(record)?;
    let platforms = string_list(record, "platforms")?;
    match record.get("op").and_then(Value::as_str) {
        Some("runsWithoutDeliveryGuard") => rrs_op_runs_without_delivery_guard(&request),
        Some("destination") => {
            let mut out = Map::new();
            out.insert("destination".to_string(), destination(row, &platforms));
            Ok(Value::Object(out))
        }
        Some("delivery") => {
            let statuses = string_list(record, "statuses")?;
            let reasons = string_list(record, "reasons")?;
            let mut out = Map::new();
            out.insert(
                "delivery".to_string(),
                delivery(row, &platforms, &statuses, &reasons)?,
            );
            Ok(Value::Object(out))
        }
        Some("pendingRun") => {
            let mut out = Map::new();
            out.insert(
                "runId".to_string(),
                Value::String(js_string(row.get("run_id"))),
            );
            out.insert(
                "routineId".to_string(),
                Value::String(js_string(row.get("routine_id"))),
            );
            out.insert(
                "agentId".to_string(),
                Value::String(js_string(row.get("agent_id"))),
            );
            out.insert(
                "routineName".to_string(),
                Value::String(js_string(row.get("routine_name"))),
            );
            out.insert(
                "deliveryId".to_string(),
                nullable_string(row.get("delivery_id")),
            );
            out.insert(
                "endedAt".to_string(),
                Value::String(js_string(row.get("run_updated_at"))),
            );
            out.insert("destination".to_string(), destination(row, &platforms));
            Ok(Value::Object(out))
        }
        Some("outgoing") => {
            let mut out = Map::new();
            out.insert(
                "runId".to_string(),
                Value::String(js_string(row.get("run_id"))),
            );
            out.insert(
                "agentId".to_string(),
                Value::String(js_string(row.get("agent_id"))),
            );
            out.insert("destination".to_string(), destination(row, &platforms));
            out.insert(
                "text".to_string(),
                Value::String(js_string(row.get("text"))),
            );
            out.insert(
                "attempts".to_string(),
                attempts_value(row.get("attempts"))?,
            );
            out.insert(
                "expiresAt".to_string(),
                Value::String(js_string(row.get("expires_at"))),
            );
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_result_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_result_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
