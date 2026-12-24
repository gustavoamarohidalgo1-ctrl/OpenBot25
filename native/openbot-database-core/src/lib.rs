use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn dc_op_reserve_sequence(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let stored = number("stored");
    let reserved_through = number("reservedThrough");
    let last_reserved = number("lastReserved");
    let base = if stored > reserved_through {
        stored
    } else {
        last_reserved
    };
    let next = base + 1.0;
    let needs_update = next > reserved_through;
    let through = if needs_update {
        next + number("blockSize") - 1.0
    } else {
        reserved_through
    };
    let mut out = Map::new();
    out.insert("next".to_string(), Value::from(next));
    out.insert("through".to_string(), Value::from(through));
    out.insert("needsUpdate".to_string(), Value::Bool(needs_update));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn dc_op_stored_sequence_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let found = record.get("rowFound") == Some(&Value::Bool(true));
    let seq = record.get("seqValue").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert(
        "sequence".to_string(),
        if found {
            Value::from(seq)
        } else {
            Value::from(0)
        },
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "storedSequenceDecision" => dc_op_stored_sequence_decision(&request),
        "reserveSequence" => dc_op_reserve_sequence(&request),
        "chunkRanges" => {
            let count = request.get("count").and_then(Value::as_u64).ok_or_else(invalid)?;
            let size = request.get("size").and_then(Value::as_u64).ok_or_else(invalid)?;
            if size == 0 {
                return Err(invalid());
            }
            let mut ranges: Vec<Value> = Vec::new();
            let mut offset = 0u64;
            while offset < count {
                let end = (offset + size).min(count);
                ranges.push(Value::Array(vec![Value::from(offset), Value::from(end)]));
                offset = end;
            }
            let mut result = Map::new();
            result.insert("ranges".to_string(), Value::Array(ranges));
            Ok(Value::Object(result))
        }
        "placeholders" => {
            let count = request.get("count").and_then(Value::as_u64).ok_or_else(invalid)?;
            let text = vec!["?"; count as usize].join(", ");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(text));
            Ok(Value::Object(result))
        }
        "threadAttachmentBounds" => {
            let thread_id = request
                .get("threadId")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let mut bounds = Map::new();
            bounds.insert("low".to_string(), Value::String(format!("{thread_id}:")));
            bounds.insert("high".to_string(), Value::String(format!("{thread_id};")));
            let mut result = Map::new();
            result.insert("bounds".to_string(), Value::Object(bounds));
            Ok(Value::Object(result))
        }
        "receiptRowValid" => {
            let is_record = request.get("isRecord").and_then(Value::as_bool).unwrap_or(false);
            let has_seq = request.get("hasSeq").and_then(Value::as_bool).unwrap_or(false);
            let has_result = request.get("hasResult").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(is_record && has_seq && has_result));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_database_core_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_database_core_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
