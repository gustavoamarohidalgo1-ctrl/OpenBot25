use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn updated_at(item: &Value) -> String {
    item.get("updatedAt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn build_queue(waits: &[Value], candidates: &[Value], limit: f64) -> Value {
    let cap = limit.max(0.0) as usize;
    let mut sorted_waits: Vec<Value> = waits.to_vec();
    sorted_waits.sort_by_key(|item| std::cmp::Reverse(updated_at(item)));
    let mut out: Vec<Value> = Vec::new();
    let mut thread_count = 0usize;
    for candidate in candidates {
        if sorted_waits.len() + thread_count >= cap {
            break;
        }
        let unread = candidate
            .as_object()
            .and_then(|record| record.get("unread"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if unread
            && let Some(item) = candidate.as_object().and_then(|record| record.get("item"))
        {
            out.push(item.clone());
            thread_count += 1;
        }
    }
    let mut combined = sorted_waits;
    combined.extend(out);
    combined.truncate(cap);
    Value::Array(combined)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "buildAttentionQueueAll" => {
            let waits = request
                .get("waits")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let candidates = request
                .get("candidates")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(build_queue(waits, candidates, limit))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_attention_queue_build_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_attention_queue_build_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
