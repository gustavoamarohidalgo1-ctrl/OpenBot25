use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn within_edits(from: &str, to: &str, limit: usize) -> bool {
    let from_bytes = from.as_bytes();
    let to_bytes = to.as_bytes();
    if from_bytes.len().abs_diff(to_bytes.len()) > limit {
        return false;
    }
    let over = limit + 1;
    let mut previous: Vec<usize> = (0..=to_bytes.len()).collect();
    for row in 1..=from_bytes.len() {
        let mut current: Vec<usize> = vec![row];
        for column in 1..=to_bytes.len() {
            let change = if from_bytes[row - 1] == to_bytes[column - 1] { 0 } else { 1 };
            let deletion = previous.get(column).copied().unwrap_or(over) + 1;
            let insertion = current[column - 1] + 1;
            let substitution = previous[column - 1] + change;
            current.push(deletion.min(insertion).min(substitution));
        }
        if current.iter().copied().min().unwrap_or(over) > limit {
            return false;
        }
        previous = current;
    }
    previous.get(to_bytes.len()).copied().unwrap_or(over) <= limit
}

struct Candidate {
    id: String,
    name: String,
    generated: bool,
}

fn unknown_agent(request: &Value) -> Result<Value, String> {
    let id = match request.get("id") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let prefixed: Option<String> = match request.get("prefixed") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Option::Some(text.clone()),
        Some(_) => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let limit = usize::try_from(limit).map_err(|_| invalid())?;
    let raw_candidates = match request.get("candidates") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut candidates: Vec<Candidate> = Vec::with_capacity(raw_candidates.len());
    for item in raw_candidates {
        let Value::Object(record) = item else { return Err(invalid()) };
        let candidate_id = match record.get("id") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let candidate_name = match record.get("name") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let generated = match record.get("generated") {
            Some(Value::Bool(flag)) => *flag,
            _ => return Err(invalid()),
        };
        candidates.push(Candidate {
            id: candidate_id,
            name: candidate_name,
            generated,
        });
    }
    let matches: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| {
            candidate.generated
                && (prefixed.as_deref() == Option::Some(candidate.id.as_str())
                    || within_edits(&id, &candidate.id, limit))
        })
        .collect();
    let mut result = Map::new();
    match matches.as_slice() {
        [only] => {
            result.insert("kind".to_string(), Value::String("near".to_string()));
            result.insert("nearId".to_string(), Value::String(only.id.clone()));
            result.insert("name".to_string(), Value::String(only.name.clone()));
        }
        _ => {
            result.insert("kind".to_string(), Value::String("unknown".to_string()));
        }
    }
    Ok(Value::Object(result))
}

fn ua_op_within_edits(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let from: Vec<u16> = text_of("from").encode_utf16().collect();
    let to: Vec<u16> = text_of("to").encode_utf16().collect();
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0);
    let result_value = if (from.len() as i64 - to.len() as i64).abs() > limit {
        false
    } else {
        let over = limit + 1;
        let mut previous: Vec<i64> = (0..=to.len() as i64).collect();
        let mut exceeded = false;
        for row in 1..=from.len() {
            let mut current: Vec<i64> = vec![row as i64];
            for column in 1..=to.len() {
                let change = if from[row - 1] == to[column - 1] { 0 } else { 1 };
                let value = (previous[column] + 1).min(current[column - 1] + 1).min(previous[column - 1] + change);
                current.push(value);
            }
            if current.iter().copied().min().unwrap_or(over) > limit {
                exceeded = true;
                break;
            }
            previous = current;
        }
        !exceeded && previous[to.len()] <= limit
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(result_value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "withinEdits" => ua_op_within_edits(&request),
        "unknownAgent" => unknown_agent(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_unknown_agent_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_unknown_agent_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
