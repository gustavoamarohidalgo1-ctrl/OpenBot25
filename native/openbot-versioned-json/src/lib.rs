use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn path_result(path: String) -> Value {
    let mut result = Map::new();
    result.insert("path".to_string(), Value::String(path));
    Value::Object(result)
}

fn fallback_path(request: &Value) -> Result<Value, String> {
    let path = required_string(request, "path")?;
    let version = match request.get("version") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    Ok(path_result(format!("{path}.v{version}")))
}

fn last_good_path(request: &Value) -> Result<Value, String> {
    let path = required_string(request, "path")?;
    Ok(path_result(format!("{path}.last-good")))
}

fn parse_json(request: &Value) -> Result<Value, String> {
    let contents = required_string(request, "contents")?;
    let without_nuls: String = contents.chars().filter(|ch| *ch != '\0').collect();
    let mut result = Map::new();
    if without_nuls.trim().is_empty() {
        result.insert("kind".to_string(), Value::String("fail".to_string()));
        return Ok(Value::Object(result));
    }
    let stripped = contents.strip_prefix('\u{feff}').unwrap_or(contents.as_str());
    match serde_json::from_str::<Value>(stripped) {
        Ok(value) => {
            result.insert("kind".to_string(), Value::String("ok".to_string()));
            result.insert("value".to_string(), value);
        }
        Err(_) => {
            result.insert("kind".to_string(), Value::String("fail".to_string()));
        }
    }
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "fallbackPath" => fallback_path(&request),
        "lastGoodPath" => last_good_path(&request),
        "parseJson" => parse_json(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_versioned_json_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_versioned_json_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
