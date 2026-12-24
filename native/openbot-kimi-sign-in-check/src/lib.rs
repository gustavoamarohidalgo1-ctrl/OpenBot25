use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn text_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    let stored = match value {
        Some(text) => Value::String(text),
        None => Value::Null,
    };
    result.insert("value".to_string(), stored);
    Ok(Value::Object(result))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn refused_after_empty(
    model: Option<&str>,
    managed: bool,
    status: f64,
    expires_at: Option<f64>,
    now_ms: f64,
) -> Option<String> {
    let model = model?;
    if !status.is_finite() || !now_ms.is_finite() {
        return None;
    }
    if !model.starts_with("kimi-code/") || !managed || status != 401.0 {
        return None;
    }
    if let Some(expires) = expires_at
        && expires * 1000.0 <= now_ms
    {
        return Some("turn".to_string());
    }
    Some("lasting".to_string())
}

fn refused_at_start(managed: bool, refused: Option<&str>, current: Option<&str>) -> String {
    if !managed {
        return "none".to_string();
    }
    let Some(refused_hash) = refused else {
        return "none".to_string();
    };
    if current == Some(refused_hash) {
        "refused".to_string()
    } else {
        "changed".to_string()
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "refusedAfterEmpty" => {
            let model = request.get("model").and_then(Value::as_str);
            let managed = request.get("managed").and_then(Value::as_bool).unwrap_or(false);
            let status = request.get("status").and_then(Value::as_f64).unwrap_or(0.0);
            let expires = request.get("expiresAt").and_then(Value::as_f64);
            let now = request.get("nowMs").and_then(Value::as_f64).unwrap_or(0.0);
            text_result(refused_after_empty(model, managed, status, expires, now))
        }
        "refusedAtStart" => {
            let managed = request.get("managed").and_then(Value::as_bool).unwrap_or(false);
            let refused = request.get("refusedHash").and_then(Value::as_str);
            let current = request.get("currentHash").and_then(Value::as_str);
            string_result(refused_at_start(managed, refused, current))
        }
        "isManagedModel" => {
            let model = request.get("model").and_then(Value::as_str);
            let managed = model.map(|text| text.starts_with("kimi-code/")).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(managed));
            Ok(Value::Object(result))
        }
        "tokenHashInput" => {
            let refresh = request.get("refreshToken").and_then(Value::as_str);
            let access = request.get("accessToken").and_then(Value::as_str);
            let chosen: Option<String> = match refresh {
                Some(text) => Some(text.to_string()),
                None => access.map(|text| text.to_string()),
            };
            text_result(chosen)
        }
        "expiresInMs" => {
            let expires = request
                .get("expiresAt")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let now = request
                .get("nowMs")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(expires * 1000.0 - now));
            Ok(Value::Object(result))
        }
        "signInRequiredStatus" => {
            let status = request
                .get("status")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(status == 401.0));
            Ok(Value::Object(result))
        }
        "isTurnOutcome" => {
            let decision = request.get("decision").and_then(Value::as_str);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(is_turn_outcome(decision)));
            Ok(Value::Object(result))
        }
        "isLastingOutcome" => {
            let decision = request.get("decision").and_then(Value::as_str);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(decision == Some("lasting")));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn is_turn_outcome(decision: Option<&str>) -> bool {
    decision == Some("turn")
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_kimi_sign_in_check_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_kimi_sign_in_check_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
