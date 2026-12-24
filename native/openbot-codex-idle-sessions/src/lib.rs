use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

struct Entry {
    external_thread_id: String,
    idle_since: f64,
}

fn release_selection(request: &Value) -> Result<Value, String> {
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if !limit.is_finite() {
        return Err(invalid());
    }
    let raw = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut idle: Vec<Entry> = Vec::new();
    for item in raw {
        let external_thread_id = match item.get("externalThreadId") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let same_client = match item.get("sameClient") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(invalid()),
        };
        let idle_since = match item.get("idleSince") {
            Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
            _ => return Err(invalid()),
        };
        if !idle_since.is_finite() {
            return Err(invalid());
        }
        let releasing = match item.get("releasing") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(invalid()),
        };
        if same_client && idle_since > 0.0 && !releasing {
            idle.push(Entry {
                external_thread_id,
                idle_since,
            });
        }
    }
    idle.sort_by(|left, right| {
        left.idle_since
            .partial_cmp(&right.idle_since)
            .unwrap_or(Ordering::Equal)
    });
    let excess = idle.len() as f64 - limit;
    let count = if excess <= 0.0 {
        0
    } else {
        (excess as usize).min(idle.len())
    };
    let ids: Vec<Value> = idle[..count]
        .iter()
        .map(|entry| Value::String(entry.external_thread_id.clone()))
        .collect();
    let mut result = Map::new();
    result.insert("ids".to_string(), Value::Array(ids));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "releaseSelection" => release_selection(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_codex_idle_sessions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_codex_idle_sessions_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
