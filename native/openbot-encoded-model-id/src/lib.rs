use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const ENCODED_MODEL: &str = "b64:";
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_agent_model(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if value.chars().count() > 160 {
        return false;
    }
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|ch| {
        ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '/' | '[' | ']' | ',' | '=' | '-')
    })
}

fn base64_url_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (first << 16) | (second << 8) | third;
        out.push(B64_ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(B64_ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[((triple >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[(triple & 63) as usize] as char);
        }
    }
    out.replace('+', "-").replace('/', "_")
}

fn base64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some((byte - b'A') as u32),
        b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
        b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
        b'-' | b'+' => Some(62),
        b'_' | b'/' => Some(63),
        _ => None,
    }
}

fn base64_url_decode(text: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    let bytes = text.encode_utf16().map(|unit| unit as u8);
    for byte in bytes.take_while(|byte| *byte != b'=') {
        let Some(value) = base64_value(byte) else {
            continue;
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

fn encoded_model_id(prefix: &str, value: &str) -> String {
    let plain = format!("{prefix}{value}");
    if is_agent_model(&plain) && !value.starts_with(ENCODED_MODEL) {
        plain
    } else {
        format!("{prefix}{ENCODED_MODEL}{}", base64_url_encode(value.as_bytes()))
    }
}

fn provider_value(model: &str) -> String {
    match model.strip_prefix(ENCODED_MODEL) {
        Some(payload) => String::from_utf8_lossy(&base64_url_decode(payload)).into_owned(),
        None => model.to_string(),
    }
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "encodedId" => {
            let prefix = field_str(&request, "prefix").ok_or_else(|| "invalidRequest".to_string())?;
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(encoded_model_id(prefix, value))
        }
        "providerValue" => {
            let model = field_str(&request, "model").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(provider_value(model))
        }
        "encodedAfter" => {
            let id = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?;
            if id.starts_with(ENCODED_MODEL) {
                return string_result(encoded_model_id("", id));
            }
            let start = id.find('/').map_or(0, |index| index + 1);
            let encoded = encoded_model_id(&id[..start], &id[start..]);
            if is_agent_model(&encoded) {
                string_result(encoded)
            } else {
                string_result(encoded_model_id("", id))
            }
        }
        "providerValueAfter" => {
            let model = field_str(&request, "model").ok_or_else(|| "invalidRequest".to_string())?;
            if model.starts_with(ENCODED_MODEL) {
                return string_result(provider_value(model));
            }
            let start = model.find('/').map_or(0, |index| index + 1);
            let decoded = provider_value(&model[start..]);
            string_result(format!("{}{decoded}", &model[..start]))
        }
        "isEncodedOf" => {
            let id = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?;
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let start = id.rfind('/').map_or(0, |index| index + 1);
            let result = id[start..].starts_with(ENCODED_MODEL)
                && value.starts_with(&id[..start])
                && encoded_model_id(&id[..start], &value[start..]) == id;
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_encoded_model_id_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_encoded_model_id_next(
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
