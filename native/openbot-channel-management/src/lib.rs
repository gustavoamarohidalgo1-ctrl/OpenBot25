use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    match record.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(record: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn request_person_op(request: &Value) -> Result<Value, String> {
    let person: Value = match request.get("message") {
        Some(Value::Null) | None => Value::Null,
        Some(Value::Object(record)) => {
            let kind = required_string(record, "authorKind")?;
            let id = required_string(record, "authorId")?;
            let name = required_string(record, "authorName")?;
            if kind != "member" || id.starts_with("routine:") || id.starts_with("agent:") {
                Value::Null
            } else {
                let mut entry = Map::new();
                entry.insert("id".to_string(), Value::String(id));
                entry.insert("name".to_string(), Value::String(name));
                Value::Object(entry)
            }
        }
        Some(_) => return Err(invalid()),
    };
    let mut result = Map::new();
    result.insert("person".to_string(), person);
    Ok(Value::Object(result))
}

#[derive(Clone)]
struct TaskSummary {
    id: String,
    parent: Option<String>,
    owner: Option<String>,
}

fn parse_task(value: &Value) -> Result<TaskSummary, String> {
    let Value::Object(record) = value else {
        return Err(invalid());
    };
    Ok(TaskSummary {
        id: required_string(record, "id")?,
        parent: optional_string(record, "parentTaskId")?,
        owner: optional_string(record, "ownerAgentId")?,
    })
}

fn work_owners_op(request: &Value) -> Result<Value, String> {
    let task = match request.get("task") {
        Some(value) => parse_task(value)?,
        None => return Err(invalid()),
    };
    let tasks_value = match request.get("tasks") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut tasks: Vec<TaskSummary> = Vec::new();
    for item in tasks_value {
        tasks.push(parse_task(item)?);
    }
    let mut owners: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut current: Option<TaskSummary> = Some(task);
    while let Some(item) = current {
        if seen.contains(&item.id) {
            break;
        }
        seen.push(item.id.clone());
        if let Some(owner) = &item.owner && !owner.is_empty() && !owners.contains(owner) {
            owners.push(owner.clone());
        }
        let parent_id = item.parent.clone().filter(|parent| !parent.is_empty());
        current = parent_id.and_then(|parent| {
            tasks
                .iter()
                .find(|candidate| candidate.id == parent)
                .cloned()
        });
    }
    let mut result = Map::new();
    result.insert(
        "owners".to_string(),
        Value::Array(owners.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn cm_op_is_routine_tool(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let tool = record.get("tool").and_then(Value::as_str).unwrap_or("");
    let found = record
        .get("tools")
        .and_then(Value::as_array)
        .map(|items| items.iter().any(|item| item.as_str() == Some(tool)))
        .unwrap_or(false);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(found));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "isChannelRoutineTool" => cm_op_is_routine_tool(&request),
        "handoffSender" => {
            let kind = request.get("authorKind").and_then(Value::as_str).unwrap_or("");
            let id = request.get("authorId").and_then(Value::as_str).unwrap_or("");
            let prefix = "agent:";
            let value: Option<String> = if kind == "member" && id.starts_with(prefix) {
                let rest = &id[prefix.len()..];
                if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_string())
                }
            } else {
                None
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "handoffTaskId" => {
            let present = request.get("presentString").and_then(Value::as_bool).unwrap_or(false);
            let value_str = request.get("value").and_then(Value::as_str).unwrap_or("");
            let value: Option<String> =
                if present && !value_str.is_empty() { Some(value_str.to_string()) } else { None };
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "leadFailureKey" => {
            let code = request.get("causeCode").and_then(Value::as_str).unwrap_or("");
            let key: Option<&str> = match code {
                "provider_unavailable" | "rate_limit" => Some("error.backend.channelLeadBusy"),
                "network" => Some("error.backend.channelLeadOffline"),
                "authentication" => Some("error.backend.channelLeadSignIn"),
                "model_not_found" => Some("error.backend.channelLeadModelGone"),
                "invalid_request" => Some("error.backend.channelLeadRefused"),
                "permission" => Some("error.backend.channelLeadNotPermitted"),
                "billing" => Some("error.backend.channelLeadBilling"),
                "usage_limit" => Some("error.backend.channelLeadUsageLimit"),
                "content_blocked" => Some("error.backend.channelLeadBlocked"),
                "context_too_long" => Some("error.backend.channelRoutingTooLong"),
                "timeout" => Some("error.backend.channelLeadTimedOut"),
                "empty_answer" => Some("error.backend.channelLeadNoAnswer"),
                "provider_internal_error" => Some("error.backend.channelLeadProviderError"),
                "provider_exited" => Some("error.backend.channelLeadStopped"),
                _ => None,
            };
            let mut result = Map::new();
            result.insert(
                "key".to_string(),
                key.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            Ok(Value::Object(result))
        }
        "routingErrorMatch" => {
            let is_error = request.get("isError").and_then(Value::as_bool).unwrap_or(false);
            let message = request.get("message").and_then(Value::as_str).unwrap_or("");
            let timeout_text = request.get("timeoutText").and_then(Value::as_str).unwrap_or("\u{0}");
            let tool_text = request.get("toolUseText").and_then(Value::as_str).unwrap_or("\u{1}");
            let mut result = Map::new();
            result.insert("timedOut".to_string(), Value::Bool(is_error && message == timeout_text));
            result.insert("usedTool".to_string(), Value::Bool(is_error && message == tool_text));
            Ok(Value::Object(result))
        }
        "channelNoteEligible" => {
            let eligible = request.get("hasTurnId").and_then(Value::as_bool).unwrap_or(false)
                && request.get("authorAssistant").and_then(Value::as_bool).unwrap_or(false)
                && request.get("itemCommentary").and_then(Value::as_bool).unwrap_or(false)
                && request.get("narration").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(eligible));
            Ok(Value::Object(result))
        }
        "requestPerson" => request_person_op(&request),
        "workOwners" => work_owners_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_management_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_management_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
