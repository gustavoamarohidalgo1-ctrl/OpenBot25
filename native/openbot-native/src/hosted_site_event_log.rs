use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn resolved_agent_id(record: &Map<String, Value>) -> Option<String> {
    let value = match record.get("agentId") {
        Some(Value::Null) | None => record.get("botId"),
        Some(other) => Some(other),
    };
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn non_empty_string(record: &Map<String, Value>, field: &str) -> bool {
    matches!(record.get(field), Some(Value::String(text)) if !text.is_empty())
}

fn plain_string(record: &Map<String, Value>, field: &str) -> bool {
    matches!(record.get(field), Some(Value::String(_)))
}

fn string_in(record: &Map<String, Value>, field: &str, allowed: &[&str]) -> bool {
    match record.get(field) {
        Some(Value::String(text)) => allowed.contains(&text.as_str()),
        _ => false,
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_identifier(value: &Value) -> bool {
    matches!(value, Value::String(text) if !text.is_empty() && utf16_len(text) <= 128)
}

fn valid_hostname(value: &str) -> bool {
    let len = utf16_len(value);
    if len == 0 || len > 253 || value.to_lowercase() != value || !value.ends_with(".openbot.site") || value.contains('%')
    {
        return false;
    }
    value.split('.').all(|label| {
        !label.is_empty()
            && label
                .chars()
                .all(|c| c > ' ' && !matches!(c, '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'))
    })
}

fn valid_event_url(value: &str, hostname: Option<&str>) -> bool {
    if utf16_len(value) > 8192 {
        return false;
    }
    let Some(hostname) = hostname else {
        return false;
    };
    if !valid_hostname(hostname) {
        return false;
    }
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    let scheme = scheme.to_lowercase();
    if scheme != "https" && scheme != "http" {
        return false;
    }
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    if !(tail.is_empty() || tail == "/") {
        return false;
    }
    let hostport = match authority.rfind('@') {
        Some(at) => {
            let userinfo = &authority[..at];
            if !(userinfo.is_empty() || userinfo == ":") {
                return false;
            }
            &authority[at + 1..]
        }
        None => authority,
    };
    let (host, port_raw) = match hostport.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (hostport, None),
    };
    let port: Option<u32> = match port_raw {
        None | Some("") => None,
        Some(text) => {
            if !text.chars().all(|c| c.is_ascii_digit()) {
                return false;
            }
            let Ok(parsed) = text.parse::<u32>() else {
                return false;
            };
            if (scheme == "https" && parsed == 443) || (scheme == "http" && parsed == 80) {
                None
            } else {
                Some(parsed)
            }
        }
    };
    let host_lower = host.to_lowercase();
    if scheme == "https" {
        return port.is_none() && host_lower == hostname;
    }
    let Some(port) = port else {
        return false;
    };
    let label = &hostname[..hostname.len() - ".openbot.site".len()];
    (1024..=65535).contains(&port) && host_lower == format!("{label}.openbot.localhost")
}

fn validated_details(record: &Map<String, Value>) -> Option<Value> {
    let site_id = record.get("siteId")?;
    if !site_id.is_null() && !is_identifier(site_id) {
        return None;
    }
    let title = record.get("title")?.as_str()?;
    if utf16_len(title) > 120 || title.trim().is_empty() {
        return None;
    }
    let hostname = record.get("hostname")?;
    let hostname_text: Option<String> = match hostname {
        Value::Null => None,
        Value::String(text) if valid_hostname(text) => Some(text.clone()),
        _ => return None,
    };
    let url = record.get("url")?;
    match url {
        Value::Null => {}
        Value::String(text) if valid_event_url(text, hostname_text.as_deref()) => {}
        _ => return None,
    }
    if hostname_text.is_none() && !url.is_null() {
        return None;
    }
    let mut details = Map::new();
    details.insert("siteId".to_string(), site_id.clone());
    details.insert("title".to_string(), Value::String(title.to_string()));
    details.insert("hostname".to_string(), hostname.clone());
    details.insert("url".to_string(), url.clone());
    Some(Value::Object(details))
}

fn details_match_event(action: &str, status: &str, details: &Value) -> bool {
    let is_null = |key: &str| details.get(key).is_none_or(Value::is_null);
    if action == "publish" && status != "succeeded" {
        is_null("siteId") && is_null("hostname") && is_null("url")
    } else {
        !is_null("siteId")
    }
}

fn pending_terminal_event(value: Option<&Value>) -> String {
    let Some(value) = value.and_then(Value::as_object) else {
        return "null".to_string();
    };
    let Some(agent_id) = resolved_agent_id(value) else {
        return "null".to_string();
    };
    let fields_ok = non_empty_string(value, "threadId")
        && non_empty_string(value, "turnId")
        && plain_string(value, "operationId")
        && string_in(value, "action", &["publish", "replace", "delete"])
        && string_in(value, "status", &["succeeded", "failed", "interrupted", "cancelled"])
        && matches!(value.get("details"), Some(Value::Object(_)))
        && plain_string(value, "markerCommandId")
        && plain_string(value, "createdAt");
    if !fields_ok {
        return "null".to_string();
    }
    let Some(operation_id) = value.get("operationId").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(status) = value.get("status").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(action) = value.get("action").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(marker) = value.get("markerCommandId").and_then(Value::as_str) else {
        return "null".to_string();
    };
    if marker != format!("hosted-site-event:{agent_id}:{operation_id}:{status}") {
        return "null".to_string();
    }
    let Some(details_record) = value.get("details").and_then(Value::as_object) else {
        return "null".to_string();
    };
    let Some(details) = validated_details(details_record) else {
        return "null".to_string();
    };
    if !details_match_event(action, status, &details) {
        return "null".to_string();
    }
    let mut out = Map::new();
    out.insert("agentId".to_string(), Value::String(agent_id));
    out.insert(
        "threadId".to_string(),
        value.get("threadId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "turnId".to_string(),
        value.get("turnId").cloned().unwrap_or(Value::Null),
    );
    out.insert("operationId".to_string(), Value::String(operation_id.to_string()));
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert("status".to_string(), Value::String(status.to_string()));
    out.insert("details".to_string(), details);
    out.insert("markerCommandId".to_string(), Value::String(marker.to_string()));
    out.insert(
        "createdAt".to_string(),
        value.get("createdAt").cloned().unwrap_or(Value::Null),
    );
    Value::Object(out).to_string()
}

fn active_conversation_event(value: Option<&Value>) -> String {
    let Some(value) = value.and_then(Value::as_object) else {
        return "null".to_string();
    };
    let Some(agent_id) = resolved_agent_id(value) else {
        return "null".to_string();
    };
    if !non_empty_string(value, "threadId")
        || !non_empty_string(value, "turnId")
        || !plain_string(value, "createdAt")
    {
        return "null".to_string();
    }
    let Some(event) = value.get("event").and_then(Value::as_object) else {
        return "null".to_string();
    };
    if !string_in(event, "action", &["publish", "replace", "delete"])
        || !matches!(event.get("status"), Some(Value::String(text)) if text == "running")
        || !plain_string(event, "operationId")
    {
        return "null".to_string();
    }
    let Some(operation_id) = event.get("operationId").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(action) = event.get("action").and_then(Value::as_str) else {
        return "null".to_string();
    };
    if !is_identifier(&Value::String(operation_id.to_string())) || operation_id.contains(':') {
        return "null".to_string();
    }
    let Some(details) = validated_details(event) else {
        return "null".to_string();
    };
    if !details_match_event(action, "running", &details) {
        return "null".to_string();
    }
    let mut event_out = details.as_object().cloned().unwrap_or_default();
    event_out.insert("action".to_string(), Value::String(action.to_string()));
    event_out.insert("status".to_string(), Value::String("running".to_string()));
    event_out.insert("operationId".to_string(), Value::String(operation_id.to_string()));
    let mut out = Map::new();
    out.insert("agentId".to_string(), Value::String(agent_id));
    out.insert(
        "threadId".to_string(),
        value.get("threadId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "turnId".to_string(),
        value.get("turnId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "createdAt".to_string(),
        value.get("createdAt").cloned().unwrap_or(Value::Null),
    );
    out.insert("event".to_string(), Value::Object(event_out));
    Value::Object(out).to_string()
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "pendingCommandId" => {
            let agent_id = record.get("agentId")?.as_str()?;
            let operation_id = record.get("operationId")?.as_str()?;
            let status = record.get("status")?.as_str()?;
            result.insert(
                "id".to_string(),
                Value::String(format!(
                    "hosted-site-terminal-pending:{agent_id}:{operation_id}:{status}"
                )),
            );
        }
        "activeCommandId" => {
            let agent_id = record.get("agentId")?.as_str()?;
            let operation_id = record.get("operationId")?.as_str()?;
            result.insert(
                "id".to_string(),
                Value::String(format!("hosted-site-active:{agent_id}:{operation_id}")),
            );
        }
        "pendingTerminalEvent" => {
            result.insert(
                "value".to_string(),
                Value::String(pending_terminal_event(record.get("value"))),
            );
        }
        "activeConversationEvent" => {
            result.insert(
                "value".to_string(),
                Value::String(active_conversation_event(record.get("value"))),
            );
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_hosted_site_event_log_v1(input: *const c_char) -> *mut c_char {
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
    fn validates_utf8_pending_and_active_hosted_site_events() {
        let pending = dispatch(&serde_json::json!({
            "op": "pendingTerminalEvent",
            "value": {
                "agentId": "ag-1",
                "threadId": "th-1",
                "turnId": "tu-1",
                "operationId": "op-1",
                "action": "publish",
                "status": "succeeded",
                "details": {
                    "siteId": "site-1",
                    "title": "Mi Sitio Café",
                    "hostname": "demo.openbot.site",
                    "url": "https://demo.openbot.site/"
                },
                "markerCommandId": "hosted-site-event:ag-1:op-1:succeeded",
                "createdAt": "2026-12-13T00:00:00Z"
            }
        }))
        .unwrap();
        let parsed: Value = serde_json::from_str(pending["value"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["details"]["title"], "Mi Sitio Café");

        let cmd = dispatch(&serde_json::json!({
            "op": "activeCommandId",
            "agentId": "ag-1",
            "operationId": "op-1"
        }))
        .unwrap();
        assert_eq!(cmd["id"], "hosted-site-active:ag-1:op-1");
    }
}
