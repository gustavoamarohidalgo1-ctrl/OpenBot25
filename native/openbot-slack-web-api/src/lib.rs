use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "payloadFailure" => {
            let status = request.get("status").and_then(Value::as_f64).ok_or_else(invalid)?;
            let auth_errors = request
                .get("authErrors")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let code = field_str(&request, "error")
                .map(str::to_string)
                .unwrap_or_else(|| format!("http_{}", status as i64));
            let is_auth = auth_errors.iter().any(|item| item.as_str() == Some(code.as_str()));
            let mut out = Map::new();
            out.insert("kind".to_string(), Value::String(if is_auth { "auth" } else { "api" }.to_string()));
            out.insert("code".to_string(), Value::String(code));
            Ok(Value::Object(out))
        }
        "outcomeFailure" => {
            let tag = field_str(&request, "tag").unwrap_or("");
            let mut out = Map::new();
            match tag {
                "auth" => {
                    out.insert("kind".to_string(), Value::String("auth".to_string()));
                }
                "api" => {
                    out.insert("kind".to_string(), Value::String("api".to_string()));
                    out.insert(
                        "method".to_string(),
                        Value::String(field_str(&request, "method").ok_or_else(invalid)?.to_string()),
                    );
                    out.insert(
                        "code".to_string(),
                        Value::String(field_str(&request, "code").ok_or_else(invalid)?.to_string()),
                    );
                }
                _ => {
                    out.insert("kind".to_string(), Value::String("io".to_string()));
                    let message = if tag == "io" {
                        field_str(&request, "message").ok_or_else(invalid)?
                    } else {
                        "The native Slack transfer failed."
                    };
                    out.insert("message".to_string(), Value::String(message.to_string()));
                }
            }
            Ok(Value::Object(out))
        }
        "scopesParse" => {
            let header = field_str(&request, "header").unwrap_or("");
            let scopes: Vec<Value> = header
                .split(',')
                .map(js_trim)
                .filter(|scope| !scope.is_empty())
                .map(|scope| Value::String(scope.to_string()))
                .collect();
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Array(scopes));
            Ok(Value::Object(out))
        }
        "retryWaitMs" => {
            let seconds = request.get("seconds").and_then(Value::as_f64).ok_or_else(invalid)?;
            let wait = seconds.max(1.0) * 1000.0;
            let mut out = Map::new();
            out.insert("value".to_string(), serde_json::json!(wait));
            Ok(Value::Object(out))
        }
        "trustedHost" => {
            let protocol = field_str(&request, "protocol").unwrap_or("");
            let hostname = field_str(&request, "hostname").unwrap_or("");
            let trusted = protocol == "https:" && (hostname == "slack.com" || hostname.ends_with(".slack.com"));
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Bool(trusted));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_slack_web_api_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_slack_web_api_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
