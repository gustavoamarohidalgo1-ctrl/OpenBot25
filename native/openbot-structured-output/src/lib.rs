use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn js_trim(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    &text[start..end]
}

fn unfence(response: &str) -> &str {
    let mut value = js_trim(response);
    if let Some(rest) = value.strip_prefix("```") {
        let after_json = rest.strip_prefix("json").unwrap_or(rest);
        let bytes = after_json.as_bytes();
        let mut start = 0;
        while start < bytes.len() && is_space(bytes[start]) {
            start += 1;
        }
        value = &after_json[start..];
    }
    if value.ends_with("```") {
        let mut end = value.len() - 3;
        let bytes = value.as_bytes();
        while end > 0 && is_space(bytes[end - 1]) {
            end -= 1;
        }
        value = &value[..end];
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

fn has_huge_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut run_start: Option<usize> = None;
    for (index, byte) in bytes.iter().enumerate() {
        if byte.is_ascii_digit() {
            if run_start.is_none() {
                run_start = Some(index);
            }
            if index - run_start.unwrap() >= 309 {
                return true;
            }
        } else {
            run_start = None;
            if (*byte == b'e' || *byte == b'E') && index > 0 {
                let mut cursor = index + 1;
                let negative = matches!(bytes.get(cursor), Some(b'-'));
                if matches!(bytes.get(cursor), Some(b'+') | Some(b'-')) {
                    cursor += 1;
                }
                let exp_start = cursor;
                let mut exponent: i64 = 0;
                while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                    exponent = exponent.saturating_mul(10).saturating_add((bytes[cursor] - b'0') as i64);
                    cursor += 1;
                }
                if cursor > exp_start && !negative && exponent > 308 {
                    let mantissa_nonzero = text[..index]
                        .bytes()
                        .rev()
                        .take_while(|ch| ch.is_ascii_digit() || *ch == b'.')
                        .any(|ch| (b'1'..=b'9').contains(&ch));
                    if mantissa_nonzero {
                        return true;
                    }
                }
            }
        }
    }
    false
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
            let extracted: Value = match serde_json::from_str::<Value>(candidate) {
                Ok(Value::Object(map)) => Value::Object(map),
                Ok(_) => Value::Null,
                Err(_) => {
                    if candidate.contains("\\u") || has_huge_number(candidate) {
                        return Err("invalidRequest".to_string());
                    }
                    Value::Null
                }
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                if extracted.is_null() {
                    Value::Null
                } else {
                    extracted
                },
            );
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
pub extern "C" fn openbot_structured_output_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_structured_output_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
