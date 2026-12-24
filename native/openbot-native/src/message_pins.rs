use crate::utf16_text::{is_js_space, utf16_head};
use serde_json::{Map, Value, json};
use std::ffi::CStr;
use std::ffi::c_char;

const TEXT_LIMIT: usize = 1000;
const THREAD_TITLE_LIMIT: usize = 120;
const NAME_LIMIT: usize = 120;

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

fn required_count(request: &Value, field: &str) -> Result<usize, String> {
    let value = match request.get(field) {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    usize::try_from(value).map_err(|_| invalid())
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn trim_ascii(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn slice_chars(text: &str, limit: usize) -> String {
    utf16_head(text, limit).to_string()
}

fn can_pin_op(request: &Value) -> Result<Value, String> {
    let author = required_string(request, "author")?;
    let status = required_string(request, "status")?;
    let can_pin = author != "system" && status != "streaming";
    let mut result = Map::new();
    result.insert("canPin".to_string(), Value::Bool(can_pin));
    Ok(Value::Object(result))
}

fn write_decision_op(request: &Value) -> Result<Value, String> {
    let pinned = required_bool(request, "pinned")?;
    let current_kind = required_string(request, "currentKind")?;
    let pinner_kind = required_string(request, "pinnerKind")?;
    let can_pin = required_bool(request, "canPin")?;
    let at_limit = required_bool(request, "atLimit")?;
    let action = if !pinned {
        if current_kind == "none" {
            "noop"
        } else if pinner_kind == "agent" && current_kind == "person" {
            "refusePerson"
        } else {
            "unpin"
        }
    } else if !can_pin {
        "refuseNotFound"
    } else if current_kind != "none" {
        "noop"
    } else if at_limit {
        "refuseLimit"
    } else {
        "pin"
    };
    let mut result = Map::new();
    let refusal = match action {
        "refusePerson" => Value::from("pinned-by-person"),
        "refuseNotFound" => Value::from("not-found"),
        "refuseLimit" => Value::from("limit"),
        _ => Value::Null,
    };
    result.insert("action".to_string(), Value::String(action.to_string()));
    result.insert("refusal".to_string(), refusal);
    Ok(Value::Object(result))
}

fn sender_value(record: &Map<String, Value>, name_limit: usize) -> Option<Value> {
    let id = match record.get("id") {
        Some(Value::String(text)) => text.clone(),
        _ => return None,
    };
    let name = match record.get("name") {
        Some(Value::String(text)) => text.clone(),
        _ => return None,
    };
    let mut sender = Map::new();
    sender.insert("id".to_string(), Value::String(id));
    sender.insert(
        "name".to_string(),
        Value::String(slice_chars(&name, name_limit)),
    );
    Some(Value::Object(sender))
}

fn pinned_message_op(request: &Value) -> Result<Value, String> {
    let message_id = required_string(request, "messageId")?;
    let author = required_string(request, "author")?;
    let text_raw = required_string(request, "text")?;
    let attachment_names = string_list(request, "attachmentNames")?;
    let sender_agent_id = optional_string(request, "senderAgentId")?;
    let sender_member = match request.get("senderMember") {
        Some(Value::Null) => None,
        Some(Value::Object(record)) => Some(record.clone()),
        _ => return Err(invalid()),
    };
    let created_at = required_string(request, "createdAt")?;
    let pinned_at = required_string(request, "pinnedAt")?;
    let pinner_kind = required_string(request, "pinnerKind")?;
    let pinner_agent_id = optional_string(request, "pinnerAgentId")?;
    let pinner_sender = match request.get("pinnerSender") {
        Some(Value::Null) => None,
        Some(Value::Object(record)) => Some(record.clone()),
        _ => return Err(invalid()),
    };
    let thread_task_id = optional_string(request, "threadTaskId")?;
    let thread_title = optional_string(request, "threadTitle")?;
    let text_limit = required_count(request, "textLimit")?;
    let title_limit = required_count(request, "threadTitleLimit")?;
    let name_limit = required_count(request, "nameLimit")?;
    let from_person = author == "user" && sender_agent_id.is_none();
    let trimmed = trim_ascii(&text_raw);
    let text = if !trimmed.is_empty() {
        trimmed.to_string()
    } else {
        attachment_names.join(", ")
    };
    let pinned_by = if pinner_kind == "person" {
        if let Some(sender_record) = &pinner_sender {
            let sender = sender_value(sender_record, name_limit).ok_or_else(invalid)?;
            let mut pinner = Map::new();
            pinner.insert("kind".to_string(), Value::String("person".to_string()));
            pinner.insert("sender".to_string(), sender);
            Value::Object(pinner)
        } else {
            let mut pinner = Map::new();
            pinner.insert("kind".to_string(), Value::String("person".to_string()));
            pinner.insert("sender".to_string(), Value::Null);
            Value::Object(pinner)
        }
    } else {
        let mut pinner = Map::new();
        pinner.insert("kind".to_string(), Value::String(pinner_kind.clone()));
        pinner.insert(
            "agentId".to_string(),
            pinner_agent_id.clone().map_or(Value::Null, Value::String),
        );
        Value::Object(pinner)
    };
    let sender_out = if from_person {
        match &sender_member {
            Some(record) => sender_value(record, name_limit).ok_or_else(invalid)?,
            None => Value::Null,
        }
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("messageId".to_string(), Value::String(message_id));
    result.insert(
        "taskId".to_string(),
        thread_task_id.map_or(Value::Null, Value::String),
    );
    result.insert(
        "threadTitle".to_string(),
        thread_title.map_or(Value::Null, |title| {
            Value::String(slice_chars(&title, title_limit))
        }),
    );
    result.insert("pinnedAt".to_string(), Value::String(pinned_at));
    result.insert("pinnedBy".to_string(), pinned_by);
    result.insert(
        "author".to_string(),
        Value::String(if author == "user" { "user" } else { "agent" }.to_string()),
    );
    result.insert("sender".to_string(), sender_out);
    result.insert(
        "senderAgentId".to_string(),
        sender_agent_id.map_or(Value::Null, Value::String),
    );
    result.insert("createdAt".to_string(), Value::String(created_at));
    result.insert(
        "text".to_string(),
        Value::String(slice_chars(&text, text_limit)),
    );
    Ok(Value::Object(result))
}

fn required_field(record: &Value, field: &str) -> Result<Value, String> {
    record.get(field).cloned().ok_or_else(invalid)
}

fn listed_pin(entry: &Value) -> Result<Option<Value>, String> {
    let message = entry.get("message").ok_or_else(invalid)?;
    let can_pin = can_pin_op(message)?;
    if can_pin.get("canPin") != Some(&Value::Bool(true)) {
        return Ok(None);
    }
    let pinned_by = entry.get("pinnedBy").ok_or_else(invalid)?;
    let attachment_names = match message.get("attachments").and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .map(|item| required_string(item, "name").map(Value::String))
            .collect::<Result<Vec<Value>, String>>()?,
        None => Vec::new(),
    };
    let optional = |record: &Value, field: &str| record.get(field).cloned().unwrap_or(Value::Null);
    let thread = optional(entry, "thread");
    pinned_message_op(&json!({
        "messageId": required_field(message, "id")?,
        "author": required_field(message, "author")?,
        "text": required_field(message, "text")?,
        "attachmentNames": attachment_names,
        "senderAgentId": optional(message, "senderAgentId"),
        "senderMember": optional(message, "senderMember"),
        "createdAt": required_field(message, "createdAt")?,
        "pinnedAt": required_field(entry, "pinnedAt")?,
        "pinnerKind": required_field(pinned_by, "kind")?,
        "pinnerAgentId": optional(pinned_by, "agentId"),
        "pinnerSender": optional(pinned_by, "sender"),
        "threadTaskId": optional(&thread, "taskId"),
        "threadTitle": optional(&thread, "title"),
        "textLimit": TEXT_LIMIT,
        "threadTitleLimit": THREAD_TITLE_LIMIT,
        "nameLimit": NAME_LIMIT,
    }))
    .map(Some)
}

fn list_pins_op(request: &Value) -> Result<Value, String> {
    let entries = request.get("pins").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut pins: Vec<Value> = Vec::with_capacity(entries.len());
    for entry in entries {
        pins.extend(listed_pin(entry)?);
    }
    Ok(json!({ "value": pins }))
}

fn mp_op_pins_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent_thread_id = record
        .get("agentThreadId")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let mut pins: Vec<Value> = Vec::new();
    if record.get("agentFound") == Some(&Value::Bool(true))
        && let Some(entries) = record.get("pins").and_then(Value::as_array) {
            for entry in entries {
                if entry.get("canPin") != Some(&Value::Bool(true)) {
                    continue;
                }
                let mut pin = Map::new();
                pin.insert(
                    "message".to_string(),
                    entry.get("message").cloned().unwrap_or(Value::Null),
                );
                pin.insert(
                    "pinnedAt".to_string(),
                    entry.get("pinnedAt").cloned().unwrap_or(Value::Null),
                );
                pin.insert(
                    "pinnedBy".to_string(),
                    entry.get("pinnedBy").cloned().unwrap_or(Value::Null),
                );
                let thread = if entry.get("threadId").and_then(Value::as_str)
                    == agent_thread_id.as_deref()
                {
                    Value::Null
                } else {
                    entry.get("thread").cloned().unwrap_or(Value::Null)
                };
                pin.insert("thread".to_string(), thread);
                pins.push(Value::Object(pin));
            }
        }
    let mut out = Map::new();
    out.insert(
        "found".to_string(),
        Value::Bool(record.get("agentFound") == Some(&Value::Bool(true))),
    );
    out.insert("pins".to_string(), Value::Array(pins));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pinsPlan" => mp_op_pins_plan(&request),
        "listPins" => list_pins_op(&request),
        "canPin" => can_pin_op(&request),
        "writeDecision" => write_decision_op(&request),
        "pinnedMessage" => pinned_message_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_message_pins_v1(request: *const c_char) -> *mut c_char {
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
