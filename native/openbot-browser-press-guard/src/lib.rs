use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn params_result(params: Map<String, Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("params".to_string(), Value::Object(params));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "resolveParams" => {
            let backend_node_id = request.get("backendNodeId").ok_or_else(invalid)?.clone();
            let execution_context_id = request.get("executionContextId").ok_or_else(invalid)?.clone();
            let mut params = Map::new();
            params.insert("backendNodeId".to_string(), backend_node_id);
            params.insert("executionContextId".to_string(), execution_context_id);
            params_result(params)
        }
        "installParams" => {
            let object_id = field_str(&request, "objectId").ok_or_else(invalid)?;
            let function_declaration = field_str(&request, "functionDeclaration").ok_or_else(invalid)?;
            let mut params = Map::new();
            params.insert("objectId".to_string(), Value::String(object_id.to_string()));
            params.insert(
                "functionDeclaration".to_string(),
                Value::String(function_declaration.to_string()),
            );
            params.insert("returnByValue".to_string(), Value::Bool(false));
            params_result(params)
        }
        "releaseParams" => {
            let object_id = field_str(&request, "objectId").ok_or_else(invalid)?;
            let mut params = Map::new();
            params.insert("objectId".to_string(), Value::String(object_id.to_string()));
            params_result(params)
        }
        "stopParams" => {
            let object_id = field_str(&request, "objectId").ok_or_else(invalid)?;
            let mut params = Map::new();
            params.insert("objectId".to_string(), Value::String(object_id.to_string()));
            params.insert(
                "functionDeclaration".to_string(),
                Value::String("function() { return this.stop(); }".to_string()),
            );
            params.insert("returnByValue".to_string(), Value::Bool(true));
            params_result(params)
        }
        "guardObjectId" => {
            let has_exception = request.get("hasException").and_then(Value::as_bool).unwrap_or(false);
            let object_id = if has_exception {
                None
            } else {
                field_str(&request, "objectId").filter(|value| !value.is_empty())
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                object_id.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            Ok(Value::Object(result))
        }
        "stopMissed" => {
            let value = field_str(&request, "value").filter(|item| !item.is_empty());
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, |item| Value::String(item.to_string())),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_press_guard_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_press_guard_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
