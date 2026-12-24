use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("compactStep") => {
            let result = record.get("result").and_then(Value::as_object).cloned().unwrap_or_default();
            let batch = record.get("batch").and_then(Value::as_object).cloned().unwrap_or_default();
            if batch.get("done").and_then(Value::as_bool) == Some(true) {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::Null);
                return Ok(Value::Object(out));
            }
            let add_count = |object: &Map<String, Value>, key: &str| -> i64 {
                object.get(key).and_then(Value::as_i64).unwrap_or(0)
            };
            let mut next = result.clone();
            let bump = |next: &mut Map<String, Value>, key: &str, amount: i64| {
                let current = next.get(key).and_then(Value::as_i64).unwrap_or(0);
                next.insert(key.to_string(), Value::from(current + amount));
            };
            bump(&mut next, "batches", 1);
            bump(&mut next, "events", add_count(&batch, "events"));
            bump(&mut next, "rewritten", add_count(&batch, "rewritten"));
            bump(&mut next, "deleted", add_count(&batch, "deleted"));
            bump(&mut next, "bytesBefore", add_count(&batch, "bytesBefore"));
            bump(&mut next, "bytesAfter", add_count(&batch, "bytesAfter"));
            if batch.get("completedThread").and_then(Value::as_bool) == Some(true) {
                bump(&mut next, "threads", 1);
            }
            if let Some(failed_thread) = batch.get("failedThread").and_then(Value::as_str)
                && !failed_thread.is_empty()
            {
                let mut failed_threads = next
                    .get("failedThreads")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let current = failed_threads
                    .get(failed_thread)
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                failed_threads.insert(failed_thread.to_string(), Value::from(current + 1));
                next.insert("failedThreads".to_string(), Value::Object(failed_threads));
            }
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(Value::Object(next).to_string()));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_event_compaction_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_event_compaction_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
