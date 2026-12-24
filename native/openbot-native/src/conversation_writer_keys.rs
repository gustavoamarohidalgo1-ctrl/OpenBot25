use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn is_turn_end(event_type: &str) -> bool {
    matches!(
        event_type,
        "turn.completed" | "turn.reconciled-after-restart" | "turn.interrupted-by-restart"
    )
}

fn cw_present(record: &Map<String, Value>, key: &str) -> bool {
    record.contains_key(key) && !record.get(key).is_none_or(Value::is_null)
}

fn cw_without_queue_positions(request: &Value) -> Result<Value, String> {
    let message = request.get("message").ok_or_else(invalid)?;
    string_result(&without_queue_positions(message)?.to_string())
}

fn without_queue_positions(message: &Value) -> Result<Value, String> {
    let message = message.as_object().cloned().ok_or_else(invalid)?;
    let has_delivery = cw_present(&message, "delivery");
    let has_exchange = cw_present(&message, "exchange");
    if !has_delivery && !has_exchange {
        return Ok(Value::Object(message));
    }
    let mut out = message.clone();
    if has_delivery
        && let Some(delivery) = out.get("delivery").and_then(Value::as_object).cloned() {
            let mut next = delivery.clone();
            next.insert("position".to_string(), Value::Null);
            out.insert("delivery".to_string(), Value::Object(next));
        }
    if has_exchange
        && let Some(exchange) = out.get("exchange").and_then(Value::as_object).cloned() {
            let mut next = exchange.clone();
            if let Some(Value::Array(items)) = exchange.get("deliveries").cloned() {
                let cleared: Vec<Value> = items
                    .iter()
                    .map(|item| match item.as_object() {
                        Some(record) => {
                            let mut entry = record.clone();
                            entry.insert("position".to_string(), Value::Null);
                            Value::Object(entry)
                        }
                        None => item.clone(),
                    })
                    .collect();
                next.insert("deliveries".to_string(), Value::Array(cleared));
            }
            out.insert("exchange".to_string(), Value::Object(next));
        }
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "withoutQueuePositions" => cw_without_queue_positions(&request),
        "isTurnEndEvent" => {
            let event_type = field_str(&request, "eventType").unwrap_or("");
            bool_result(is_turn_end(event_type))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_conversation_writer_keys_v1(input: *const c_char) -> *mut c_char {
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
    fn handles_conversation_writer_keys_ops() {
        let turn_end = run(json!({ "op": "isTurnEndEvent", "eventType": "turn.completed" })).expect("isTurnEndEvent");
        assert!(turn_end.get("value").is_some());
    }
}
