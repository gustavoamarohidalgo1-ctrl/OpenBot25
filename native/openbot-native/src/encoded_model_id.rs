use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

const ENCODED_MODEL: &str = "b64:";
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn is_agent_model(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if value.chars().count() > 160 || !first.is_ascii_alphanumeric() {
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

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "encodedId" => {
            let prefix = record.get("prefix")?.as_str()?;
            let value = record.get("value")?.as_str()?;
            result.insert("value".to_string(), Value::String(encoded_model_id(prefix, value)));
        }
        "providerValue" => {
            let model = record.get("model")?.as_str()?;
            result.insert("value".to_string(), Value::String(provider_value(model)));
        }
        "encodedAfter" => {
            let id = record.get("id")?.as_str()?;
            let encoded = if id.starts_with(ENCODED_MODEL) {
                encoded_model_id("", id)
            } else {
                let start = id.find('/').map_or(0, |index| index + 1);
                let candidate = encoded_model_id(&id[..start], &id[start..]);
                if is_agent_model(&candidate) {
                    candidate
                } else {
                    encoded_model_id("", id)
                }
            };
            result.insert("value".to_string(), Value::String(encoded));
        }
        "providerValueAfter" => {
            let model = record.get("model")?.as_str()?;
            let decoded = if model.starts_with(ENCODED_MODEL) {
                provider_value(model)
            } else {
                let start = model.find('/').map_or(0, |index| index + 1);
                let tail = provider_value(&model[start..]);
                format!("{}{tail}", &model[..start])
            };
            result.insert("value".to_string(), Value::String(decoded));
        }
        "isEncodedOf" => {
            let id = record.get("id")?.as_str()?;
            let value = record.get("value")?.as_str()?;
            let start = id.rfind('/').map_or(0, |index| index + 1);
            let matched = id[start..].starts_with(ENCODED_MODEL)
                && value.starts_with(&id[..start])
                && encoded_model_id(&id[..start], &value[start..]) == id;
            result.insert("result".to_string(), Value::Bool(matched));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_encoded_model_id_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_utf8_and_plain_model_ids() {
        let encoded = dispatch(&serde_json::json!({
            "op": "encodedAfter",
            "id": "openrouter/modelo café"
        }))
        .unwrap();
        let id = encoded["value"].as_str().unwrap();
        assert!(id.starts_with("openrouter/b64:"));

        let decoded = dispatch(&serde_json::json!({
            "op": "providerValueAfter",
            "model": id
        }))
        .unwrap();
        assert_eq!(decoded["value"], "openrouter/modelo café");

        let check = dispatch(&serde_json::json!({
            "op": "isEncodedOf",
            "id": id,
            "value": "openrouter/modelo café"
        }))
        .unwrap();
        assert_eq!(check["result"], true);
    }
}
