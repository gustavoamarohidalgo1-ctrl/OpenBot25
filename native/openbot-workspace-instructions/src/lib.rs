use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "daemonFileName" => {
            let value = field_str(&request, "value");
            let names = string_array(&request, "names")?;
            let found = value
                .and_then(|candidate| names.iter().find(|name| name.as_str() == candidate).cloned())
                .unwrap_or_else(|| "AGENTS.md".to_string());
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(found));
            Ok(Value::Object(result))
        }
        "promptTrim" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0 && value.fract() == 0.0)
                .ok_or_else(invalid)? as usize;
            let size = request.get("size").and_then(Value::as_f64).ok_or_else(invalid)?;
            let bytes = request.get("bytes").and_then(Value::as_f64).ok_or_else(invalid)?;
            let trimmed = js_trim(text);
            let truncated = utf16_len(trimmed) > limit || size > bytes;
            let sliced = slice_utf16(trimmed, limit)?;
            let mut out = Map::new();
            out.insert("text".to_string(), Value::String(sliced));
            out.insert("truncated".to_string(), Value::Bool(truncated));
            Ok(Value::Object(out))
        }
        "missingFilter" => {
            let names = string_array(&request, "names")?;
            let present = string_array(&request, "present")?;
            let filtered: Vec<Value> = names
                .into_iter()
                .filter(|name| present.iter().any(|candidate| candidate == name))
                .map(Value::String)
                .collect();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(filtered));
            Ok(Value::Object(result))
        }
        "daemonFailure" => {
            let mut out = Map::new();
            if field_bool(&request, "isRefused").unwrap_or(false) {
                let reason = match field_str(&request, "reason") {
                    Some("too-large" | "outside" | "changed") => {
                        field_str(&request, "reason").unwrap_or_default().to_string()
                    }
                    _ => "changed".to_string(),
                };
                out.insert("tag".to_string(), Value::String("refused".to_string()));
                out.insert("reason".to_string(), Value::String(reason));
            } else if field_bool(&request, "isFailed").unwrap_or(false) {
                let operation = if field_str(&request, "operation") == Some("write") {
                    "write"
                } else {
                    "read"
                };
                out.insert("tag".to_string(), Value::String("failed".to_string()));
                out.insert("operation".to_string(), Value::String(operation.to_string()));
                out.insert(
                    "message".to_string(),
                    Value::String(field_str(&request, "message").unwrap_or("").to_string()),
                );
            } else {
                out.insert("tag".to_string(), Value::String("other".to_string()));
                let method = field_str(&request, "method").unwrap_or("");
                out.insert(
                    "operation".to_string(),
                    Value::String(if method == "save" { "write" } else { "read" }.to_string()),
                );
            }
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workspace_instructions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workspace_instructions_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
