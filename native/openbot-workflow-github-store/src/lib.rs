use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn required_number(row: &Map<String, Value>, key: &str) -> Result<f64, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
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

fn checked_string(
    row: &Map<String, Value>,
    key: &str,
    values: &[String],
) -> Result<String, String> {
    let text = required_string(row, key)?;
    if values.iter().any(|known| known == &text) {
        Ok(text)
    } else {
        Err("invalidRequest".to_string())
    }
}

fn item(row: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "repository".to_string(),
        Value::String(required_string(row, "repository")?),
    );
    let number = required_number(row, "number")?;
    out.insert(
        "number".to_string(),
        serde_json::Number::from_f64(number)
            .map(Value::Number)
            .ok_or_else(|| "invalidRequest".to_string())?,
    );
    let pull_request = required_number(row, "pull_request")?;
    out.insert(
        "pullRequest".to_string(),
        Value::Bool(pull_request == 1.0),
    );
    out.insert(
        "title".to_string(),
        Value::String(required_string(row, "title")?),
    );
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("objectId") {
        let keys = string_list(record, "keys")?;
        let mut out = Map::new();
        out.insert(
            "value".to_string(),
            if keys.is_empty() {
                Value::Null
            } else {
                Value::String(keys.join("\n"))
            },
        );
        return Ok(Value::Object(out));
    }
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("item") => {
            let mut out = Map::new();
            out.insert("item".to_string(), item(row)?);
            Ok(Value::Object(out))
        }
        Some("waiting") => {
            let mut out = Map::new();
            out.insert(
                "workflowId".to_string(),
                Value::String(required_string(row, "workflow_id")?),
            );
            out.insert(
                "nodeId".to_string(),
                Value::String(required_string(row, "node_id")?),
            );
            out.insert(
                "deliveryId".to_string(),
                Value::String(required_string(row, "delivery_id")?),
            );
            out.insert("item".to_string(), item(row)?);
            out.insert(
                "payload".to_string(),
                Value::String(required_string(row, "payload")?),
            );
            out.insert(
                "causedByBot".to_string(),
                Value::Bool(required_number(row, "caused_by_bot")? == 1.0),
            );
            Ok(Value::Object(out))
        }
        Some("delivery") => {
            let events = string_list(record, "events")?;
            let outcomes = string_list(record, "outcomes")?;
            let reasons = string_list(record, "reasons")?;
            let item_value = match row.get("number") {
                Some(Value::Null) => Value::Null,
                Some(Value::Number(_)) => item(row)?,
                _ => return Err("invalidRequest".to_string()),
            };
            let reason_value = match row.get("reason") {
                Some(Value::Null) => Value::Null,
                Some(Value::String(text)) if reasons.iter().any(|known| known == text) => {
                    Value::String(text.clone())
                }
                _ => return Err("invalidRequest".to_string()),
            };
            let mut out = Map::new();
            out.insert(
                "id".to_string(),
                Value::String(required_string(row, "delivery_id")?),
            );
            out.insert(
                "nodeId".to_string(),
                Value::String(required_string(row, "node_id")?),
            );
            out.insert(
                "event".to_string(),
                Value::String(checked_string(row, "event", &events)?),
            );
            out.insert("item".to_string(), item_value);
            out.insert(
                "receivedAt".to_string(),
                Value::String(required_string(row, "received_at")?),
            );
            out.insert(
                "outcome".to_string(),
                Value::String(checked_string(row, "outcome", &outcomes)?),
            );
            out.insert("reason".to_string(), reason_value);
            out.insert("runId".to_string(), optional_string(row, "run_id")?);
            Ok(Value::Object(out))
        }
        Some("action") => {
            let statuses = string_list(record, "statuses")?;
            let object_id = optional_string(row, "object_id")?;
            let object_keys: Vec<Value> = match &object_id {
                Value::String(text) if !text.is_empty() => {
                    text.split('\n').map(|part| Value::String(part.to_string())).collect()
                }
                _ => Vec::new(),
            };
            let number_value = match row.get("number") {
                Some(Value::Null) => Value::Null,
                Some(Value::Number(number)) => Value::Number(number.clone()),
                _ => return Err("invalidRequest".to_string()),
            };
            let mut out = Map::new();
            out.insert(
                "stepId".to_string(),
                Value::String(required_string(row, "step_id")?),
            );
            out.insert("number".to_string(), number_value);
            out.insert(
                "status".to_string(),
                Value::String(checked_string(row, "status", &statuses)?),
            );
            out.insert("objectKeys".to_string(), Value::Array(object_keys));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_github_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_github_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
