use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn bool_list(request: &Value, field: &str) -> Result<Vec<bool>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<bool> = Vec::new();
            for item in items {
                match item {
                    Value::Bool(flag) => values.push(*flag),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn card_decision_op(request: &Value) -> Result<Value, String> {
    let has_target = required_bool(request, "hasTarget")?;
    let has_issue = required_bool(request, "hasIssue")?;
    let withdrawn = required_bool(request, "withdrawn")?;
    let action = if !has_target || !has_issue {
        "notFound"
    } else if withdrawn {
        "withdrawn"
    } else {
        "withdraw"
    };
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(result))
}

fn card_title_op(request: &Value) -> Result<Value, String> {
    let text = required_string(request, "text")?;
    let prefix = required_string(request, "prefix")?;
    let title = text.strip_prefix(&prefix).unwrap_or(&text).to_string();
    let mut result = Map::new();
    result.insert("title".to_string(), Value::String(title));
    Ok(Value::Object(result))
}

fn indexes_result(indexes: Vec<usize>) -> Value {
    let mut result = Map::new();
    result.insert(
        "indexes".to_string(),
        Value::Array(
            indexes
                .into_iter()
                .map(|index| Value::Number((index as i64).into()))
                .collect(),
        ),
    );
    Value::Object(result)
}

fn snapshot_hits_op(request: &Value) -> Result<Value, String> {
    let hits = bool_list(request, "hits")?;
    let indexes: Vec<usize> = hits
        .iter()
        .enumerate()
        .filter(|(_, hit)| **hit)
        .map(|(index, _)| index)
        .collect();
    Ok(indexes_result(indexes))
}

fn stored_hits_op(request: &Value) -> Result<Value, String> {
    let ids = string_list(request, "ids")?;
    let hits = bool_list(request, "hits")?;
    if ids.len() != hits.len() {
        return Err(invalid());
    }
    let mut selected: Vec<String> = string_list(request, "snapshotHitIds")?;
    let mut indexes: Vec<usize> = Vec::new();
    for (index, (id, hit)) in ids.iter().zip(hits.iter()).enumerate() {
        if selected.contains(id) || !hit {
            continue;
        }
        selected.push(id.clone());
        indexes.push(index);
    }
    Ok(indexes_result(indexes))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "cardDecision" => card_decision_op(&request),
        "cardTitle" => card_title_op(&request),
        "snapshotHits" => snapshot_hits_op(&request),
        "storedHits" => stored_hits_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_feedback_withdrawal_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_feedback_withdrawal_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
