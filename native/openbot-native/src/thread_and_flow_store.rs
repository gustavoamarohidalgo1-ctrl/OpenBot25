use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn copy_branch_messages(request: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let files = request
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let new_ids = request
        .get("newIds")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if new_ids.len() != messages.len() {
        return Err("invalidRequest".to_string());
    }
    let mut file_map: HashMap<String, Value> = HashMap::new();
    for entry in files {
        let pair = entry
            .as_array()
            .ok_or_else(|| "invalidRequest".to_string())?;
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let key = pair[0]
            .as_str()
            .ok_or_else(|| "invalidRequest".to_string())?;
        file_map.insert(key.to_string(), pair[1].clone());
    }
    let mut id_map: HashMap<String, String> = HashMap::new();
    for (message, new_id) in messages.iter().zip(new_ids.iter()) {
        let record = message
            .as_object()
            .ok_or_else(|| "invalidRequest".to_string())?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let replacement = new_id
            .as_str()
            .ok_or_else(|| "invalidRequest".to_string())?;
        id_map.insert(id.to_string(), replacement.to_string());
    }
    let replace_file = |attachment: &Value| -> Result<Value, String> {
        let record = attachment
            .as_object()
            .ok_or_else(|| "invalidRequest".to_string())?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        Ok(file_map
            .get(id)
            .cloned()
            .unwrap_or_else(|| attachment.clone()))
    };
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    for message in messages {
        let record = message
            .as_object()
            .ok_or_else(|| "invalidRequest".to_string())?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let mut copy = Map::new();
        for (key, value) in record {
            if !matches!(
                key.as_str(),
                "delivery" | "reaction" | "reactions" | "replyToMessageId"
            ) {
                copy.insert(key.clone(), value.clone());
            }
        }
        copy.insert(
            "id".to_string(),
            Value::String(id_map.get(id).cloned().unwrap_or_else(|| id.to_string())),
        );
        if let Some(reply_to) = record
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .filter(|item| !item.is_empty())
            && let Some(mapped) = id_map.get(reply_to)
        {
            copy.insert("replyToMessageId".to_string(), Value::String(mapped.clone()));
        }
        if let Some(Value::Array(attachments)) = record.get("attachments") {
            let mut mapped = Vec::with_capacity(attachments.len());
            for attachment in attachments {
                mapped.push(replace_file(attachment)?);
            }
            copy.insert("attachments".to_string(), Value::Array(mapped));
        }
        if let Some(voice) = record.get("voiceRecording").filter(|value| !value.is_null()) {
            copy.insert("voiceRecording".to_string(), replace_file(voice)?);
        }
        out.push(Value::Object(copy));
    }
    Ok(out)
}

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn thread_delete_guard(record: &Map<String, Value>) -> Value {
    let found = record.get("found") == Some(&Value::Bool(true));
    let count = record.get("count").and_then(Value::as_f64).unwrap_or(0.0);
    let proceed = if record.get("mode").and_then(Value::as_str) == Some("count") {
        count > 0.0
    } else {
        found
    };
    let mut inner = Map::new();
    inner.insert("proceed".to_string(), Value::Bool(proceed));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(inner));
    Value::Object(result)
}

