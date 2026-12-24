use ring::digest::{digest, SHA256};
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn direct_thread_id(first: &str, second: &str) -> String {
    let input = format!("{first}\0{second}");
    let hashed = digest(&SHA256, input.as_bytes());
    let mut out = String::from("dm-");
    for byte in hashed.as_ref().iter().take(16) {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn tc_decode_base64url(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim_end_matches('=');
    let mut values: Vec<u32> = Vec::new();
    for character in trimmed.chars() {
        let value = match character {
            'A'..='Z' => character as u32 - 'A' as u32,
            'a'..='z' => character as u32 - 'a' as u32 + 26,
            '0'..='9' => character as u32 - '0' as u32 + 52,
            '-' | '+' => 62,
            '_' | '/' => 63,
            _ => return None,
        };
        values.push(value);
    }
    if values.len() % 4 == 1 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    for chunk in values.chunks(4) {
        let mut accumulator: u32 = 0;
        for (index, value) in chunk.iter().enumerate() {
            accumulator |= value << (18 - 6 * index);
        }
        match chunk.len() {
            4 => {
                out.push((accumulator >> 16) as u8);
                out.push((accumulator >> 8) as u8);
                out.push(accumulator as u8);
            }
            3 => {
                out.push((accumulator >> 16) as u8);
                out.push((accumulator >> 8) as u8);
            }
            2 => {
                out.push((accumulator >> 16) as u8);
            }
            _ => {}
        }
    }
    Some(out)
}

fn tc_op_decode_direct_cursor(request: &Value, result: &mut Map<String, Value>) -> Result<(), String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let cursor = record.get("value").and_then(Value::as_str).unwrap_or("");
    let invalid = || "The direct-message page cursor is invalid.".to_string();
    let Some(bytes) = tc_decode_base64url(cursor) else {
        result.insert("error".to_string(), Value::String(invalid()));
        return Ok(());
    };
    let text = String::from_utf8_lossy(&bytes).to_string();
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        result.insert("error".to_string(), Value::String(invalid()));
        return Ok(());
    };
    let Some(object) = parsed.as_object() else {
        result.insert("error".to_string(), Value::String(invalid()));
        return Ok(());
    };
    let version_ok = object.get("version").and_then(Value::as_f64).map_or(false, |value| value == 1.0);
    let sequence = object.get("sequence").and_then(Value::as_f64);
    let valid = version_ok
        && sequence.map_or(false, |value| {
            value.is_finite()
                && value.fract() == 0.0
                && value >= 0.0
                && value <= 9_007_199_254_740_991.0
        });
    if !valid {
        result.insert("error".to_string(), Value::String(invalid()));
        return Ok(());
    }
    result.insert("sequence".to_string(), Value::from(sequence.unwrap_or(0.0) as i64));
    Ok(())
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    match op {
        "decodeDirectCursor" => {
            tc_op_decode_direct_cursor(&request, &mut result)?;
        }
        "decodeDirect" => {
            let value = record.get("value").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let string_field = |key: &str| -> Result<String, String> {
                value
                    .get(key)
                    .and_then(Value::as_str)
                    .map(|text| text.to_string())
                    .ok_or_else(|| "invalidRequest".to_string())
            };
            let sequence = value
                .get("sequence")
                .and_then(Value::as_i64)
                .filter(|number| *number >= -9007199254740991 && *number <= 9007199254740991)
                .ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("id".to_string(), Value::String(string_field("id")?));
            result.insert("threadId".to_string(), Value::String(string_field("threadId")?));
            result.insert("senderMemberId".to_string(), Value::String(string_field("senderMemberId")?));
            result.insert("recipientMemberId".to_string(), Value::String(string_field("recipientMemberId")?));
            result.insert("text".to_string(), Value::String(string_field("text")?));
            result.insert("createdAt".to_string(), Value::String(string_field("createdAt")?));
            result.insert("sequence".to_string(), Value::from(sequence));
        }
        "directThread" => {
            let first = record.get("first").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let second = record.get("second").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            result.insert("threadId".to_string(), Value::String(direct_thread_id(first, second)));
        }
        "directPageLimit" => {
            let value = record.get("value").and_then(Value::as_f64).ok_or_else(|| "invalidRequest".to_string())?;
            if value.fract() != 0.0 || value < 1.0 {
                result.insert("ok".to_string(), Value::Bool(false));
                result.insert(
                    "error".to_string(),
                    Value::String("The direct-message page limit is invalid.".to_string()),
                );
            } else {
                let limit = value.min(100.0);
                result.insert("ok".to_string(), Value::Bool(true));
                result.insert(
                    "limit".to_string(),
                    serde_json::Number::from_f64(limit).map_or(Value::Null, Value::Number),
                );
            }
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_team_chat_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_team_chat_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
