use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn refusal_code(has_cause: bool, found: &str, spent_balance: bool, has_reason: bool) -> Value {
    if !has_cause {
        return Value::Null;
    }
    let code = match found {
        "billing" => "billing",
        "usage_limit" => {
            if spent_balance {
                "usageSpent"
            } else {
                "usageLimit"
            }
        }
        "permission" => {
            if has_reason {
                "refusedReason"
            } else {
                "refused"
            }
        }
        "content_blocked" => "contentBlocked",
        "context_too_long" => "inputTooLong",
        "invalid_request" => {
            if has_reason {
                "requestRefusedReason"
            } else {
                "requestRefused"
            }
        }
        "authentication"
        | "model_not_found"
        | "rate_limit"
        | "provider_unavailable"
        | "network"
        | "timeout"
        | "invalid_upload_request"
        | "stalled"
        | "storage"
        | "not_found"
        | "conflict"
        | "turn_limit"
        | "empty_answer"
        | "provider_internal_error"
        | "provider_exited"
        | "attachment_type_unsupported"
        | "attachment_too_large"
        | "attachment_upload_failed"
        | "cancelled"
        | "unknown" => "none",
        _ => "unhandled",
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "providerRefusalKindAll" => {
            let has_cause = request.get("hasCause").and_then(Value::as_bool).unwrap_or(false);
            let found = request
                .get("found")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let spent = request.get("spentBalance").and_then(Value::as_bool).unwrap_or(false);
            let has_reason = request.get("hasReason").and_then(Value::as_bool).unwrap_or(false);
            value_result(refusal_code(has_cause, found, spent, has_reason))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_refusal_kind_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_refusal_kind_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
