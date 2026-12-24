use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn required_count(request: &Value, field: &str) -> Result<i64, String> {
    let value = match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if value < 0 {
        return Err(invalid());
    }
    Ok(value)
}

fn trim_ascii(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
}

fn mutation_tool_op(request: &Value) -> Result<Value, String> {
    let value = required_string(request, "value")?;
    let is_tool = matches!(value.as_str(), "publish_site" | "replace_site" | "delete_site");
    let mut result = Map::new();
    result.insert("isTool".to_string(), Value::Bool(is_tool));
    Ok(Value::Object(result))
}

fn action_for_tool_op(request: &Value) -> Result<Value, String> {
    let tool = required_string(request, "tool")?;
    let action = match tool.as_str() {
        "publish_site" => "publish",
        "replace_site" => "replace",
        _ => "delete",
    };
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(result))
}

fn tool_for_action_op(request: &Value) -> Result<Value, String> {
    let action = required_string(request, "action")?;
    let tool = match action.as_str() {
        "publish" => "publish_site",
        "replace" => "replace_site",
        _ => "delete_site",
    };
    let mut result = Map::new();
    result.insert("tool".to_string(), Value::String(tool.to_string()));
    Ok(Value::Object(result))
}

fn event_ids_op(request: &Value) -> Result<Value, String> {
    let operation_id = required_string(request, "operationId")?;
    let status = required_string(request, "status")?;
    let agent_id = optional_string(request, "agentId")?;
    let mut result = Map::new();
    result.insert(
        "messageId".to_string(),
        Value::String(format!("hosted-site-event:{operation_id}:{status}")),
    );
    result.insert(
        "commandId".to_string(),
        agent_id.map_or(Value::Null, |agent| {
            Value::String(format!("hosted-site-event:{agent}:{operation_id}:{status}"))
        }),
    );
    Ok(Value::Object(result))
}

fn event_details_op(request: &Value) -> Result<Value, String> {
    let title_raw = required_string(request, "title")?;
    let hostname_raw = required_string(request, "hostname")?;
    let url_raw = required_string(request, "url")?;
    let site_id_raw = required_string(request, "siteId")?;
    let marker = optional_string(request, "markerHostname")?;
    let url_valid = required_bool(request, "urlValid")?;
    let identifier_limit = required_count(request, "identifierLimit")?;
    let trimmed_title = trim_ascii(&title_raw);
    let trimmed_hostname = trim_ascii(&hostname_raw);
    let title_source: &str = if !trimmed_title.is_empty() {
        trimmed_title
    } else if !trimmed_hostname.is_empty() {
        trimmed_hostname
    } else {
        "Hosted site"
    };
    let sliced: String = title_source.chars().take(120).collect();
    let trimmed_sliced = trim_ascii(&sliced);
    let title = if trimmed_sliced.is_empty() {
        "Hosted site".to_string()
    } else {
        trimmed_sliced.to_string()
    };
    let hostname_out: Option<String> = if marker.is_some() && url_valid {
        marker.clone()
    } else {
        None
    };
    let url_out: Option<String> = if hostname_out.is_some() {
        Some(url_raw)
    } else {
        None
    };
    let site_id_out: Option<String> = {
        let trimmed = trim_ascii(&site_id_raw).to_string();
        if !trimmed.is_empty() && (site_id_raw.len() as i64) <= identifier_limit {
            Some(trimmed)
        } else {
            None
        }
    };
    let mut details = Map::new();
    details.insert(
        "siteId".to_string(),
        site_id_out.map_or(Value::Null, Value::String),
    );
    details.insert("title".to_string(), Value::String(title));
    details.insert(
        "hostname".to_string(),
        hostname_out.map_or(Value::Null, Value::String),
    );
    details.insert("url".to_string(), url_out.map_or(Value::Null, Value::String));
    let mut result = Map::new();
    result.insert("details".to_string(), Value::Object(details));
    Ok(Value::Object(result))
}

fn hse_op_flush_terminal_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let durable_after = flag("recordOk") || flag("tryRecordOk");
    let mut out = Map::new();
    out.insert(
        "deletePending".to_string(),
        Value::Bool(flag("tryRecordOk")),
    );
    out.insert("deliver".to_string(), Value::Bool(durable_after));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn hse_op_reconcile_skip_flags(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut pending: Vec<(String, String)> = Vec::new();
    if let Some(pairs) = record.get("pendingPairs").and_then(Value::as_array) {
        for pair in pairs {
            pending.push((
                pair.get("agentId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                pair.get("operationId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ));
        }
    }
    let mut skip_flags: Vec<Value> = Vec::new();
    if let Some(events) = record.get("events").and_then(Value::as_array) {
        for event in events {
            let agent_id = event.get("agentId").and_then(Value::as_str).unwrap_or("");
            let operation_id = event
                .get("operationId")
                .and_then(Value::as_str)
                .unwrap_or("");
            let skip = pending
                .iter()
                .any(|(pending_agent, pending_operation)| {
                    pending_agent == agent_id && pending_operation == operation_id
                });
            skip_flags.push(Value::Bool(skip));
        }
    }
    let mut out = Map::new();
    out.insert("skipFlags".to_string(), Value::Array(skip_flags));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "flushTerminalDecision" => hse_op_flush_terminal_decision(&request),
        "reconcileSkipFlags" => hse_op_reconcile_skip_flags(&request),
        "mutationTool" => mutation_tool_op(&request),
        "actionForTool" => action_for_tool_op(&request),
        "toolForAction" => tool_for_action_op(&request),
        "eventIds" => event_ids_op(&request),
        "eventDetails" => event_details_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_hosted_site_events_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
