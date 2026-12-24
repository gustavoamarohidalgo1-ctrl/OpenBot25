use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn is_connect_failure(code: &str, syscall: &str) -> bool {
    code == "UND_ERR_CONNECT_TIMEOUT" || code == "EAI_AGAIN" || syscall == "connect"
}

fn node_not_connected(node: &Value, depth: usize) -> bool {
    if depth >= 4 {
        return false;
    }
    let Some(map) = node.as_object() else {
        return false;
    };
    let code = map.get("code").and_then(Value::as_str).unwrap_or("");
    let syscall = map.get("syscall").and_then(Value::as_str).unwrap_or("");
    if is_connect_failure(code, syscall) {
        return true;
    }
    if map.get("aggregate").and_then(Value::as_bool) == Some(true)
        && let Some(errors) = map.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
        && errors.iter().all(chain_not_connected)
    {
        return true;
    }
    false
}

fn chain_not_connected(node: &Value) -> bool {
    let mut current = node;
    let mut depth = 0usize;
    loop {
        if depth >= 4 {
            return false;
        }
        let Some(map) = current.as_object() else {
            return false;
        };
        if node_not_connected(current, depth) {
            return true;
        }
        match map.get("cause") {
            Some(next) => {
                current = next;
                depth += 1;
            }
            None => return false,
        }
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "notConnected" => {
            let tree = request.get("tree").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(chain_not_connected(tree))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_not_connected_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_not_connected_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
