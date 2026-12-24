use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn boundary_before(text: &str, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    text[..index].chars().next_back().is_none_or(|ch| !is_word_char(ch))
}

fn boundary_after(text: &str, end: usize) -> bool {
    if end >= text.len() {
        return true;
    }
    text[end..].chars().next().is_none_or(|ch| !is_word_char(ch))
}

fn contains_bounded(text: &str, phrase: &str) -> bool {
    let mut start = 0usize;
    while let Some(offset) = text[start..].find(phrase) {
        let index = start + offset;
        let end = index + phrase.len();
        if boundary_before(text, index) && boundary_after(text, end) {
            return true;
        }
        start = index + 1;
    }
    false
}

fn strip_leading_underscore(method: &str) -> &str {
    method.strip_prefix('_').unwrap_or(method)
}

fn run_grok_retry(request: &Value) -> Option<Value> {
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    if strip_leading_underscore(method) != "x.ai/session_notification"
        || request.get("sessionUpdate").and_then(Value::as_str) != Some("retry_state")
        || request.get("type").and_then(Value::as_str) != Some("retrying")
    {
        return Some(json!({ "notice": null }));
    }
    let unreachable = match request.get("errorType").and_then(Value::as_str) {
        Some("api" | "idle_timeout" | "empty_response") => false,
        Some("http") => true,
        _ => return Some(json!({ "notice": null })),
    };
    let Some(session_id) = request.get("sessionId").and_then(Value::as_str) else {
        return Some(json!({ "notice": null }));
    };
    let (Some(attempt), Some(max_attempts)) = (
        request.get("attempt").and_then(Value::as_f64),
        request.get("maxAttempts").and_then(Value::as_f64),
    ) else {
        return Some(json!({ "notice": null }));
    };
    Some(json!({
        "notice": {
            "sessionId": session_id,
            "attempts": { "attempt": attempt, "maxAttempts": max_attempts },
            "unreachable": unreachable
        }
    }))
}

fn run_vibe_retry(request: &Value) -> Option<Value> {
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    if strip_leading_underscore(method) != "session/retrying" {
        return Some(json!({ "notice": null }));
    }
    let Some(session_id) = request.get("sessionId").and_then(Value::as_str) else {
        return Some(json!({ "notice": null }));
    };
    Some(json!({
        "notice": {
            "sessionId": session_id,
            "attempts": null,
            "unreachable": request.get("category").and_then(Value::as_str) == Some("connection")
        }
    }))
}

fn run_error_text(request: &Value) -> Option<Value> {
    if !request.get("isError").and_then(Value::as_bool).unwrap_or(false) {
        let raw = request.get("raw")?.as_str()?;
        return Some(json!({ "value": raw }));
    }
    let message = request.get("message").and_then(Value::as_str).unwrap_or("");
    let value = match request.get("dataJson").and_then(Value::as_str) {
        Some(data_json) => format!("{message} {data_json}"),
        None => message.to_string(),
    };
    Some(json!({ "value": value }))
}

fn shown_failure_detail(text: &str) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(199).collect();
    if chars.next().is_some() && chars.next().is_some() {
        format!("{head}\u{2026}")
    } else {
        text.to_string()
    }
}

fn last_provider_said(text: &str) -> Option<String> {
    let mut last: Option<String> = None;
    let mut start = 0usize;
    while let Some(offset) = text[start..].find("Provider said: ") {
        let index = start + offset;
        if index == 0 || text[..index].ends_with('\n') {
            let capture_start = index + "Provider said: ".len();
            let capture_end = text[capture_start..]
                .find('\n')
                .map_or(text.len(), |end| capture_start + end);
            let capture = &text[capture_start..capture_end];
            if !capture.is_empty() {
                let trimmed = capture.trim_matches(is_js_whitespace);
                last = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
            }
        }
        start = index + 1;
    }
    last
}

fn run_hermes_provider_reason(request: &Value) -> Option<Value> {
    let data_message = request.get("dataMessage").and_then(Value::as_str);
    let answer = request.get("answer")?.as_str()?;
    let value = data_message
        .and_then(last_provider_said)
        .or_else(|| last_provider_said(answer));
    let plan_candidate = if value.is_none() {
        let trimmed_end = answer.trim_end_matches(is_js_whitespace);
        let last = trimmed_end.rsplit('\n').next().unwrap_or("");
        Some(last.trim_matches(is_js_whitespace).to_string())
    } else {
        None
    };
    Some(json!({ "value": value, "planCandidate": plan_candidate }))
}

fn run_copilot_turn_failure(request: &Value) -> Option<Value> {
    let detail = request.get("detail")?.as_str()?;
    if contains_bounded(detail, "Add a payment method to continue")
        || contains_bounded(detail, "exceeded your monthly quota")
    {
        return Some(json!({ "value": request.get("planText")?.as_str()? }));
    }
    if contains_bounded(detail, "missing_finish_reason") {
        return Some(json!({ "value": request.get("incompleteText")?.as_str()? }));
    }
    if detail.contains("\"thinking.type.enabled\" is not supported for this model") {
        return Some(json!({ "value": request.get("thinkingText")?.as_str()? }));
    }
    Some(json!({ "value": detail }))
}

