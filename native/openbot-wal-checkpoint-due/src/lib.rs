use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};


fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}


fn checkpoint_due(
    stopped: bool,
    requested: bool,
    commits: f64,
    per_checkpoint: f64,
    now: f64,
    last_request_at: Option<f64>,
) -> bool {
    if stopped || requested || commits < per_checkpoint {
        return false;
    }
    let gap = 1000.0 * per_checkpoint / 64.0;
    match last_request_at {
        None => true,
        Some(last) => now - last >= gap,
    }
}



fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}



fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "checkpointDue" => {
            let stopped = field_bool(&request, "stopped").ok_or_else(|| "invalidRequest".to_string())?;
            let requested = field_bool(&request, "requested").ok_or_else(|| "invalidRequest".to_string())?;
            let commits = field_number(&request, "commits").ok_or_else(|| "invalidRequest".to_string())?;
            let per_checkpoint = field_number(&request, "perCheckpoint").ok_or_else(|| "invalidRequest".to_string())?;
            let now = field_number(&request, "now").ok_or_else(|| "invalidRequest".to_string())?;
            let last = request.get("lastRequestAt").and_then(Value::as_f64);
            bool_result(checkpoint_due(stopped, requested, commits, per_checkpoint, now, last))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_wal_checkpoint_due_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_wal_checkpoint_due_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
