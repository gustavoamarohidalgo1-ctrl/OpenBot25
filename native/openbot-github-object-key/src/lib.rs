use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}



fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "objectKey" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let result = match kind {
                "comment" | "review" => {
                    let id = field_number(&request, "id").ok_or_else(|| "invalidRequest".to_string())?;
                    format!("{kind}:{}", id as i64)
                }
                "issue" => {
                    let number = field_number(&request, "number").ok_or_else(|| "invalidRequest".to_string())?;
                    format!("issue:{}", number as i64)
                }
                "label" => {
                    let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
                    format!("label:{}", name.to_lowercase())
                }
                "assignee" | "reviewer" => {
                    let login = field_str(&request, "login").ok_or_else(|| "invalidRequest".to_string())?;
                    format!("{kind}:{}", login.to_lowercase())
                }
                "close" | "reopen" => kind.to_string(),
                _ => return Err("invalidRequest".to_string()),
            };
            string_result(result)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_github_object_key_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_github_object_key_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
