use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_count(request: &Value, field: &str) -> Result<u64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn required_ms(request: &Value, field: &str) -> Result<f64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn stop_decision_op(request: &Value) -> Result<Value, String> {
    let activities = required_count(request, "activities")?;
    let tombstones = required_count(request, "tombstones")?;
    let elapsed_ms = required_ms(request, "elapsedMs")?;
    let rows_per_delete = required_count(request, "rowsPerDelete")?;
    let batch_ms = required_ms(request, "batchMs")?;
    let kind = if activities >= rows_per_delete || tombstones >= rows_per_delete {
        "rows"
    } else if elapsed_ms >= batch_ms {
        "time"
    } else {
        "continue"
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(result))
}

fn owner_before_op(request: &Value) -> Result<Value, String> {
    let owners = match request.get("owners") {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let owner_id = match request.get("ownerId") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let after = optional_string(request, "afterOwnerId")?;
    let result_owner: Option<String> = match owners.iter().position(|owner| *owner == owner_id) {
        Some(index) if index > 0 => Some(owners[index - 1].clone()),
        _ => after,
    };
    let mut result = Map::new();
    result.insert(
        "ownerId".to_string(),
        result_owner.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn final_next_op(request: &Value) -> Result<Value, String> {
    let scope = match request.get("scope") {
        Some(Value::String(text)) if text == "thread" || text == "channel" => text.clone(),
        _ => return Err(invalid()),
    };
    let owners_length = required_count(request, "ownersLength")?;
    let owners_per_batch = required_count(request, "ownersPerBatch")?;
    let last = optional_string(request, "lastOwnerId")?;
    let next: Value = if owners_length == owners_per_batch {
        match last {
            Some(last_id) => {
                let mut cursor = Map::new();
                cursor.insert("scope".to_string(), Value::String(scope));
                cursor.insert("afterOwnerId".to_string(), Value::String(last_id));
                Value::Object(cursor)
            }
            None => Value::Null,
        }
    } else if scope == "thread" {
        let mut cursor = Map::new();
        cursor.insert("scope".to_string(), Value::String("channel".to_string()));
        cursor.insert("afterOwnerId".to_string(), Value::Null);
        Value::Object(cursor)
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("next".to_string(), next);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "prunePlan" => {
            let cutoff = request.get("boundarySequence").cloned().unwrap_or(Value::Null);
            let rendered = serde_json::json!({ "cutoffSequence": cutoff });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "ownersSql" => {
            let scope = request.get("scope").and_then(Value::as_str).unwrap_or("");
            let has_after = request.get("hasAfter").and_then(Value::as_bool).unwrap_or(false);
            let (table, column) = if scope == "thread" {
                ("projection_threads", "thread_id")
            } else if scope == "channel" {
                ("projection_channels", "channel_id")
            } else {
                return Err("invalidRequest".to_string());
            };
            let sql = if has_after {
                format!("SELECT {column} FROM {table} WHERE {column} > ? ORDER BY {column} LIMIT ?")
            } else {
                format!("SELECT {column} FROM {table} ORDER BY {column} LIMIT ?")
            };
            let mut result = Map::new();
            result.insert("sql".to_string(), Value::String(sql));
            result.insert("column".to_string(), Value::String(column.to_string()));
            Ok(Value::Object(result))
        }
        "stopDecision" => stop_decision_op(&request),
        "ownerBefore" => owner_before_op(&request),
        "finalNext" => final_next_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_retention_pruner_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_retention_pruner_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
