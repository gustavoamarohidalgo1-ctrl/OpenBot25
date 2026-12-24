use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn is_empty(request: &Value) -> Result<Value, String> {
    let contents = string_field(request, "contents")?;
    let empty = contents.chars().all(|ch| ch == '\0' || is_js_space(ch));
    let mut result = Map::new();
    result.insert("empty".to_string(), Value::Bool(empty));
    Ok(Value::Object(result))
}

fn without_bom(request: &Value) -> Result<Value, String> {
    let contents = string_field(request, "contents")?;
    let text = contents.strip_prefix('\u{feff}').unwrap_or(contents.as_str());
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text.to_string()));
    Ok(Value::Object(result))
}

fn held_error(request: &Value) -> Result<Value, String> {
    let is_win32 = bool_field(request, "isWin32")?;
    let code = string_field(request, "code")?;
    let held = is_win32 && matches!(code.as_str(), "EPERM" | "EACCES" | "EBUSY");
    let mut result = Map::new();
    result.insert("held".to_string(), Value::Bool(held));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "isEmpty" => is_empty(&request),
        "withoutBom" => without_bom(&request),
        "heldError" => held_error(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_stored_file_text_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_stored_file_text_next(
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
