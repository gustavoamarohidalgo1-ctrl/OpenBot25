use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const REASON_LIMIT: usize = 300;

fn media_reason(value: &str) -> Option<String> {
    let collapsed = value.split_whitespace().collect::<Vec<&str>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    if collapsed.encode_utf16().count() <= REASON_LIMIT {
        return Some(collapsed);
    }
    let mut utf16_used = 0usize;
    let mut byte_end = 0usize;
    let max_units = REASON_LIMIT - 1;
    for (byte_index, ch) in collapsed.char_indices() {
        let len16 = ch.len_utf16();
        if utf16_used + len16 > max_units {
            break;
        }
        utf16_used += len16;
        byte_end = byte_index + ch.len_utf8();
    }
    Some(format!("{}\u{2026}", &collapsed[..byte_end]))
}

fn is_https(value: &str) -> bool {
    let Some(separator) = value.find("://") else {
        return false;
    };
    if !value[..separator].eq_ignore_ascii_case("https") {
        return false;
    }
    let rest = &value[separator + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let hostport = match authority.rfind('@') {
        Some(at) => {
            let userinfo = &authority[..at];
            let (username, password) = userinfo.split_once(':').unwrap_or((userinfo, ""));
            if !username.is_empty() || !password.is_empty() {
                return false;
            }
            &authority[at + 1..]
        }
        None => authority,
    };
    if hostport.is_empty() {
        return false;
    }
    let host = match hostport.rfind(':') {
        Some(colon) => {
            let port = &hostport[colon + 1..];
            if !port.is_empty() {
                if !port.bytes().all(|byte| byte.is_ascii_digit()) {
                    return false;
                }
                if !matches!(port.parse::<u64>(), Ok(parsed) if parsed <= 65_535) {
                    return false;
                }
            }
            &hostport[..colon]
        }
        None => hostport,
    };
    !host.is_empty()
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "mediaReason" => Some(json!({
            "reason": media_reason(request.get("text")?.as_str()?)
        })),
        "isHttps" => Some(json!({
            "https": is_https(request.get("value")?.as_str()?)
        })),
        "creditCount" => {
            let value = request.get("value")?.as_f64()?;
            let count = if value.is_finite() && value >= 0.0 {
                serde_json::Number::from_f64(value.floor()).map_or(Value::Null, Value::Number)
            } else {
                Value::Null
            };
            Some(json!({ "count": count }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mcp_media_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacts_utf8_media_reasons_and_checks_https_and_credits() {
        let long = format!("{}🚀x", "a".repeat(298));
        let reason = handle(&json!({ "op": "mediaReason", "text": long })).unwrap();
        assert_eq!(reason["reason"].as_str().unwrap().encode_utf16().count(), 299);
        assert!(reason["reason"].as_str().unwrap().ends_with('\u{2026}'));

        assert_eq!(
            handle(&json!({ "op": "isHttps", "value": "https://example.com:443/a.png" })).unwrap(),
            json!({ "https": true })
        );
        assert_eq!(
            handle(&json!({ "op": "isHttps", "value": "http://example.com/a.png" })).unwrap(),
            json!({ "https": false })
        );
        assert_eq!(
            handle(&json!({ "op": "creditCount", "value": 12.9 })).unwrap(),
            json!({ "count": 12.0 })
        );
    }
}
