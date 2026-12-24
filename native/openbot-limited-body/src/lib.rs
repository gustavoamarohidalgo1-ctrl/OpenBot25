use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn digit_value(byte: u8, radix: u32) -> Option<f64> {
    let digit = match byte {
        b'0'..=b'9' => u32::from(byte - b'0'),
        b'a'..=b'f' => u32::from(byte - b'a' + 10),
        b'A'..=b'F' => u32::from(byte - b'A' + 10),
        _ => return None,
    };
    if digit < radix {
        Option::Some(f64::from(digit))
    } else {
        None
    }
}

fn parse_radix(text: &str, radix: u32) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    let mut value = 0.0f64;
    for byte in text.bytes() {
        let digit = digit_value(byte, radix)?;
        value = value * f64::from(radix) + digit;
    }
    Option::Some(value)
}

fn parse_decimal(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    if matches!(bytes.get(index), Some(b'+') | Some(b'-')) {
        index += 1;
    }
    let mut int_digits = 0usize;
    while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
        index += 1;
        int_digits += 1;
    }
    let mut frac_digits = 0usize;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
            index += 1;
            frac_digits += 1;
        }
    }
    if int_digits == 0 && frac_digits == 0 {
        return None;
    }
    if matches!(bytes.get(index), Some(b'e') | Some(b'E')) {
        index += 1;
        if matches!(bytes.get(index), Some(b'+') | Some(b'-')) {
            index += 1;
        }
        let mut exp_digits = 0usize;
        while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
            index += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return None;
        }
    }
    if index != bytes.len() {
        return None;
    }
    text.parse::<f64>().ok()
}

fn js_number(text: Option<&str>) -> f64 {
    let Some(raw) = text else { return 0.0 };
    let trimmed = raw.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r'));
    if trimmed.is_empty() {
        return 0.0;
    }
    let unsigned = trimmed.strip_prefix('+').unwrap_or(trimmed);
    if unsigned == "Infinity" {
        return if trimmed.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if let Some(hex) = unsigned.strip_prefix("0x").or_else(|| unsigned.strip_prefix("0X")) {
        return parse_radix(hex, 16).unwrap_or(f64::NAN);
    }
    if let Some(binary) = unsigned.strip_prefix("0b").or_else(|| unsigned.strip_prefix("0B")) {
        return parse_radix(binary, 2).unwrap_or(f64::NAN);
    }
    if let Some(octal) = unsigned.strip_prefix("0o").or_else(|| unsigned.strip_prefix("0O")) {
        return parse_radix(octal, 8).unwrap_or(f64::NAN);
    }
    parse_decimal(trimmed).unwrap_or(f64::NAN)
}

fn declared_too_large(request: &Value) -> Result<Value, String> {
    let declared_text: Option<String> = match request.get("declaredText") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Option::Some(text.clone()),
        Some(_) => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let declared = js_number(declared_text.as_deref());
    let too_large = declared.is_finite() && declared > limit;
    let mut result = Map::new();
    result.insert("tooLarge".to_string(), Value::Bool(too_large));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "declaredTooLarge" => declared_too_large(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_limited_body_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_limited_body_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