fn run_grok_turn_failure(request: &Value) -> Option<Value> {
    let detail = request.get("detail")?.as_str()?;
    if !request
        .get("isRequestError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Some(json!({ "value": detail }));
    }
    let value = match request.get("cause").and_then(Value::as_str) {
        Some("network") => request.get("connText")?.as_str()?,
        Some("provider_unavailable" | "timeout") => request.get("svcText")?.as_str()?,
        _ => detail,
    };
    Some(json!({ "value": value }))
}

fn run_hermes_failure_cause(request: &Value) -> Option<Value> {
    if !request
        .get("admitted")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Some(json!({ "value": null }));
    }
    let named = match request.get("failureReason").and_then(Value::as_str) {
        Some("auth" | "auth_permanent") => Some("authentication"),
        Some("billing") => Some("billing"),
        Some("rate_limit" | "upstream_rate_limit") => Some("rate_limit"),
        Some("overloaded" | "server_error") => Some("provider_unavailable"),
        Some("timeout") => Some("timeout"),
        _ => None,
    };
    if let Some(code) = named {
        return Some(json!({ "value": code }));
    }
    if request.get("reasonText").and_then(Value::as_str).is_some()
        && request
            .get("planLimit")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return Some(json!({ "value": "usage_limit" }));
    }
    let cause = request
        .get("classified")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let value = if cause == "unknown" { None } else { Some(cause) };
    Some(json!({ "value": value }))
}

fn has_digits_colon_prefix(text: &str) -> bool {
    let mut end = 0usize;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    end > 0 && text[end..].starts_with(':')
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "grokRetry" => run_grok_retry(request),
        "vibeRetry" => run_vibe_retry(request),
        "errorText" => run_error_text(request),
        "shownFailureDetail" => Some(json!({
            "value": shown_failure_detail(request.get("text")?.as_str()?)
        })),
        "hermesProviderReason" => run_hermes_provider_reason(request),
        "copilotTurnFailure" => run_copilot_turn_failure(request),
        "grokTurnFailure" => run_grok_turn_failure(request),
        "hermesFailureCause" => run_hermes_failure_cause(request),
        "kimiStartsTask" => {
            let tool_call_id = request.get("toolCallId").and_then(Value::as_str).unwrap_or("");
            let started = has_digits_colon_prefix(tool_call_id)
                && request
                    .get("isRecord")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                && (request
                    .get("runInBackground")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || request
                        .get("hasTaskId")
                        .and_then(Value::as_bool)
                        .unwrap_or(false));
            Some(json!({ "value": started }))
        }
        "refusalCause" => {
            let is_refusal = request
                .get("isRefusal")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(json!({ "value": if is_refusal { Some("unknown") } else { None } }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_acp_flavor_v1(input: *const c_char) -> *mut c_char {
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
    fn parses_grok_and_vibe_retry_notices() {
        let grok = handle(&json!({
            "op": "grokRetry",
            "method": "_x.ai/session_notification",
            "sessionId": "s1",
            "sessionUpdate": "retry_state",
            "type": "retrying",
            "errorType": "http",
            "attempt": 2,
            "maxAttempts": 5
        }))
        .unwrap();
        assert_eq!(grok["notice"]["unreachable"], true);
        assert_eq!(grok["notice"]["attempts"]["attempt"], 2.0);

        let vibe = handle(&json!({
            "op": "vibeRetry",
            "method": "session/retrying",
            "sessionId": "s2",
            "category": "connection"
        }))
        .unwrap();
        assert_eq!(vibe["notice"]["unreachable"], true);
    }

    #[test]
    fn truncates_failure_detail_and_extracts_hermes_provider_reason() {
        let long = "a".repeat(250);
        let detail = handle(&json!({ "op": "shownFailureDetail", "text": long })).unwrap();
        assert_eq!(detail["value"].as_str().unwrap().chars().count(), 200);
        assert!(detail["value"].as_str().unwrap().ends_with('\u{2026}'));

        let reason = handle(&json!({
            "op": "hermesProviderReason",
            "dataMessage": null,
            "answer": "line1\nProvider said: rate limit hit\n"
        }))
        .unwrap();
        assert_eq!(reason["value"], "rate limit hit");
    }

    #[test]
    fn classifies_copilot_grok_kimi_and_refusal() {
        assert_eq!(
            handle(&json!({
                "op": "copilotTurnFailure",
                "detail": "Error: exceeded your monthly quota!",
                "planText": "PLAN",
                "incompleteText": "INC",
                "thinkingText": "THINK"
            }))
            .unwrap(),
            json!({ "value": "PLAN" })
        );
        assert_eq!(
            handle(&json!({
                "op": "kimiStartsTask",
                "toolCallId": "12:call",
                "isRecord": true,
                "runInBackground": true,
                "hasTaskId": false
            }))
            .unwrap(),
            json!({ "value": true })
        );
        assert_eq!(
            handle(&json!({ "op": "refusalCause", "isRefusal": true })).unwrap(),
            json!({ "value": "unknown" })
        );
    }
}
