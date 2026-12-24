use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn refused_after_empty(
    model: Option<&str>,
    managed: bool,
    status: f64,
    expires_at: Option<f64>,
    now_ms: f64,
) -> Option<&'static str> {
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
        return Some("turn");
    }
    Some("lasting")
}

fn refused_at_start(managed: bool, refused: Option<&str>, current: Option<&str>) -> &'static str {
    if !managed {
        return "none";
    }
    let Some(refused_hash) = refused else {
        return "none";
    };
    if current == Some(refused_hash) {
        "refused"
    } else {
        "changed"
    }
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "refusedAfterEmpty" => {
            let model = record.get("model").and_then(Value::as_str);
            let managed = record.get("managed").and_then(Value::as_bool).unwrap_or(false);
            let status = record.get("status").and_then(Value::as_f64).unwrap_or(0.0);
            let expires = record.get("expiresAt").and_then(Value::as_f64);
            let now = record.get("nowMs").and_then(Value::as_f64).unwrap_or(0.0);
            let outcome = refused_after_empty(model, managed, status, expires, now);
            result.insert(
                "value".to_string(),
                outcome.map_or(Value::Null, |text| Value::String(text.to_string())),
            );
        }
        "refusedAtStart" => {
            let managed = record.get("managed").and_then(Value::as_bool).unwrap_or(false);
            let refused = record.get("refusedHash").and_then(Value::as_str);
            let current = record.get("currentHash").and_then(Value::as_str);
            result.insert(
                "value".to_string(),
                Value::String(refused_at_start(managed, refused, current).to_string()),
            );
        }
        "isManagedModel" => {
            let model = record.get("model").and_then(Value::as_str);
            let managed = model.is_some_and(|text| text.starts_with("kimi-code/"));
            result.insert("value".to_string(), Value::Bool(managed));
        }
        "tokenHashInput" => {
            let refresh = record.get("refreshToken").and_then(Value::as_str);
            let access = record.get("accessToken").and_then(Value::as_str);
            let chosen = refresh.or(access);
            result.insert(
                "value".to_string(),
                chosen.map_or(Value::Null, |text| Value::String(text.to_string())),
            );
        }
        "expiresInMs" => {
            let expires = record.get("expiresAt")?.as_f64()?;
            let now = record.get("nowMs")?.as_f64()?;
            result.insert("value".to_string(), Value::from(expires * 1000.0 - now));
        }
        "signInRequiredStatus" => {
            let status = record.get("status")?.as_f64()?;
            result.insert("value".to_string(), Value::Bool(status == 401.0));
        }
        "isTurnOutcome" => {
            let decision = record.get("decision").and_then(Value::as_str);
            result.insert("value".to_string(), Value::Bool(decision == Some("turn")));
        }
        "isLastingOutcome" => {
            let decision = record.get("decision").and_then(Value::as_str);
            result.insert("value".to_string(), Value::Bool(decision == Some("lasting")));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_kimi_sign_in_check_v1(input: *const c_char) -> *mut c_char {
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
    fn evaluates_refusal_after_empty_and_at_start() {
        let turn = dispatch(&serde_json::json!({
            "op": "refusedAfterEmpty",
            "model": "kimi-code/k2",
            "managed": true,
            "status": 401,
            "expiresAt": 1000.0,
            "nowMs": 1_000_000.0
        }))
        .unwrap();
        assert_eq!(turn["value"], "turn");

        let lasting = dispatch(&serde_json::json!({
            "op": "refusedAfterEmpty",
            "model": "kimi-code/k2",
            "managed": true,
            "status": 401,
            "expiresAt": 2000.0,
            "nowMs": 1_000_000.0
        }))
        .unwrap();
        assert_eq!(lasting["value"], "lasting");

        let at_start = dispatch(&serde_json::json!({
            "op": "refusedAtStart",
            "managed": true,
            "refusedHash": "abc",
            "currentHash": "abc"
        }))
        .unwrap();
        assert_eq!(at_start["value"], "refused");

        let changed = dispatch(&serde_json::json!({
            "op": "refusedAtStart",
            "managed": true,
            "refusedHash": "abc",
            "currentHash": "def"
        }))
        .unwrap();
        assert_eq!(changed["value"], "changed");
    }
}
