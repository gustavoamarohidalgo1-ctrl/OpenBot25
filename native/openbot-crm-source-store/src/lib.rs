use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn cut(text: &str, limit: usize) -> Result<String, String> {
    let trimmed = js_trim(text);
    let mut units: Vec<u16> = trimmed.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    let sliced = decoded.map_err(|_| "invalidRequest".to_string())?;
    Ok(js_trim(&sliced).to_string())
}

fn normalized_email(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => {
            let lowered = js_trim(text).to_lowercase();
            if lowered.is_empty() {
                None
            } else {
                Some(lowered)
            }
        }
        _ => None,
    }
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("cut") => {
            let value = record
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = record
                .get("limit")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = usize::try_from(limit).map_err(|_| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(cut(value, limit)?));
            Ok(Value::Object(out))
        }
        Some("emails") => {
            let values = record
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut emails: Vec<String> = Vec::new();
            for value in values {
                if let Some(email) = normalized_email(Some(value))
                    && !emails.contains(&email)
                {
                    emails.push(email);
                }
            }
            let mut out = Map::new();
            out.insert(
                "emails".to_string(),
                Value::Array(emails.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_crm_source_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_crm_source_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
