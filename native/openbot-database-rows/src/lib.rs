use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn value_field(parent: &Value, name: &str) -> Result<Value, String> {
    parent.get(name).cloned().ok_or_else(invalid)
}

fn kind_of(value: &Value) -> String {
    match value {
        Value::String(_) => "string".to_string(),
        Value::Number(_) => "number".to_string(),
        Value::Null => "null".to_string(),
        Value::Bool(_) => "boolean".to_string(),
        _ => "other".to_string(),
    }
}

fn finite_number(value: &Value) -> Result<f64, String> {
    match value {
        Value::Number(number) => {
            let parsed = number.as_f64().ok_or_else(invalid)?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn row_shape(request: &Value) -> Result<Value, String> {
    let has_record = match request.get("hasRecord") {
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid()),
    };
    let has_array = match request.get("hasArray") {
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid()),
    };
    let shape = if has_record {
        "record"
    } else if has_array {
        "array"
    } else {
        "other"
    };
    let mut result = Map::new();
    result.insert("shape".to_string(), Value::String(shape.to_string()));
    Ok(Value::Object(result))
}

fn column(request: &Value) -> Result<Value, String> {
    let row = request.get("row").ok_or_else(invalid)?;
    let key = string_field(request, "key")?;
    let value = row.get(&key).cloned().unwrap_or(Value::Null);
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind_of(&value)));
    if let Value::Number(_) = value {
        let number = finite_number(&value)?;
        result.insert(
            "number".to_string(),
            serde_json::Number::from_f64(number)
                .map(Value::Number)
                .ok_or_else(invalid)?,
        );
    }
    if let Value::String(text) = &value {
        result.insert("text".to_string(), Value::String(text.clone()));
    }
    Ok(Value::Object(result))
}

fn columns(request: &Value) -> Result<Value, String> {
    let row = request
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let columns = request
        .get("columns")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut fields = Map::new();
    for (output, key) in columns {
        let source = key.as_str().ok_or_else(invalid)?;
        let item = row.get(source).ok_or_else(invalid)?;
        let value = match item {
            Value::Null | Value::String(_) => item.clone(),
            Value::Number(_) => Value::Number(
                serde_json::Number::from_f64(finite_number(item)?).ok_or_else(invalid)?,
            ),
            _ => return Err(invalid()),
        };
        fields.insert(output.clone(), value);
    }
    Ok(serde_json::json!({"values": fields}))
}

fn invalid_column(column: &str) -> Value {
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(false));
    result.insert("column".to_string(), Value::String(column.to_string()));
    Value::Object(result)
}

fn event_row(request: &Value) -> Result<Value, String> {
    let row = request.get("row").ok_or_else(invalid)?;
    let sequence = match row.get("sequence") {
        Some(value @ Value::Number(_)) => finite_number(value)?,
        _ => return Ok(invalid_column("sequence")),
    };
    let event_type = match row.get("event_type") {
        Some(Value::String(text)) => text.clone(),
        _ => return Ok(invalid_column("event_type")),
    };
    let occurred_at = match row.get("occurred_at") {
        Some(Value::String(text)) => text.clone(),
        _ => return Ok(invalid_column("occurred_at")),
    };
    let payload_json = match row.get("payload_json") {
        Some(Value::String(text)) => text.clone(),
        _ => return Ok(invalid_column("payload_json")),
    };
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(true));
    result.insert(
        "sequence".to_string(),
        serde_json::Number::from_f64(sequence)
            .map(Value::Number)
            .ok_or_else(invalid)?,
    );
    result.insert("eventType".to_string(), Value::String(event_type));
    result.insert("occurredAt".to_string(), Value::String(occurred_at));
    result.insert("payloadJson".to_string(), Value::String(payload_json));
    Ok(Value::Object(result))
}

fn thread_row(request: &Value) -> Result<Value, String> {
    let row = request.get("row").ok_or_else(invalid)?;
    let active = match row.get("active_turn_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Ok(invalid_column("active_turn_id")),
    };
    let last = match row.get("last_event_sequence") {
        Some(value @ Value::Number(_)) => finite_number(value)?,
        _ => return Ok(invalid_column("last_event_sequence")),
    };
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(true));
    result.insert(
        "activeTurnId".to_string(),
        active.map(Value::String).unwrap_or(Value::Null),
    );
    result.insert(
        "lastEventSequence".to_string(),
        serde_json::Number::from_f64(last)
            .map(Value::Number)
            .ok_or_else(invalid)?,
    );
    Ok(Value::Object(result))
}

fn agent_row(request: &Value) -> Result<Value, String> {
    let row = request.get("row").ok_or_else(invalid)?;
    let agent_id = match row.get("agent_id") {
        Some(Value::String(text)) => text.clone(),
        _ => return Ok(invalid_column("agent_id")),
    };
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(true));
    result.insert("agentId".to_string(), Value::String(agent_id));
    Ok(Value::Object(result))
}

fn placeholders(request: &Value) -> Result<Value, String> {
    let count = match request.get("count") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if !count.is_finite() || count.fract() != 0.0 || count < 0.0 {
        return Err(invalid());
    }
    let text = vec!["?"; count as usize].join(", ");
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn error_code(request: &Value) -> Result<Value, String> {
    let value = value_field(request, "value")?;
    let code = match &value {
        Value::Object(record) => match record.get("code") {
            Some(Value::String(text)) => Some(text.clone()),
            _ => None,
        },
        _ => None,
    };
    let mut result = Map::new();
    result.insert(
        "code".to_string(),
        code.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "rowShape" => row_shape(&request),
        "column" => column(&request),
        "columns" => columns(&request),
        "eventRow" => event_row(&request),
        "threadRow" => thread_row(&request),
        "agentRow" => agent_row(&request),
        "placeholders" => placeholders(&request),
        "errorCode" => error_code(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_database_rows_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_database_rows_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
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
