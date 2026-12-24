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

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Option::Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn api_key_base_url(request: &Value) -> Result<Value, String> {
    let variable_value = optional_string(request, "variableValue")?;
    let env_value = optional_string(request, "envValue")?;
    let fallback = required_string(request, "fallback")?;
    let chosen = [variable_value, env_value, Option::Some(fallback)]
        .into_iter()
        .flatten()
        .map(|value| value.trim_matches(is_js_space).to_string())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    let url = chosen.trim_end_matches('/').to_string();
    let mut result = Map::new();
    result.insert("url".to_string(), Value::String(url));
    Ok(Value::Object(result))
}

fn api_key_check_outcome(request: &Value) -> Result<Value, String> {
    let ok = match request.get("ok") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let status = match request.get("status") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let refused: Vec<i64> = match request.get("refused") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_i64() {
                    Some(value) => values.push(value),
                    None => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let kind = if ok {
        "pass"
    } else if refused.contains(&status) {
        "refused"
    } else {
        "fail"
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "apiKeyBaseUrl" => api_key_base_url(&request),
        "apiKeyCheckOutcome" => api_key_check_outcome(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_key_checks_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_key_checks_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
