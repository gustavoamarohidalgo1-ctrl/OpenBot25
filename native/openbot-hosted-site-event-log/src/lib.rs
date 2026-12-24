use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_map_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    match record.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn bool_result(name: &str, value: bool) -> Value {
    let mut result = Map::new();
    result.insert(name.to_string(), Value::Bool(value));
    Value::Object(result)
}

fn resolved_agent_id(record: &Map<String, Value>) -> Option<String> {
    let primary = record.get("agentId");
    let value = match primary {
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

fn pending_fields_op(request: &Value) -> Result<Value, String> {
    let value = match request.get("value") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Ok(bool_result("ok", false)),
    };
    let Some(agent_id) = resolved_agent_id(&value) else {
        return Ok(bool_result("ok", false));
    };
    let fields_ok = non_empty_string(&value, "threadId")
        && non_empty_string(&value, "turnId")
        && plain_string(&value, "operationId")
        && string_in(&value, "action", &["publish", "replace", "delete"])
        && string_in(
            &value,
            "status",
            &["succeeded", "failed", "interrupted", "cancelled"],
        )
        && matches!(value.get("details"), Some(Value::Object(_)))
        && plain_string(&value, "markerCommandId")
        && plain_string(&value, "createdAt");
    if !fields_ok {
        return Ok(bool_result("ok", false));
    }
    let operation_id = required_map_string(&value, "operationId")?;
    let status = required_map_string(&value, "status")?;
    let marker = required_map_string(&value, "markerCommandId")?;
    let expected = format!("hosted-site-event:{agent_id}:{operation_id}:{status}");
    Ok(bool_result("ok", marker == expected))
}

fn active_fields_op(request: &Value) -> Result<Value, String> {
    let value = match request.get("value") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Ok(bool_result("ok", false)),
    };
    if resolved_agent_id(&value).is_none() {
        return Ok(bool_result("ok", false));
    }
    let event_ok = match value.get("event") {
        Some(Value::Object(event)) => {
            string_in(event, "action", &["publish", "replace", "delete"])
                && matches!(event.get("status"), Some(Value::String(text)) if text == "running")
                && plain_string(event, "operationId")
        }
        _ => false,
    };
    let ok = non_empty_string(&value, "threadId")
        && non_empty_string(&value, "turnId")
        && plain_string(&value, "createdAt")
        && event_ok;
    Ok(bool_result("ok", ok))
}

fn pending_command_id_op(request: &Value) -> Result<Value, String> {
    let agent_id = required_string(request, "agentId")?;
    let operation_id = required_string(request, "operationId")?;
    let status = required_string(request, "status")?;
    let mut result = Map::new();
    result.insert(
        "id".to_string(),
        Value::String(format!(
            "hosted-site-terminal-pending:{agent_id}:{operation_id}:{status}"
        )),
    );
    Ok(Value::Object(result))
}

fn active_command_id_op(request: &Value) -> Result<Value, String> {
    let agent_id = required_string(request, "agentId")?;
    let operation_id = required_string(request, "operationId")?;
    let mut result = Map::new();
    result.insert(
        "id".to_string(),
        Value::String(format!("hosted-site-active:{agent_id}:{operation_id}")),
    );
    Ok(Value::Object(result))
}


fn text_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_identifier(value: &Value) -> bool {
    matches!(value, Value::String(text) if !text.is_empty() && utf16_len(text) <= 128)
}

fn valid_hostname(value: &str) -> bool {
    let len = utf16_len(value);
    if len == 0 || len > 253 {
        return false;
    }
    if value.to_lowercase() != value {
        return false;
    }
    if !value.ends_with(".openbot.site") || value.contains('%') {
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
            if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
                return false;
            }
            match text.parse::<u32>() {
                Ok(parsed) => {
                    if (scheme == "https" && parsed == 443) || (scheme == "http" && parsed == 80) {
                        None
                    } else {
                        Some(parsed)
                    }
                }
                Err(_) => return false,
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
    let title = record.get("title")?;
    let Value::String(title) = title else {
        return None;
    };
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
    details.insert("title".to_string(), Value::String(title.clone()));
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

fn pending_terminal_event_op(request: &Value) -> Result<Value, String> {
    let null_result = || text_result("null".to_string());
    let Some(value) = request.get("value").and_then(Value::as_object) else {
        return null_result();
    };
    let Some(agent_id) = resolved_agent_id(value) else {
        return null_result();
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
        return null_result();
    }
    let operation_id = required_map_string(value, "operationId")?;
    let status = required_map_string(value, "status")?;
    let action = required_map_string(value, "action")?;
    let marker = required_map_string(value, "markerCommandId")?;
    if marker != format!("hosted-site-event:{agent_id}:{operation_id}:{status}") {
        return null_result();
    }
    let Some(details_record) = value.get("details").and_then(Value::as_object) else {
        return null_result();
    };
    let Some(details) = validated_details(details_record) else {
        return null_result();
    };
    if !details_match_event(&action, &status, &details) {
        return null_result();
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
    out.insert("operationId".to_string(), Value::String(operation_id));
    out.insert("action".to_string(), Value::String(action));
    out.insert("status".to_string(), Value::String(status));
    out.insert("details".to_string(), details);
    out.insert("markerCommandId".to_string(), Value::String(marker));
    out.insert(
        "createdAt".to_string(),
        value.get("createdAt").cloned().unwrap_or(Value::Null),
    );
    text_result(Value::Object(out).to_string())
}

fn active_conversation_event_op(request: &Value) -> Result<Value, String> {
    let null_result = || text_result("null".to_string());
    let Some(value) = request.get("value").and_then(Value::as_object) else {
        return null_result();
    };
    let Some(agent_id) = resolved_agent_id(value) else {
        return null_result();
    };
    if !non_empty_string(value, "threadId")
        || !non_empty_string(value, "turnId")
        || !plain_string(value, "createdAt")
    {
        return null_result();
    }
    let Some(event) = value.get("event").and_then(Value::as_object) else {
        return null_result();
    };
    if !string_in(event, "action", &["publish", "replace", "delete"])
        || !matches!(event.get("status"), Some(Value::String(text)) if text == "running")
        || !plain_string(event, "operationId")
    {
        return null_result();
    }
    let operation_id = required_map_string(event, "operationId")?;
    let action = required_map_string(event, "action")?;
    if !is_identifier(&Value::String(operation_id.clone())) || operation_id.contains(':') {
        return null_result();
    }
    let Some(details) = validated_details(event) else {
        return null_result();
    };
    if !details_match_event(&action, "running", &details) {
        return null_result();
    }
    let mut event_out = details.as_object().cloned().unwrap_or_default();
    event_out.insert("action".to_string(), Value::String(action));
    event_out.insert("status".to_string(), Value::String("running".to_string()));
    event_out.insert("operationId".to_string(), Value::String(operation_id));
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
    text_result(Value::Object(out).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pendingFields" => pending_fields_op(&request),
        "pendingTerminalEvent" => pending_terminal_event_op(&request),
        "activeConversationEvent" => active_conversation_event_op(&request),
        "activeFields" => active_fields_op(&request),
        "pendingCommandId" => pending_command_id_op(&request),
        "activeCommandId" => active_command_id_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_hosted_site_event_log_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_hosted_site_event_log_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
