use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn extension_of(path: &str, allowed: &[&str], fallback: &str) -> String {
    match path.rfind('.') {
        Some(dot) => {
            let suffix = &path[dot + 1..];
            if allowed.iter().any(|allowed| suffix.eq_ignore_ascii_case(allowed)) {
                suffix.to_ascii_lowercase()
            } else {
                fallback.to_string()
            }
        }
        None => fallback.to_string(),
    }
}

fn generated_image_name(path: &str) -> String {
    let extension = extension_of(path, &["png", "jpeg", "jpg", "webp", "gif", "avif"], "png");
    format!("generated-image.{extension}")
}

fn generated_video_name(path: &str, prompt: Option<&str>) -> String {
    let extension = extension_of(path, &["mp4", "webm", "mov"], "mp4");
    let text = prompt.unwrap_or("");
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    let joined = words[..words.len().min(6)].join("-");
    let truncated: String = joined.chars().take(48).collect();
    let stem = truncated.trim_end_matches('-');
    if stem.is_empty() {
        format!("generated-video.{extension}")
    } else {
        format!("{stem}.{extension}")
    }
}

fn base64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some((byte - b'A') as u32),
        b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
        b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() * 3 / 4 + 3);
    let (chunks, rest) = data.as_chunks::<4>();
    for quad in chunks {
        let a = base64_value(quad[0])?;
        let b = base64_value(quad[1])?;
        let c = base64_value(quad[2])?;
        let d = base64_value(quad[3])?;
        out.push(((a << 2) | (b >> 4)) as u8);
        out.push(((b << 4) | (c >> 2)) as u8);
        out.push(((c << 6) | d) as u8);
    }
    match rest.len() {
        0 => {}
        2 => {
            let a = base64_value(rest[0])?;
            let b = base64_value(rest[1])?;
            out.push(((a << 2) | (b >> 4)) as u8);
        }
        3 => {
            let a = base64_value(rest[0])?;
            let b = base64_value(rest[1])?;
            let c = base64_value(rest[2])?;
            out.push(((a << 2) | (b >> 4)) as u8);
            out.push(((b << 4) | (c >> 2)) as u8);
        }
        _ => return None,
    }
    Some(out)
}

fn encode_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_generated_image(value: &str, limit: u64) -> Map<String, Value> {
    let mut result = Map::new();
    let payload: &str = match value.strip_prefix("data:") {
        Some(rest) => match rest.find(',') {
            Some(comma) if comma >= 1 => &rest[comma + 1..],
            _ => value,
        },
        None => value,
    };
    let max_encoded = (limit as u128 * 4).div_ceil(3) + 8;
    if payload.len() as u128 > max_encoded || payload.len() % 4 == 1 {
        result.insert("errorKind".to_string(), Value::String("tooLarge".to_string()));
        return result;
    }
    let bytes = payload.as_bytes();
    let padding = bytes.iter().rev().take_while(|byte| **byte == b'=').count();
    let data = &bytes[..bytes.len() - padding];
    let valid = padding <= 2
        && data
            .iter()
            .all(|byte| matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/'));
    if !valid {
        result.insert("errorKind".to_string(), Value::String("invalid".to_string()));
        return result;
    }
    let decoded = decode_base64(data);
    match decoded {
        Some(decoded) if !decoded.is_empty() && (decoded.len() as u64) <= limit => {
            result.insert("bytesHex".to_string(), Value::String(encode_hex(&decoded)));
        }
        _ => {
            result.insert(
                "errorKind".to_string(),
                Value::String("invalidOrTooLarge".to_string()),
            );
        }
    }
    result
}

fn ig_op_mark_incomplete(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("hasMedia") {
        "none"
    } else if text_of("status") == "interrupted" {
        if flag("errorNullish") { "interrupt" } else { "none" }
    } else if !flag("hasAttachments") {
        "fail"
    } else {
        "none"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "markIncompleteMediaGeneration" => ig_op_mark_incomplete(&request),
        "itemInfo" => {
            let item_type = field_str(&request, "type").unwrap_or("");
            let failure_message = field_opt_str(&request, "failureMessage").ok_or_else(|| "invalidRequest".to_string())?;
            let error_string = field_opt_str(&request, "errorString").ok_or_else(|| "invalidRequest".to_string())?;
            let failure_string = field_opt_str(&request, "failureString").ok_or_else(|| "invalidRequest".to_string())?;
            let failure_type = field_opt_str(&request, "failureType").ok_or_else(|| "invalidRequest".to_string())?;
            let is_image = item_type == "image_generation_call" || item_type == "imageGeneration";
            let is_video = item_type == "videoGeneration";
            let kind = if is_image {
                Value::String("image".to_string())
            } else if is_video {
                Value::String("video".to_string())
            } else {
                Value::Null
            };
            let failure = failure_message
                .or(error_string)
                .or(failure_string)
                .map_or(Value::Null, Value::String);
            let mut result = Map::new();
            result.insert("isImage".to_string(), Value::Bool(is_image));
            result.insert("isVideo".to_string(), Value::Bool(is_video));
            result.insert("kind".to_string(), kind);
            result.insert("failure".to_string(), failure);
            result.insert(
                "usageLimited".to_string(),
                Value::Bool(failure_type.as_deref() == Some("usageLimitExceeded")),
            );
            Ok(Value::Object(result))
        }
        "imageName" => {
            let path = field_str(&request, "savedPath").unwrap_or("");
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(generated_image_name(path)),
            );
            Ok(Value::Object(result))
        }
        "videoName" => {
            let path = field_str(&request, "savedPath").unwrap_or("");
            let prompt = field_opt_str(&request, "prompt").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(generated_video_name(path, prompt.as_deref())),
            );
            Ok(Value::Object(result))
        }
        "decodeImage" => {
            let value = field_str(&request, "value").unwrap_or("");
            let limit = request
                .get("limit")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            Ok(Value::Object(decode_generated_image(value, limit)))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_image_generation_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_image_generation_next(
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
