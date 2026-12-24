use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_i64(request: &Value, field: &str) -> Result<i64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn buffer_chunk(request: &Value) -> Result<Value, String> {
    let chunk_length = required_i64(request, "chunkLength")?;
    let size = required_i64(request, "size")?;
    let max_buffer = required_i64(request, "maxBuffer")?;
    let room = max_buffer - size;
    let mut result = Map::new();
    if chunk_length > room {
        result.insert("kind".to_string(), Value::String("truncate".to_string()));
        result.insert("take".to_string(), Value::Number(room.max(0).into()));
        result.insert("newSize".to_string(), Value::Number(max_buffer.into()));
    } else {
        result.insert("kind".to_string(), Value::String("accept".to_string()));
        result.insert("newSize".to_string(), Value::Number((size + chunk_length).into()));
    }
    Ok(Value::Object(result))
}

fn process_finish(request: &Value) -> Result<Value, String> {
    let has_buffer_failure = required_bool(request, "hasBufferFailure")?;
    let code: Option<i64> = match request.get("code") {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => Option::Some(number.as_i64().ok_or_else(invalid)?),
        Some(_) => return Err(invalid()),
    };
    let signal: Option<String> = match request.get("signal") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Option::Some(text.clone()),
        Some(_) => return Err(invalid()),
    };
    let kind = if has_buffer_failure {
        "buffer"
    } else if code == Some(0) && signal.is_none() {
        "succeed"
    } else {
        "fail"
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "bufferChunk" => buffer_chunk(&request),
        "processFinish" => process_finish(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_process_output_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_process_output_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
