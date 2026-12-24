use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn get_string(record: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    match record.and_then(|record| record.get(key)) {
        Some(Value::String(text)) => Option::Some(text.clone()),
        _ => None,
    }
}

fn get_array<'a>(record: Option<&'a Map<String, Value>>, key: &str) -> &'a [Value] {
    match record.and_then(|record| record.get(key)) {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

fn pi_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| {
                let record = block.as_object()?;
                if record.get("type") == Some(&Value::String("text".to_string())) {
                    get_string(Option::Some(record), "text")
                } else {
                    None
                }
            })
            .collect::<Vec<String>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn pi_text_op(request: &Value) -> Result<Value, String> {
    let content = request.get("content").ok_or_else(invalid)?;
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(pi_text(content)));
    Ok(Value::Object(result))
}

fn shell_command(tool: Option<&str>, args: &Value, limit: usize) -> Option<String> {
    let is_shell = matches!(tool, Some("bash") | Some("powershell"));
    if !is_shell {
        return None;
    }
    let command = get_string(args.as_object(), "command")?;
    if command.is_empty() {
        return None;
    }
    Option::Some(command.chars().take(limit).collect())
}

fn pi_shell_command(request: &Value) -> Result<Value, String> {
    let tool = match request.get("tool") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Option::Some(text.as_str()),
        Some(_) => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => usize::try_from(number.as_u64().ok_or_else(invalid)?).map_err(|_| invalid())?,
        _ => return Err(invalid()),
    };
    let args = request.get("args").ok_or_else(invalid)?;
    let mut result = Map::new();
    result.insert(
        "command".to_string(),
        shell_command(tool, args, limit).map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn pi_message_items(request: &Value) -> Result<Value, String> {
    let message = request.get("message").ok_or_else(invalid)?;
    let id = match request.get("id") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => usize::try_from(number.as_u64().ok_or_else(invalid)?).map_err(|_| invalid())?,
        _ => return Err(invalid()),
    };
    let record = message.as_object();
    let role = get_string(record, "role");
    let mut items: Vec<Value> = Vec::new();
    if role.as_deref() == Option::Some("user") {
        let content = record.and_then(|record| record.get("content")).cloned().unwrap_or(Value::Null);
        let mut item = Map::new();
        item.insert("type".to_string(), Value::String("userMessage".to_string()));
        item.insert("text".to_string(), Value::String(pi_text(&content)));
        items.push(Value::Object(item));
    } else if role.as_deref() == Option::Some("toolResult") {
        let is_error = record
            .and_then(|record| record.get("isError"))
            .is_some_and(js_truthy);
        let content = record.and_then(|record| record.get("content")).cloned().unwrap_or(Value::Null);
        let mut item = Map::new();
        item.insert("type".to_string(), Value::String("dynamicToolCall".to_string()));
        item.insert(
            "id".to_string(),
            Value::String(get_string(record, "toolCallId").unwrap_or_else(|| id.clone())),
        );
        item.insert(
            "tool".to_string(),
            get_string(record, "toolName").map(Value::String).unwrap_or(Value::Null),
        );
        item.insert(
            "status".to_string(),
            Value::String(if is_error { "failed" } else { "completed" }.to_string()),
        );
        item.insert(
            "contentItems".to_string(),
            serde_json::json!([{ "type": "inputText", "text": pi_text(&content) }]),
        );
        items.push(Value::Object(item));
    } else if role.as_deref() == Option::Some("assistant") {
        let content = get_array(record, "content");
        let step = get_string(record, "stopReason").as_deref() == Option::Some("toolUse")
            || content
                .iter()
                .any(|block| block.as_object().and_then(|record| record.get("type")) == Some(&Value::String("toolCall".to_string())));
        for (index, block) in content.iter().enumerate() {
            let Some(block_record) = block.as_object() else { continue };
            let block_type = block_record.get("type").and_then(Value::as_str).unwrap_or("");
            if block_type == "text" {
                if let Some(text) = get_string(Option::Some(block_record), "text") {
                    let mut item = Map::new();
                    item.insert("type".to_string(), Value::String("agentMessage".to_string()));
                    item.insert("id".to_string(), Value::String(format!("{id}:text:{index}")));
                    item.insert("text".to_string(), Value::String(text));
                    item.insert(
                        "phase".to_string(),
                        Value::String(if step { "commentary" } else { "final_answer" }.to_string()),
                    );
                    items.push(Value::Object(item));
                }
            } else if block_type == "thinking" {
                if let Some(thinking) = get_string(Option::Some(block_record), "thinking") {
                    let mut item = Map::new();
                    item.insert("type".to_string(), Value::String("reasoning".to_string()));
                    item.insert("id".to_string(), Value::String(format!("{id}:thinking:{index}")));
                    item.insert("text".to_string(), Value::String(thinking.clone()));
                    item.insert("summary".to_string(), serde_json::json!([thinking]));
                    items.push(Value::Object(item));
                }
            } else if block_type == "toolCall" {
                let tool = get_string(Option::Some(block_record), "name");
                let arguments = block_record.get("arguments").cloned().unwrap_or(Value::Null);
                let mut item = Map::new();
                item.insert("type".to_string(), Value::String("dynamicToolCall".to_string()));
                item.insert(
                    "id".to_string(),
                    Value::String(
                        get_string(Option::Some(block_record), "id")
                            .unwrap_or_else(|| format!("{id}:tool:{index}")),
                    ),
                );
                item.insert(
                    "tool".to_string(),
                    tool.clone().map(Value::String).unwrap_or(Value::Null),
                );
                if let Some(command) = shell_command(tool.as_deref(), &arguments, limit) {
                    item.insert("command".to_string(), Value::String(command));
                }
                if block_record.contains_key("arguments") {
                    item.insert("arguments".to_string(), arguments);
                }
                item.insert("status".to_string(), Value::String("inProgress".to_string()));
                items.push(Value::Object(item));
            }
        }
    }
    let mut result = Map::new();
    result.insert("items".to_string(), Value::Array(items));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "piText" => pi_text_op(&request),
        "piShellCommand" => pi_shell_command(&request),
        "piMessageItems" => pi_message_items(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_pi_messages_v1(request: *const c_char) -> *mut c_char {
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
