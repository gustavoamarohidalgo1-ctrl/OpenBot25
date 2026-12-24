use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const MASK: &str = "\u{2022}\u{2022}\u{2022}";

fn is_config_literal(value: &str) -> bool {
    ["true", "false", "null", "none"]
        .iter()
        .any(|literal| value.eq_ignore_ascii_case(literal))
}

fn mask_values(text: &str, values: &[String]) -> String {
    let mut result = text.to_string();
    for value in values {
        if value.encode_utf16().count() < 4 || is_config_literal(value) {
            continue;
        }
        result = result.replace(value.as_str(), MASK);
    }
    result
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn mr_op_secret_values(request: &Value) -> Result<Value, String> {
    let entries = request
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut seen: Vec<String> = Vec::new();
    for entry in &entries {
        let Some(record) = entry.as_object() else {
            continue;
        };
        for group in ["envValues", "headerValues", "urlValues"] {
            if let Some(items) = record.get(group).and_then(Value::as_array) {
                for item in items.iter().filter_map(Value::as_str) {
                    if item.chars().map(|character| character.len_utf16()).sum::<usize>() >= 4
                        && !seen.iter().any(|known| known == item)
                    {
                        seen.push(item.to_string());
                    }
                }
            }
        }
    }
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(seen.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    let raw_values = if op == "secretValues" {
        Vec::new()
    } else {
        request
            .get("values")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?
            .clone()
    };
    let mut values = Vec::with_capacity(raw_values.len());
    for item in raw_values {
        values.push(item.as_str().ok_or_else(|| "invalidRequest".to_string())?.to_string());
    }
    match op.as_str() {
        "secretValues" => mr_op_secret_values(&request),
        "maskValues" => {
            let text = request.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            string_result(mask_values(&text, &values))
        }
        "maskTexts" => {
            let raw_texts = request
                .get("texts")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut masked = Vec::with_capacity(raw_texts.len());
            for item in raw_texts {
                let text = item.as_str().ok_or_else(|| "invalidRequest".to_string())?;
                masked.push(Value::String(mask_values(text, &values)));
            }
            let mut result = Map::new();
            result.insert("values".to_string(), Value::Array(masked));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_mask_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_mask_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
