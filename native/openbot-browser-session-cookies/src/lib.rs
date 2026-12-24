use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const SESSION_COOKIE_LIFETIME_SECONDS: i64 = 30 * 24 * 60 * 60;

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

fn has_expiry(attributes: &[&str]) -> bool {
    attributes.iter().any(|attribute| {
        let name = attribute.split('=').next().unwrap_or("");
        let lowered = js_trim(name).to_ascii_lowercase();
        lowered == "expires" || lowered == "max-age"
    })
}

fn clears_value(pair: &str) -> bool {
    match pair.find('=') {
        Some(separator) => js_trim(&pair[separator + 1..]).is_empty(),
        None => false,
    }
}

fn with_max_age(set_cookie: &str) -> String {
    let mut parts = set_cookie.split(';');
    let pair = parts.next().unwrap_or("");
    let attributes: Vec<&str> = parts.collect();
    if has_expiry(&attributes) || clears_value(pair) {
        set_cookie.to_string()
    } else {
        format!("{set_cookie}; Max-Age={SESSION_COOKIE_LIFETIME_SECONDS}")
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "expiration" => {
            let now_ms = request
                .get("nowMs")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let value = (now_ms / 1000.0).floor() + SESSION_COOKIE_LIFETIME_SECONDS as f64;
            if !value.is_finite() {
                return Err("invalidRequest".to_string());
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Number::from_f64(value).map_or(Value::Null, Value::Number),
            );
            Ok(Value::Object(result))
        }
        "headers" => {
            let headers = match request.get("headers") {
                Some(Value::Null) | None => {
                    let mut result = Map::new();
                    result.insert("value".to_string(), Value::Null);
                    return Ok(Value::Object(result));
                }
                Some(Value::Object(map)) => map.clone(),
                _ => return Err("invalidRequest".to_string()),
            };
            let mut changed = false;
            let mut kept = Map::new();
            for (name, values) in &headers {
                let Value::Array(items) = values else {
                    return Err("invalidRequest".to_string());
                };
                let mut texts: Vec<String> = Vec::new();
                for item in items {
                    let Value::String(text) = item else {
                        return Err("invalidRequest".to_string());
                    };
                    texts.push(text.clone());
                }
                if !name.eq_ignore_ascii_case("set-cookie") {
                    kept.insert(name.clone(), values.clone());
                    continue;
                }
                let rewritten: Vec<String> = texts.iter().map(|text| with_max_age(text)).collect();
                if rewritten.iter().zip(texts.iter()).any(|(next, prior)| next != prior) {
                    changed = true;
                }
                kept.insert(
                    name.clone(),
                    Value::Array(rewritten.into_iter().map(Value::String).collect()),
                );
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                if changed {
                    Value::Object(kept)
                } else {
                    Value::Null
                },
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_session_cookies_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_session_cookies_next(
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
