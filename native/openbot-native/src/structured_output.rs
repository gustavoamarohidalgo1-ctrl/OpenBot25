use crate::js_text::{js_trim, js_trim_start};
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn unfence(response: &str) -> &str {
    let mut value = js_trim(response);
    if let Some(rest) = value.strip_prefix("```") {
        let after_json = rest.strip_prefix("json").unwrap_or(rest);
        value = js_trim_start(after_json);
    }
    if let Some(rest) = value.strip_suffix("```") {
        value = rest;
    }
    js_trim(value)
}

fn balanced_object(value: &str) -> Option<&str> {
    let bytes = value.as_bytes();
    let start = bytes.iter().position(|byte| *byte == b'{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for index in start..bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        if byte == b'"' {
            in_string = true;
        } else if byte == b'{' {
            depth += 1;
        } else if byte == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(&value[start..=index]);
            }
        }
    }
    None
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "extractJson" => {
            let response = field_str(&request, "response").ok_or_else(|| "invalidRequest".to_string())?;
            let unfenced = unfence(response);
            let candidate: &str = if unfenced.starts_with('{') {
                unfenced
            } else {
                balanced_object(unfenced).unwrap_or(unfenced)
            };
            let object = serde_json::from_str(candidate).ok().filter(Value::is_object);
            let mut result = Map::new();
            result.insert("value".to_string(), object.unwrap_or(Value::Null));
            Ok(Value::Object(result))
        }
        "balancedObject" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                balanced_object(text).map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_structured_output_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
