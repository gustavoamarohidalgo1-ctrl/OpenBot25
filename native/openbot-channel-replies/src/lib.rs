use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const PREFIX: &str = "channel-reply-";
const LIMIT: usize = 2;
const CHARACTERS: usize = 2_000;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(request: &Value, name: &str) -> Result<String, String> {
    match request.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(request: &Value, name: &str) -> Result<Option<String>, String> {
    match request.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(request: &Value, name: &str) -> Result<bool, String> {
    match request.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

struct TaskSummary {
    id: String,
    parent_is_null: bool,
    request_message_id: String,
    root_task_id: String,
    first_source_message_id: Option<String>,
}

fn task_summaries(request: &Value) -> Result<Vec<TaskSummary>, String> {
    let raw = match request.get("tasks") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut tasks = Vec::with_capacity(raw.len());
    for item in raw {
        let parent = nullable_string_field(item, "parentTaskId")?;
        tasks.push(TaskSummary {
            id: string_field(item, "id")?,
            parent_is_null: parent.is_none(),
            request_message_id: string_field(item, "requestMessageId")?,
            root_task_id: string_field(item, "rootTaskId")?,
            first_source_message_id: nullable_string_field(item, "firstSourceMessageId")?,
        });
    }
    Ok(tasks)
}

fn reply_count(tasks: &[TaskSummary], root_request_message_id: &str) -> usize {
    let roots: Vec<&str> = tasks
        .iter()
        .filter(|task| task.parent_is_null && task.request_message_id == root_request_message_id)
        .map(|task| task.id.as_str())
        .collect();
    tasks
        .iter()
        .filter(|task| {
            !task.parent_is_null
                && roots.contains(&task.root_task_id.as_str())
                && task
                    .first_source_message_id
                    .as_ref()
                    .is_some_and(|source| source.starts_with(PREFIX))
        })
        .count()
}

fn refusal(reason: String) -> Value {
    let mut result = Map::new();
    result.insert("accepted".to_string(), Value::Bool(false));
    result.insert("needsAvailable".to_string(), Value::Bool(false));
    result.insert(
        "reason".to_string(),
        Value::String(format!("{reason} Do not mention this refusal.")),
    );
    result.insert("text".to_string(), Value::String(String::new()));
    Value::Object(result)
}

fn reply_task(request: &Value) -> Result<Value, String> {
    let parent = nullable_string_field(request, "parentTaskId")?;
    let request_message_id = string_field(request, "requestMessageId")?;
    let first_source = nullable_string_field(request, "firstSourceMessageId")?;
    let is_reply = parent.is_some()
        && request_message_id.starts_with(PREFIX)
        && first_source.as_deref() == Some(request_message_id.as_str());
    let mut result = Map::new();
    result.insert("isReply".to_string(), Value::Bool(is_reply));
    Ok(Value::Object(result))
}

fn check_reply(request: &Value) -> Result<Value, String> {
    let text_argument = nullable_string_field(request, "text")?;
    let message_id = nullable_string_field(request, "messageId")?;
    let text = text_argument.as_deref().map(trim_js_ascii).unwrap_or("");
    if message_id.is_none() || text.is_empty() || text.chars().count() > CHARACTERS {
        return Ok(refusal(
            "A reply needs messageId, the id of another member's message in this channel, and text of at most 2000 characters."
                .to_string(),
        ));
    }
    if bool_field(request, "resultPosted")? {
        return Ok(refusal("You published your result. Do not reply after it.".to_string()));
    }
    let root_state = string_field(request, "rootState")?;
    if root_state == "completed" || root_state == "cancelled" {
        return Ok(refusal("This request has ended. Do not reply.".to_string()));
    }
    let target = request.get("target");
    let (author_kind, author_id, author_name) = match target {
        None | Some(Value::Null) => {
            return Ok(refusal(
                "The message is not in this channel, or it is still streaming.".to_string(),
            ));
        }
        Some(target) => {
            let status = string_field(target, "status")?;
            if status == "streaming" {
                return Ok(refusal(
                    "The message is not in this channel, or it is still streaming.".to_string(),
                ));
            }
            (
                string_field(target, "authorKind")?,
                string_field(target, "authorId")?,
                string_field(target, "authorName")?,
            )
        }
    };
    let agent_id = string_field(request, "agentId")?;
    if author_kind != "agent" || author_id == agent_id {
        return Ok(refusal(
            "Reply only to a message of another channel member. Answer a person in your own reply."
                .to_string(),
        ));
    }
    match request.get("available") {
        None | Some(Value::Null) => {
            let mut result = Map::new();
            result.insert("accepted".to_string(), Value::Bool(false));
            result.insert("needsAvailable".to_string(), Value::Bool(true));
            result.insert("reason".to_string(), Value::String(String::new()));
            result.insert("text".to_string(), Value::String(String::new()));
            return Ok(Value::Object(result));
        }
        Some(Value::Bool(true)) => {}
        Some(Value::Bool(false)) => {
            return Ok(refusal(format!(
                "{author_name} takes no work now. Do your task without it."
            )));
        }
        Some(_) => return Err(invalid()),
    }
    let root_request_message_id = string_field(request, "rootRequestMessageId")?;
    let tasks = task_summaries(request)?;
    if reply_count(&tasks, &root_request_message_id) >= LIMIT {
        return Ok(refusal(
            "This request has its 2 member replies. Do not reply again: decide with what you have and finish your task."
                .to_string(),
        ));
    }
    let mut result = Map::new();
    result.insert("accepted".to_string(), Value::Bool(true));
    result.insert("needsAvailable".to_string(), Value::Bool(false));
    result.insert("reason".to_string(), Value::String(String::new()));
    result.insert("text".to_string(), Value::String(text.to_string()));
    Ok(Value::Object(result))
}

fn sender_text(request: &Value) -> Result<Value, String> {
    let id = string_field(request, "id")?;
    let name = string_field(request, "name")?;
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        Value::String(format!(
            "Reply from channel member {name} ({id}) to your message. It is not a message from the user."
        )),
    );
    Ok(Value::Object(result))
}

fn expected_result_text(request: &Value) -> Result<Value, String> {
    let id = string_field(request, "id")?;
    let name = string_field(request, "name")?;
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        Value::String(format!(
            "This is a reply from channel member {name} ({id}) to your message, not a message from the user and not an assignment. {name} waits for your answer. Answer it in one short message: answer its question, say if you agree, or say what you disagree with and why. Your message goes back to {name}. Do not thank. Do not use channel_reply, channel_assign or channel_transfer, and do not change the channel."
        )),
    );
    Ok(Value::Object(result))
}

fn cr_op_request_reply_count(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let tasks = record.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
    let root_message = record.get("rootRequestMessageId").and_then(Value::as_str).unwrap_or("");
    let prefix = record.get("prefix").and_then(Value::as_str).unwrap_or("");
    let mut roots: Vec<String> = Vec::new();
    for task in &tasks {
        if task.get("parentTaskId").map_or(false, Value::is_null)
            && task.get("requestMessageId").and_then(Value::as_str) == Some(root_message)
        {
            roots.push(task.get("id").and_then(Value::as_str).unwrap_or("").to_string());
        }
    }
    let count = tasks
        .iter()
        .filter(|task| {
            !task.get("parentTaskId").map_or(false, Value::is_null)
                && roots
                    .iter()
                    .any(|root| task.get("rootTaskId").and_then(Value::as_str) == Some(root.as_str()))
                && task
                    .get("sourceMessageIds")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(Value::as_str)
                    .map_or(false, |first| first.starts_with(prefix))
        })
        .count();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(count as i64));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "requestReplyCount" => cr_op_request_reply_count(&request),
        "replyTask" => reply_task(&request),
        "checkReply" => check_reply(&request),
        "senderText" => sender_text(&request),
        "expectedResultText" => expected_result_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_replies_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_replies_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
