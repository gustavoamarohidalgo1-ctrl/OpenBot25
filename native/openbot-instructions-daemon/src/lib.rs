use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn id_op_handle_line(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let line = record.get("line").and_then(Value::as_str).unwrap_or("");
    let ignore = || {
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String("ignore".to_string()));
        value_result(Value::Object(out))
    };
    if line.trim().is_empty() {
        return ignore();
    }
    let Ok(parsed) = serde_json::from_str::<Value>(line) else {
        return ignore();
    };
    let Some(info) = parsed.as_object() else {
        return ignore();
    };
    let Some(id) = info.get("id").and_then(Value::as_f64) else {
        return ignore();
    };
    let pending_ids: Vec<f64> = record
        .get("pendingIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    if !pending_ids.iter().any(|known| known == &id) {
        return ignore();
    }
    if let Some(error) = info.get("error").and_then(Value::as_object) {
        let mut out = Map::new();
        out.insert("action".to_string(), Value::String("reject".to_string()));
        out.insert("id".to_string(), Value::from(id));
        out.insert(
            "kind".to_string(),
            Value::String(
                error
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("transport")
                    .to_string(),
            ),
        );
        out.insert(
            "message".to_string(),
            Value::String(
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Instructions daemon call failed.")
                    .to_string(),
            ),
        );
        out.insert(
            "reason".to_string(),
            error
                .get("reason")
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null),
        );
        out.insert(
            "operation".to_string(),
            error
                .get("operation")
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null),
        );
        return value_result(Value::Object(out));
    }
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String("resolve".to_string()));
    out.insert("id".to_string(), Value::from(id));
    let result = match info.get("result") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => value.clone(),
    };
    out.insert("result".to_string(), result);
    value_result(Value::Object(out))
}

fn id_op_ensure_child_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let reuse = record.get("childAlive") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("reuse".to_string(), Value::Bool(reuse));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn id_op_write_error_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let present = record.get("errorPresent") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("handleError".to_string(), Value::Bool(present));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "writeErrorGuard" => id_op_write_error_guard(&request),
        "ensureChildGuard" => id_op_ensure_child_guard(&request),
        "handleLine" => id_op_handle_line(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_instructions_daemon_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_instructions_daemon_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
