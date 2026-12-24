use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn kind_result(kind: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Value::Object(result)
}

fn provider_kind(effective: &str) -> Option<&'static str> {
    match effective {
        "authentication" => Option::Some("signInExpired"),
        "model_not_found" => Option::Some("modelUnavailable"),
        "rate_limit" | "provider_unavailable" => Option::Some("providerBusy"),
        "network" => Option::Some("providerOffline"),
        "timeout" => Option::Some("timedOut"),
        _ => None,
    }
}

fn generation_error(request: &Value) -> Result<Value, String> {
    let message = optional_string(request, "message")?;
    let image_unsupported = required_string(request, "imageUnsupportedMessage")?;
    let image_type = required_string(request, "imageTypeMessage")?;
    let profile_tool_use = required_string(request, "profileToolUseMessage")?;
    let cause_classified = required_string(request, "causeClassified")?;
    let failure_classified = required_string(request, "failureClassified")?;
    let has_cause = required_bool(request, "hasCause")?;
    let spent_balance = required_bool(request, "spentBalance")?;
    let reason = optional_string(request, "reason")?.filter(|text| !text.is_empty());
    if let Some(text) = &message
        && (*text == image_unsupported || *text == image_type)
    {
        return Ok(kind_result("passthrough"));
    }
    let effective = if cause_classified == "unknown" {
        failure_classified.as_str()
    } else {
        cause_classified.as_str()
    };
    if let Option::Some(kind) = provider_kind(effective) {
        return Ok(kind_result(kind));
    }
    if message.as_deref() == Option::Some(profile_tool_use.as_str()) {
        return Ok(kind_result("modelToolUse"));
    }
    if has_cause {
        let refusal = match cause_classified.as_str() {
            "billing" => Option::Some("providerBilling"),
            "usage_limit" => Option::Some(if spent_balance {
                "providerBilling"
            } else {
                "usageLimitReached"
            }),
            "permission" => Option::Some(if reason.is_some() {
                "modelRefusedReason"
            } else {
                "modelRefused"
            }),
            "content_blocked" => Option::Some("contentBlocked"),
            "context_too_long" => Option::Some("inputTooLong"),
            "invalid_request" => Option::Some(if reason.is_some() {
                "requestRefusedReason"
            } else {
                "requestRefused"
            }),
            _ => None,
        };
        if let Option::Some(kind) = refusal {
            return Ok(kind_result(kind));
        }
    }
    Ok(kind_result(if reason.is_some() {
        "providerRefused"
    } else {
        "modelFailed"
    }))
}

fn media_error(request: &Value) -> Result<Value, String> {
    let message = optional_string(request, "message")?;
    let profile_timed_out = required_string(request, "profileTimedOutMessage")?;
    let cause_classified = required_string(request, "causeClassified")?;
    let failure_classified = required_string(request, "failureClassified")?;
    if message.as_deref() == Option::Some(profile_timed_out.as_str()) {
        return Ok(kind_result("failed"));
    }
    let effective = if cause_classified == "unknown" {
        failure_classified.as_str()
    } else {
        cause_classified.as_str()
    };
    Ok(kind_result(provider_kind(effective).unwrap_or("failed")))
}

fn media_answer(request: &Value) -> Result<Value, String> {
    let text = required_string(request, "text")?;
    let mut collapsed = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_js_space(ch) {
            if !collapsed.is_empty() && !collapsed.ends_with(' ') {
                collapsed.push(' ');
            }
        } else {
            collapsed.push(ch);
        }
    }
    let collapsed = collapsed.trim_end_matches(' ').to_string();
    let mut result = Map::new();
    if collapsed.is_empty() {
        result.insert("kind".to_string(), Value::String("failed".to_string()));
        result.insert("text".to_string(), Value::String(String::new()));
        return Ok(Value::Object(result));
    }
    let characters: Vec<char> = collapsed.chars().collect();
    let answer = if characters.len() > 500 {
        let head: String = characters[..499].iter().collect();
        format!("{head}\u{2026}")
    } else {
        collapsed
    };
    result.insert("kind".to_string(), Value::String("notMade".to_string()));
    result.insert("text".to_string(), Value::String(answer));
    Ok(Value::Object(result))
}

fn provider_error_kind(request: &Value) -> Result<Value, String> {
    let effective = required_string(request, "effective")?;
    let kind = provider_kind(&effective).unwrap_or("none");
    Ok(kind_result(kind))
}

fn refusal_kind(request: &Value) -> Result<Value, String> {
    let has_cause = required_bool(request, "hasCause")?;
    if !has_cause {
        return Ok(kind_result("none"));
    }
    let found = required_string(request, "found")?;
    let spent_balance = required_bool(request, "spentBalance")?;
    let has_reason = required_bool(request, "hasReason")?;
    let kind = match found.as_str() {
        "billing" => "billing",
        "usage_limit" => {
            if spent_balance {
                "billing"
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
        _ => "none",
    };
    Ok(kind_result(kind))
}

fn we_op_provider_reason(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let redacted = record.get("redacted").and_then(Value::as_str).unwrap_or("");
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(300).max(0) as usize;
    let mut text: String = redacted
        .split(is_js_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<&str>>()
        .join(" ");
    loop {
        let chars: Vec<char> = text.chars().collect();
        let mut pos = 0usize;
        while pos < chars.len() && chars[pos].is_ascii_alphabetic() {
            pos += 1;
        }
        let word: String = chars[..pos].iter().collect();
        if word.ends_with("Error") && chars.get(pos) == Some(&':') {
            let rest: String = chars[pos + 1..].iter().collect();
            text = rest.trim_start_matches(is_js_space).to_string();
            continue;
        }
        break;
    }
    if text.is_empty() || record.get("isFixed") == Some(&Value::Bool(true)) {
        return Ok(kind_result("none"));
    }
    let chars: Vec<char> = text.chars().collect();
    let reason = if chars.len() > limit {
        let keep = limit.saturating_sub(1);
        format!("{}…", chars[..keep].iter().collect::<String>())
    } else {
        text
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(reason));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "providerReason" => we_op_provider_reason(&request),
        "providerError" => provider_error_kind(&request),
        "providerRefusal" => refusal_kind(&request),
        "generationError" => generation_error(&request),
        "mediaError" => media_error(&request),
        "mediaAnswer" => media_answer(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_errors_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_errors_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
