use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn pr_reason(text: &str, limit: usize) -> Option<String> {
    let collapsed: String = {
        let mut out = String::new();
        let mut in_space = false;
        for ch in text.chars() {
            if ch.is_whitespace() {
                if !in_space {
                    out.push(' ');
                }
                in_space = true;
            } else {
                out.push(ch);
                in_space = false;
            }
        }
        out
    };
    let trimmed = collapsed.trim().to_string();
    let reason = trimmed
        .trim_end_matches(|ch: char| ch == '.' || ch.is_whitespace())
        .to_string();
    if reason.is_empty() {
        return None;
    }
    if reason.eq_ignore_ascii_case("status code (no body)") {
        return None;
    }
    let utf16_len = reason.chars().map(|ch| ch.len_utf16()).sum::<usize>();
    if utf16_len <= limit {
        return Some(reason);
    }
    let head_units = limit.saturating_sub(1);
    let mut units: Vec<u16> = reason.encode_utf16().take(head_units).collect();
    units.pop_if(|unit| (0xd800..0xdc00).contains(unit));
    let head = String::from_utf16_lossy(&units).trim_end().to_string();
    Some(format!("{head}\u{2026}"))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn pi_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn pi_text(record: &Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn pi_op_thinking_levels(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let levels: Vec<String> = match record.get("levels") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|text| text.to_string())
            .collect(),
        _ => Vec::new(),
    };
    let Some(model) = record.get("model").and_then(Value::as_object) else {
        return pi_string_result("[]".to_string());
    };
    if model.get("reasoning") != Some(&Value::Bool(true)) {
        return pi_string_result("[]".to_string());
    }
    let map = model
        .get("thinkingLevelMap")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let kept: Vec<Value> = levels
        .iter()
        .filter(|level| {
            let mapped = map.get(level.as_str());
            if mapped == Some(&Value::Null) {
                return false;
            }
            if level.as_str() == "xhigh" || level.as_str() == "max" {
                return mapped.is_some();
            }
            true
        })
        .map(|level| Value::String(level.clone()))
        .collect();
    pi_string_result(Value::Array(kept).to_string())
}

fn pi_op_is_namespace(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = match value.as_object() {
        Some(record) => {
            record.get("type") == Some(&Value::String("namespace".to_string()))
                && record.get("name").is_some_and(Value::is_string)
                && record
                    .get("tools")
                    .and_then(Value::as_array)
                    .is_some_and(|tools| {
                        tools.iter().all(|tool| {
                            tool.as_object().is_some_and(|entry| {
                                entry.get("type") == Some(&Value::String("function".to_string()))
                                    && entry.get("name").is_some_and(Value::is_string)
                                    && entry.get("inputSchema").is_some_and(Value::is_object)
                            })
                        })
                    })
        }
        None => false,
    };
    pi_string_result(if ok {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

fn pi_op_is_tool_result(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = match value.as_object() {
        Some(record) => {
            record.get("success").is_some_and(Value::is_boolean)
                && record
                    .get("contentItems")
                    .and_then(Value::as_array)
                    .is_some_and(|items| {
                        items.iter().all(|item| {
                            let Some(entry) = item.as_object() else {
                                return false;
                            };
                            let item_type = pi_text(entry, "type");
                            (item_type == "inputText"
                                && entry.get("text").is_some_and(Value::is_string))
                                || (item_type == "inputImage"
                                    && entry.get("imageUrl").is_some_and(Value::is_string))
                        })
                    })
        }
        None => false,
    };
    pi_string_result(if ok {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

fn pi_op_failure_cause(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = record.get("message").and_then(Value::as_str).unwrap_or("");
    if message.is_empty() {
        return pi_string_result("unknown".to_string());
    }
    let cause = pi_text(&record, "cause");
    if cause == "unknown" && record.get("stopMatches") == Some(&Value::Bool(true)) {
        pi_string_result("provider_unavailable".to_string())
    } else {
        pi_string_result(cause)
    }
}

fn pi_op_with_safe_model_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let safe = record.get("safe").cloned().unwrap_or(Value::Null);
    if record.get("applies") != Some(&Value::Bool(true)) {
        return pi_string_result(safe.to_string());
    }
    let Some(mut out) = safe.as_object().cloned() else {
        return pi_string_result(safe.to_string());
    };
    if let Some(text) = record.get("text").and_then(Value::as_str) {
        out.insert("text".to_string(), Value::String(text.to_string()));
    }
    if let Some(Value::Array(summary)) = record.get("summary") {
        out.insert("summary".to_string(), Value::Array(summary.clone()));
    }
    pi_string_result(Value::Object(out).to_string())
}

fn pi_op_with_own_ids(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let safe = record.get("safe").cloned().unwrap_or(Value::Null);
    let Some(mut out) = safe.as_object().cloned() else {
        return pi_string_result(safe.to_string());
    };
    if let Some(id) = record.get("id").and_then(Value::as_str) {
        out.insert("id".to_string(), Value::String(id.to_string()));
    }
    if let Some(item_id) = record.get("itemId").and_then(Value::as_str) {
        out.insert("itemId".to_string(), Value::String(item_id.to_string()));
    }
    if let Some(nested) = record.get("nestedId").and_then(Value::as_str)
        && let Some(item) = out.get("item").and_then(Value::as_object).cloned()
    {
        let mut next = item.clone();
        next.insert("id".to_string(), Value::String(nested.to_string()));
        out.insert("item".to_string(), Value::Object(next));
    }
    pi_string_result(Value::Object(out).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "piThinkingLevels" => pi_op_thinking_levels(&request),
        "isNamespaceShape" => pi_op_is_namespace(&request),
        "isToolResultShape" => pi_op_is_tool_result(&request),
        "piFailureCause" => pi_op_failure_cause(&request),
        "withSafeModelText" => pi_op_with_safe_model_text(&request),
        "withOwnIds" => pi_op_with_own_ids(&request),
        "refusalReason" => {
            let text = field_str(&request, "text").unwrap_or("").to_string();
            let limit = request
                .get("limit")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0) as usize;
            match pr_reason(&text, limit) {
                Some(reason) => string_result(reason),
                None => {
                    let mut out = Map::new();
                    out.insert("value".to_string(), Value::Null);
                    Ok(Value::Object(out))
                }
            }
        }

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_pi_refusal_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op() {
        assert!(run(json!({ "op": "__unknown__" })).is_err());
    }
}
