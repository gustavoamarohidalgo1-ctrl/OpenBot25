use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn file_change_paths(item: &Value) -> Value {
    let Some(map) = item.as_object() else {
        return Value::Array(Vec::new());
    };
    if map.get("type").and_then(Value::as_str) != Some("fileChange")
        || map.get("status").and_then(Value::as_str) != Some("completed")
    {
        return Value::Array(Vec::new());
    }
    let mut paths: Vec<Value> = Vec::new();
    if let Some(changes) = map.get("changes").and_then(Value::as_array) {
        for change in changes {
            if let Some(path) = change.as_object().and_then(|entry| entry.get("path")).and_then(Value::as_str)
                && !path.is_empty()
            {
                paths.push(Value::String(path.to_string()));
            }
        }
    }
    Value::Array(paths)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "fileChangePaths" => {
            let item = request.get("item").ok_or_else(|| "invalidRequest".to_string())?;
            value_result(file_change_paths(item))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_file_history_paths_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_file_history_paths_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
