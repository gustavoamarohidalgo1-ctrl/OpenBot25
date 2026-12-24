use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "workerDataValid" => {
            let ok = request.get("isRecord").and_then(Value::as_bool).unwrap_or(false)
                && request.get("databasePathIsString").and_then(Value::as_bool).unwrap_or(false)
                && request.get("hasCancelFlag").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(ok));
            Ok(Value::Object(result))
        }
        "pragmaSql" => {
            let busy = request.get("busyTimeoutMs").and_then(Value::as_i64).ok_or_else(invalid)?;
            let cache = request.get("cacheSizeKib").and_then(Value::as_i64).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert(
                "busySql".to_string(),
                Value::String(format!("PRAGMA busy_timeout = {busy}")),
            );
            result.insert(
                "cacheSql".to_string(),
                Value::String(format!("PRAGMA cache_size = {}", -cache.abs())),
            );
            Ok(Value::Object(result))
        }
        "failedMessage" => {
            let message = request.get("message").and_then(Value::as_str).unwrap_or("").to_string();
            let value = message;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(result))
        }
        "liveCheck" => {
            let flag = request.get("flag").and_then(Value::as_i64).ok_or_else(invalid)?;
            let running = request.get("runningId").and_then(Value::as_i64).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(flag == running));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_search_worker_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_conversation_search_worker_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