fn decode_thread(record: &Map<String, Value>) -> Result<Value, String> {
    let row = row_of(record)?;
    let origins = string_list(record, "origins")?;
    let title_sources = string_list(record, "titleSources")?;
    let outcomes = string_list(record, "outcomes")?;
    let origin = required_string(row, "origin")?;
    let title_source = required_string(row, "title_source")?;
    let outcome = optional_string(row, "outcome")?;
    let source_thread = optional_string(row, "branch_source_thread_id")?;
    let source_message = optional_string(row, "branch_source_message_id")?;
    let through_message = optional_string(row, "branch_through_message_id")?;
    let branch_columns = [&source_thread, &source_message, &through_message]
        .iter()
        .filter(|value| !value.is_null())
        .count();
    if branch_columns != 0 && branch_columns != 3 {
        return Err("invalidRequest".to_string());
    }
    if !origins.contains(&origin) || !title_sources.contains(&title_source) {
        return Err("invalidRequest".to_string());
    }
    if let Value::String(text) = &outcome
        && !outcomes.contains(text)
    {
        return Err("invalidRequest".to_string());
    }
    let branch = if branch_columns == 3 {
        let mut inner = Map::new();
        inner.insert("sourceThreadId".to_string(), source_thread);
        inner.insert("sourceMessageId".to_string(), source_message);
        inner.insert("throughMessageId".to_string(), through_message);
        Value::Object(inner)
    } else {
        Value::Null
    };
    let mut thread = Map::new();
    thread.insert(
        "taskId".to_string(),
        Value::String(required_string(row, "task_id")?),
    );
    thread.insert(
        "agentId".to_string(),
        Value::String(required_string(row, "agent_id")?),
    );
    thread.insert(
        "threadId".to_string(),
        Value::String(required_string(row, "thread_id")?),
    );
    thread.insert("origin".to_string(), Value::String(origin));
    thread.insert(
        "title".to_string(),
        Value::String(required_string(row, "title")?),
    );
    thread.insert("titleSource".to_string(), Value::String(title_source));
    thread.insert("outcome".to_string(), outcome);
    thread.insert("error".to_string(), optional_string(row, "error")?);
    thread.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    thread.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    thread.insert("closedAt".to_string(), optional_string(row, "archived_at")?);
    thread.insert("branch".to_string(), branch);
    thread.insert("routineId".to_string(), optional_string(row, "routine_id")?);
    let mut out = Map::new();
    out.insert("thread".to_string(), Value::Object(thread));
    Ok(Value::Object(out))
}

fn row_of(record: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn run_request(request: Value) -> Result<Value, String> {
    let record = request
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("copyBranchMessages") => {
            let mut result = Map::new();
            result.insert(
                "messages".to_string(),
                Value::Array(copy_branch_messages(record)?),
            );
            Ok(Value::Object(result))
        }
        Some("threadDeleteGuard") => Ok(thread_delete_guard(record)),
        Some("thread") => decode_thread(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_thread_and_flow_store_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run_request(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run_request;
    use serde_json::json;

    #[test]
    fn copies_branch_messages_and_remaps_ids_and_files() {
        let result = run_request(json!({
            "op": "copyBranchMessages",
            "messages": [
                {
                    "id": "m1",
                    "text": "hola 🚀",
                    "delivery": "sent",
                    "reaction": "👍",
                    "attachments": [{ "id": "f1", "name": "a.png" }]
                },
                {
                    "id": "m2",
                    "replyToMessageId": "m1",
                    "voiceRecording": { "id": "f2", "name": "v.ogg" }
                }
            ],
            "files": [
                ["f1", { "id": "f1-new", "name": "a-copy.png" }],
                ["f2", { "id": "f2-new", "name": "v-copy.ogg" }]
            ],
            "newIds": ["m1-new", "m2-new"]
        }))
        .expect("copyBranchMessages");
        let messages = result["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["id"], "m1-new");
        assert!(messages[0].get("delivery").is_none());
        assert!(messages[0].get("reaction").is_none());
        assert_eq!(messages[0]["attachments"][0]["id"], "f1-new");
        assert_eq!(messages[1]["id"], "m2-new");
        assert_eq!(messages[1]["replyToMessageId"], "m1-new");
        assert_eq!(messages[1]["voiceRecording"]["id"], "f2-new");
    }

    #[test]
    fn decodes_agent_thread_and_delete_guard() {
        let guard_found = run_request(json!({
            "op": "threadDeleteGuard",
            "mode": "found",
            "found": true,
            "count": 0
        }))
        .expect("guard found");
        assert_eq!(guard_found["value"]["proceed"], true);

        let guard_count = run_request(json!({
            "op": "threadDeleteGuard",
            "mode": "count",
            "found": false,
            "count": 0
        }))
        .expect("guard count");
        assert_eq!(guard_count["value"]["proceed"], false);

        let thread = run_request(json!({
            "op": "thread",
            "origins": ["user", "agent"],
            "titleSources": ["auto", "agent", "user"],
            "outcomes": ["completed", "failed"],
            "row": {
                "task_id": "t1",
                "agent_id": "a1",
                "thread_id": "th1",
                "origin": "user",
                "title": "Diseño ✨",
                "title_source": "user",
                "outcome": "completed",
                "error": null,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:01:00Z",
                "archived_at": null,
                "branch_source_thread_id": "th0",
                "branch_source_message_id": "m0",
                "branch_through_message_id": "m9",
                "routine_id": null
            }
        }))
        .expect("thread");
        assert_eq!(thread["thread"]["title"], "Diseño ✨");
        assert_eq!(thread["thread"]["branch"]["sourceThreadId"], "th0");
    }
}
