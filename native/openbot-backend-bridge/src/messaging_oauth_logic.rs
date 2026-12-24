use serde_json::{Map, Value, json};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_text_or_null(value: Option<&Value>) -> Value {
    value
        .and_then(Value::as_str)
        .map_or(Value::Null, |text| Value::String(text.to_string()))
}

fn string_list(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn bounded_text(value: Option<&Value>, limit: usize, required: bool) -> Option<String> {
    let missing = matches!(value, None | Some(Value::Null));
    if missing && !required {
        return Some(String::new());
    }
    let text = value.and_then(Value::as_str)?;
    if utf16_len(text) > limit {
        return None;
    }
    if required && text.trim().is_empty() {
        return None;
    }
    Some(text.to_string())
}

fn valid_media_spec(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 16
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b':' || *byte == b'.')
}

fn valid_media_model(text: &str) -> bool {
    let bytes = text.as_bytes();
    let Some(first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    bytes.len() <= 80
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'.' || *byte == b'-'
        })
}

fn nullable_media_spec(value: Option<&Value>) -> Option<Value> {
    match value {
        None | Some(Value::Null) => Some(Value::Null),
        Some(Value::String(text)) if valid_media_spec(text) => Some(Value::String(text.clone())),
        _ => None,
    }
}

fn parse_media_choice(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let model = record.get("model")?.as_str()?;
    if !valid_media_model(model) {
        return None;
    }
    let audio = record.get("audio")?.as_bool()?;
    let aspect = nullable_media_spec(record.get("aspect"))?;
    let resolution = nullable_media_spec(record.get("resolution"))?;
    let duration = match record.get("duration") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Number(number)) => {
            let value = number.as_f64()?;
            if value.fract() != 0.0 || !(1.0..=600.0).contains(&value) {
                return None;
            }
            Value::from(value as i64)
        }
        _ => return None,
    };
    let mut out = Map::new();
    out.insert("model".to_string(), Value::String(model.to_string()));
    out.insert("aspect".to_string(), aspect);
    out.insert("resolution".to_string(), resolution);
    out.insert("duration".to_string(), duration);
    out.insert("audio".to_string(), Value::Bool(audio));
    Some(Value::Object(out))
}

fn parse_feedback_phone(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let platform = record.get("platform")?.as_str()?;
    if platform != "iOS" && platform != "Android" {
        return None;
    }
    let app_version = bounded_text(record.get("appVersion"), 200, true)?;
    let system = bounded_text(record.get("system"), 200, true)?;
    let network = bounded_text(record.get("network"), 200, true)?;
    let log = bounded_text(record.get("log"), 6000, true)?;
    let mut out = Map::new();
    out.insert("platform".to_string(), Value::String(platform.to_string()));
    out.insert("appVersion".to_string(), Value::String(app_version));
    out.insert("system".to_string(), Value::String(system));
    out.insert("network".to_string(), Value::String(network));
    out.insert("log".to_string(), Value::String(log));
    Some(Value::Object(out))
}

fn parse_origin(value: Option<&Value>) -> Option<Value> {
    let record = value?.as_object()?;
    let link_id = record.get("linkId")?.as_str()?;
    let author_id = record.get("authorId")?.as_str()?;
    let author_name = record.get("authorName")?.as_str()?;
    let platform_message_id = record.get("platformMessageId")?.as_str()?;
    let mut out = Map::new();
    out.insert("linkId".to_string(), Value::String(link_id.to_string()));
    out.insert("authorId".to_string(), Value::String(author_id.to_string()));
    out.insert(
        "authorName".to_string(),
        Value::String(author_name.to_string()),
    );
    out.insert(
        "platformMessageId".to_string(),
        Value::String(platform_message_id.to_string()),
    );
    if let Some(mentioned) = record.get("mentioned").and_then(Value::as_bool) {
        out.insert("mentioned".to_string(), Value::Bool(mentioned));
    }
    if let Some(reply) = record.get("replyTo").and_then(parse_reply_to) {
        out.insert("replyTo".to_string(), reply);
    }
    Some(Value::Object(out))
}

fn parse_reply_to(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let author_name = record.get("authorName")?.as_str()?;
    let text = record.get("text")?.as_str()?;
    let sent_at = record.get("sentAt")?.as_str()?;
    let mut out = Map::new();
    out.insert(
        "authorName".to_string(),
        Value::String(author_name.to_string()),
    );
    out.insert("text".to_string(), Value::String(text.to_string()));
    out.insert("sentAt".to_string(), Value::String(sent_at.to_string()));
    Some(Value::Object(out))
}

fn parse_inbound_file(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let id = record.get("id")?.as_str()?;
    let name = record.get("name")?.as_str()?;
    let mime_type = record.get("mimeType")?.as_str()?;
    let size = record.get("size")?;
    if !size.is_number() {
        return None;
    }
    let url = record.get("url")?.as_str()?;
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id.to_string()));
    out.insert("name".to_string(), Value::String(name.to_string()));
    out.insert("mimeType".to_string(), Value::String(mime_type.to_string()));
    out.insert("size".to_string(), size.clone());
    out.insert("url".to_string(), Value::String(url.to_string()));
    if let Some(path) = record.get("path").and_then(Value::as_str) {
        out.insert("path".to_string(), Value::String(path.to_string()));
    }
    Some(Value::Object(out))
}

fn inbound_files(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_inbound_file).collect())
        .unwrap_or_default()
}

fn parse_context_message(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let author_name = record.get("authorName")?.as_str()?;
    let text = record.get("text")?.as_str()?;
    let sent_at = record.get("sentAt")?.as_str()?;
    let mut out = Map::new();
    if let Some(id) = record.get("id").and_then(Value::as_str) {
        out.insert("id".to_string(), Value::String(id.to_string()));
    }
    out.insert(
        "authorName".to_string(),
        Value::String(author_name.to_string()),
    );
    out.insert("text".to_string(), Value::String(text.to_string()));
    out.insert("sentAt".to_string(), Value::String(sent_at.to_string()));
    Some(Value::Object(out))
}

fn parse_messaging_link(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let link_id = record.get("linkId")?.as_str()?;
    let connection_id = record.get("connectionId")?.as_str()?;
    let agent_id = record.get("agentId")?.as_str()?;
    let platform_channel_id = record.get("platformChannelId")?.as_str()?;
    let thread_key = record.get("threadKey")?.as_str()?;
    let is_direct = record.get("isDirect")?.as_bool()?;
    let thread_id = record.get("threadId")?.as_str()?;
    let title = record.get("title")?.as_str()?;
    let updated_at = record.get("updatedAt")?.as_str()?;
    let mut out = Map::new();
    out.insert("linkId".to_string(), Value::String(link_id.to_string()));
    out.insert(
        "connectionId".to_string(),
        Value::String(connection_id.to_string()),
    );
    out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    out.insert(
        "platformChannelId".to_string(),
        Value::String(platform_channel_id.to_string()),
    );
    out.insert(
        "threadKey".to_string(),
        Value::String(thread_key.to_string()),
    );
    out.insert("isDirect".to_string(), Value::Bool(is_direct));
    out.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    out.insert("title".to_string(), Value::String(title.to_string()));
    out.insert(
        "historyCursor".to_string(),
        opt_text_or_null(record.get("historyCursor")),
    );
    out.insert(
        "updatedAt".to_string(),
        Value::String(updated_at.to_string()),
    );
    Some(Value::Object(out))
}

fn parse_messaging_activity(value: &Value, files_override: Option<&Value>) -> Option<Value> {
    let record = value.as_object()?;
    let link = parse_messaging_link(record.get("link")?)?;
    let kind = record.get("type").and_then(Value::as_str)?;
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(kind.to_string()));
    out.insert("link".to_string(), link);
    if kind == "started" {
        let turn_id = record.get("turnId")?.as_str()?;
        out.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        out.insert(
            "origin".to_string(),
            parse_origin(record.get("origin")).unwrap_or(Value::Null),
        );
        out.insert(
            "followUp".to_string(),
            Value::Bool(
                record
                    .get("followUp")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ),
        );
        out.insert(
            "teammateRequest".to_string(),
            Value::Bool(
                record
                    .get("teammateRequest")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ),
        );
        return Some(Value::Object(out));
    }
    if kind == "cancelled" {
        let origin = parse_origin(record.get("origin"))?;
        out.insert("origin".to_string(), origin);
        return Some(Value::Object(out));
    }
    if kind == "progress" {
        let turn_id = record.get("turnId")?.as_str()?;
        let text = record.get("text")?.as_str()?;
        let origin = parse_origin(record.get("origin"))?;
        out.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        out.insert("origin".to_string(), origin);
        out.insert("text".to_string(), Value::String(text.to_string()));
        return Some(Value::Object(out));
    }
    if kind == "finished" {
        let status = record.get("status")?.as_str()?;
        if !matches!(status, "completed" | "failed" | "interrupted") {
            return None;
        }
        out.insert("turnId".to_string(), opt_text_or_null(record.get("turnId")));
        out.insert("status".to_string(), Value::String(status.to_string()));
        out.insert(
            "origin".to_string(),
            parse_origin(record.get("origin")).unwrap_or(Value::Null),
        );
        out.insert(
            "followUp".to_string(),
            Value::Bool(
                record
                    .get("followUp")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ),
        );
        out.insert(
            "teammateRequest".to_string(),
            Value::Bool(
                record
                    .get("teammateRequest")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ),
        );
        out.insert("answer".to_string(), opt_text_or_null(record.get("answer")));
        out.insert(
            "files".to_string(),
            files_override
                .and_then(Value::as_array)
                .map(|items| Value::Array(items.clone()))
                .unwrap_or_else(|| Value::Array(Vec::new())),
        );
        match record.get("reason") {
            Some(Value::Null) => {
                out.insert("reason".to_string(), Value::Null);
            }
            Some(Value::String(text)) => {
                out.insert("reason".to_string(), Value::String(text.clone()));
            }
            _ => {}
        }
        return Some(Value::Object(out));
    }
    None
}

fn parse_ping_input(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let connection_id = record.get("connectionId")?.as_str()?;
    let platform_channel_id = record.get("platformChannelId")?.as_str()?;
    let thread_key = record.get("threadKey")?.as_str()?;
    let agent_id = record.get("agentId")?.as_str()?;
    let text = record.get("text")?.as_str()?;
    let mut out = Map::new();
    out.insert(
        "connectionId".to_string(),
        Value::String(connection_id.to_string()),
    );
    out.insert(
        "platformChannelId".to_string(),
        Value::String(platform_channel_id.to_string()),
    );
    out.insert(
        "threadKey".to_string(),
        Value::String(thread_key.to_string()),
    );
    out.insert(
        "userIds".to_string(),
        Value::Array(string_list(record.get("userIds"))),
    );
    out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    out.insert("text".to_string(), Value::String(text.to_string()));
    Some(Value::Object(out))
}

fn parse_prompt_context_message(value: &Value) -> Option<Value> {
    parse_context_message(value)
}

fn parse_prompt_input(value: &Value, fallback_memories: Option<&Value>) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let platform = record
        .get("platform")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if !matches!(
        platform,
        "slack" | "discord" | "telegram" | "whatsapp" | "whatsapp-agent"
    ) {
        return Err(invalid());
    }
    let is_direct = record
        .get("isDirect")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let from_owner = record
        .get("fromOwner")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let posts_as_owner = record
        .get("postsAsOwner")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let place = record
        .get("place")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let author_name = record
        .get("authorName")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let author_id = record
        .get("authorId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mentioned = record
        .get("mentioned")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let every_message = record
        .get("everyMessage")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let context: Vec<Value> = record
        .get("context")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(parse_prompt_context_message)
                .collect()
        })
        .unwrap_or_default();
    let memories = match record.get("memories").and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .filter_map(|item| {
                let record = item.as_object()?;
                let id = record.get("id")?.as_str()?;
                let text = record.get("text")?.as_str()?;
                let mut out = Map::new();
                out.insert("id".to_string(), Value::String(id.to_string()));
                out.insert("text".to_string(), Value::String(text.to_string()));
                Some(Value::Object(out))
            })
            .collect(),
        None => fallback_memories
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    };
    let mut out = Map::new();
    out.insert("platform".to_string(), Value::String(platform.to_string()));
    out.insert(
        "workspaceName".to_string(),
        opt_text_or_null(record.get("workspaceName")),
    );
    out.insert("isDirect".to_string(), Value::Bool(is_direct));
    out.insert("fromOwner".to_string(), Value::Bool(from_owner));
    out.insert("postsAsOwner".to_string(), Value::Bool(posts_as_owner));
    out.insert("place".to_string(), Value::String(place.to_string()));
    out.insert(
        "authorName".to_string(),
        Value::String(author_name.to_string()),
    );
    out.insert("authorId".to_string(), Value::String(author_id.to_string()));
    out.insert("mentioned".to_string(), Value::Bool(mentioned));
    out.insert("everyMessage".to_string(), Value::Bool(every_message));
    out.insert("text".to_string(), Value::String(text.to_string()));
    out.insert("context".to_string(), Value::Array(context));
    out.insert(
        "replyTo".to_string(),
        record
            .get("replyTo")
            .and_then(|value| parse_context_message(value))
            .unwrap_or(Value::Null),
    );
    out.insert(
        "skippedFiles".to_string(),
        Value::Array(string_list(record.get("skippedFiles"))),
    );
    out.insert("memories".to_string(), Value::Array(memories));
    out.insert("guidanceRead".to_string(), Value::Bool(false));
    Ok(Value::Object(out))
}

fn parse_prompt_context(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let place = record
        .get("place")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let messages: Vec<Value> = record
        .get("messages")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_context_message).collect())
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "workspaceName".to_string(),
        opt_text_or_null(record.get("workspaceName")),
    );
    out.insert("place".to_string(), Value::String(place.to_string()));
    out.insert("messages".to_string(), Value::Array(messages));
    out.insert("cursor".to_string(), opt_text_or_null(record.get("cursor")));
    out.insert(
        "skippedFiles".to_string(),
        Value::Array(string_list(record.get("skippedFiles"))),
    );
    Ok(Value::Object(out))
}

fn parse_enqueue_input(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let messaging = parse_origin(record.get("messaging")).ok_or_else(invalid)?;
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("sender".to_string(), json!({ "kind": "user" }));
    out.insert("messaging".to_string(), messaging);
    out.insert(
        "recipientAgentIds".to_string(),
        Value::Array(string_list(record.get("recipientAgentIds"))),
    );
    out.insert("text".to_string(), Value::String(text.to_string()));
    out.insert(
        "sourcePaths".to_string(),
        Value::Array(string_list(record.get("sourcePaths"))),
    );
    if let Some(key) = record.get("idempotencyKey").and_then(Value::as_str) {
        out.insert("idempotencyKey".to_string(), Value::String(key.to_string()));
    }
    Ok(Value::Object(out))
}

fn undelivered_message(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let id = record
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let created_at = record
        .get("createdAt")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id.to_string()));
    out.insert("author".to_string(), Value::String("system".to_string()));
    out.insert("source".to_string(), Value::String("system".to_string()));
    out.insert("status".to_string(), Value::String("completed".to_string()));
    out.insert(
        "createdAt".to_string(),
        Value::String(created_at.to_string()),
    );
    out.insert(
        "itemType".to_string(),
        Value::String("no-answer-notice".to_string()),
    );
    out.insert("text".to_string(), Value::String(text.to_string()));
    Ok(Value::Object(out))
}

fn to_string_record(value: Option<&Value>) -> Value {
    let mut out = Map::new();
    if let Some(record) = value.and_then(Value::as_object) {
        for (key, entry) in record {
            if let Some(text) = entry.as_str() {
                out.insert(key.clone(), Value::String(text.to_string()));
            }
        }
    }
    Value::Object(out)
}

fn connection_patch(value: Option<&Value>) -> Value {
    let mut patch = Map::new();
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Object(patch);
    };
    if let Some(enabled) = record.get("enabled").and_then(Value::as_bool) {
        patch.insert("enabled".to_string(), Value::Bool(enabled));
    }
    if let Some(name) = record.get("workspaceName").and_then(Value::as_str) {
        patch.insert("workspaceName".to_string(), Value::String(name.to_string()));
    }
    for key in ["botUserId", "appId", "orchestratorAgentId"] {
        if let Some(entry) = record.get(key)
            && (entry.is_string() || entry.is_null())
        {
            patch.insert(key.to_string(), entry.clone());
        }
    }
    if let Some(entry) = record.get("lastErrorCode")
        && (entry.is_null()
            || entry.as_str() == Some("invalid_token")
            || entry.as_str() == Some("removed"))
    {
        patch.insert("lastErrorCode".to_string(), entry.clone());
    }
    Value::Object(patch)
}

fn message_target(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let channel = record
        .get("platformChannelId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "platformChannelId".to_string(),
        Value::String(channel.to_string()),
    );
    out.insert(
        "replyThreadId".to_string(),
        opt_text_or_null(record.get("replyThreadId")),
    );
    Ok(Value::Object(out))
}

fn message_body(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mut buttons = Vec::new();
    if let Some(items) = record.get("buttons").and_then(Value::as_array) {
        for item in items {
            let Some(entry) = item.as_object() else {
                continue;
            };
            let action = entry.get("action").and_then(Value::as_str).unwrap_or("");
            if !matches!(action, "accept" | "decline" | "stop") {
                continue;
            }
            let Some(label) = entry.get("label").and_then(Value::as_str) else {
                continue;
            };
            let Some(token) = entry.get("token").and_then(Value::as_str) else {
                continue;
            };
            let mut button = Map::new();
            button.insert("action".to_string(), Value::String(action.to_string()));
            button.insert("label".to_string(), Value::String(label.to_string()));
            button.insert("token".to_string(), Value::String(token.to_string()));
            if let Some(style) = entry.get("style").and_then(Value::as_str)
                && (style == "primary" || style == "danger")
            {
                button.insert("style".to_string(), Value::String(style.to_string()));
            }
            buttons.push(Value::Object(button));
        }
    }
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(text.to_string()));
    if !buttons.is_empty() {
        out.insert("buttons".to_string(), Value::Array(buttons));
    }
    Ok(Value::Object(out))
}

fn post_ping(value: Option<&Value>) -> Option<Value> {
    let record = value?.as_object()?;
    let text = record.get("text")?.as_str()?;
    let user_ids = record.get("userIds")?.as_array()?;
    let mut out = Map::new();
    out.insert(
        "userIds".to_string(),
        Value::Array(
            user_ids
                .iter()
                .filter_map(Value::as_str)
                .map(|id| Value::String(id.to_string()))
                .collect(),
        ),
    );
    out.insert("text".to_string(), Value::String(text.to_string()));
    if let Some(channel) = record.get("platformChannelId").and_then(Value::as_str) {
        out.insert(
            "platformChannelId".to_string(),
            Value::String(channel.to_string()),
        );
    }
    if let Some(key) = record.get("threadKey").and_then(Value::as_str) {
        out.insert("threadKey".to_string(), Value::String(key.to_string()));
    }
    Some(Value::Object(out))
}

fn out_posted(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    if record.get("posted") != Some(&Value::Bool(true)) {
        return Err(invalid());
    }
    let message_id = record
        .get("messageId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("posted".to_string(), Value::Bool(true));
    out.insert(
        "messageId".to_string(),
        Value::String(message_id.to_string()),
    );
    if let Some(url) = record.get("url").and_then(Value::as_str) {
        out.insert("url".to_string(), Value::String(url.to_string()));
    }
    if let Some(ping) = post_ping(record.get("ping")) {
        out.insert("ping".to_string(), ping);
    }
    Ok(Value::Object(out))
}

fn out_posted_or_error(value: Option<&Value>) -> Result<Value, String> {
    let record = value.and_then(Value::as_object).ok_or_else(invalid)?;
    if record.get("posted") == Some(&Value::Bool(true)) {
        let mut out = Map::new();
        out.insert("posted".to_string(), Value::Bool(true));
        if let Some(message_id) = record.get("messageId").and_then(Value::as_str) {
            out.insert(
                "messageId".to_string(),
                Value::String(message_id.to_string()),
            );
        }
        if let Some(items) = record.get("skippedFiles").and_then(Value::as_array) {
            out.insert(
                "skippedFiles".to_string(),
                Value::Array(
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|name| Value::String(name.to_string()))
                        .collect(),
                ),
            );
        }
        if let Some(ping) = post_ping(record.get("ping")) {
            out.insert("ping".to_string(), ping);
        }
        return Ok(Value::Object(out));
    }
    let mut out = Map::new();
    out.insert(
        "error".to_string(),
        Value::String(
            record
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ),
    );
    out.insert("failure".to_string(), Value::String("unknown".to_string()));
    Ok(Value::Object(out))
}

fn out_result(value: Option<&Value>) -> Result<Value, String> {
    if let Some(record) = value.and_then(Value::as_object)
        && record.get("posted") == Some(&Value::Bool(true))
        && record.get("messageId").is_some_and(Value::is_string)
        && !record.get("skippedFiles").is_some_and(Value::is_array)
    {
        return out_posted(value.unwrap());
    }
    out_posted_or_error(value)
}

fn out_error(value: Option<&Value>) -> Result<Value, String> {
    let record = value.and_then(Value::as_object).ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "error".to_string(),
        Value::String(
            record
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ),
    );
    out.insert("failure".to_string(), Value::String("unknown".to_string()));
    if let Some(ping) = post_ping(record.get("ping")) {
        out.insert("ping".to_string(), ping);
    }
    Ok(Value::Object(out))
}

fn send_plan(value: Option<&Value>) -> Result<Value, String> {
    let Some(record) = value.and_then(Value::as_object) else {
        return Ok(json!({ "failure": "not-running" }));
    };
    if record.get("failure").and_then(Value::as_str) == Some("not-running") {
        return Ok(json!({ "failure": "not-running" }));
    }
    let target = record.get("target").ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "react".to_string(),
        Value::Bool(
            record
                .get("react")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
    );
    out.insert("target".to_string(), message_target(target)?);
    Ok(Value::Object(out))
}

fn messaging_connection(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let platform = record
        .get("platform")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if !matches!(
        platform,
        "slack" | "discord" | "telegram" | "whatsapp" | "whatsapp-agent"
    ) {
        return Err(invalid());
    }
    let workspace_id = record
        .get("workspaceId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let workspace_name = record
        .get("workspaceName")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let enabled = record
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let state = record
        .get("state")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if !matches!(
        state,
        "connected"
            | "connecting"
            | "reconnecting"
            | "rate_limited"
            | "paused"
            | "error"
            | "invalid_token"
            | "missing_scope"
            | "relay_unavailable"
            | "removed"
            | "secret_storage_unavailable"
            | "not_linked"
    ) {
        return Err(invalid());
    }
    let credentials = record
        .get("credentials")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if !matches!(credentials, "missing" | "saved" | "unreadable") {
        return Err(invalid());
    }
    let mut out = Map::new();
    out.insert(
        "workspaceId".to_string(),
        Value::String(workspace_id.to_string()),
    );
    out.insert("platform".to_string(), Value::String(platform.to_string()));
    out.insert("enabled".to_string(), Value::Bool(enabled));
    out.insert("state".to_string(), Value::String(state.to_string()));
    out.insert(
        "workspaceName".to_string(),
        Value::String(workspace_name.to_string()),
    );
    out.insert(
        "botUserId".to_string(),
        opt_text_or_null(record.get("botUserId")),
    );
    out.insert(
        "missingScopes".to_string(),
        Value::Array(string_list(record.get("missingScopes"))),
    );
    out.insert(
        "retryAt".to_string(),
        opt_text_or_null(record.get("retryAt")),
    );
    out.insert(
        "credentials".to_string(),
        Value::String(credentials.to_string()),
    );
    out.insert(
        "orchestratorAgentId".to_string(),
        opt_text_or_null(record.get("orchestratorAgentId")),
    );
    Ok(Value::Object(out))
}

fn pending_final(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let reaction = match record.get("reaction").and_then(Value::as_str) {
        Some("done") => Value::String("done".to_string()),
        Some("failed") => Value::String("failed".to_string()),
        Some("stopped") => Value::String("stopped".to_string()),
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert(
        "answer".to_string(),
        Value::Bool(
            record
                .get("answer")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
    );
    out.insert(
        "text".to_string(),
        Value::String(
            record
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ),
    );
    out.insert("reaction".to_string(), reaction);
    if record.get("replacesAnswer") == Some(&Value::Bool(true)) {
        out.insert("replacesAnswer".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(out))
}

fn pending_approval(value: &Value) -> Result<Option<Value>, String> {
    let Some(record) = value.as_object() else {
        return Ok(None);
    };
    let request_id = record.get("requestId");
    let valid_request_id = request_id.is_some_and(|entry| entry.is_string() || entry.is_number());
    let connection_id = record.get("connectionId").and_then(Value::as_str);
    let accept = record.get("accept").and_then(Value::as_str);
    let decline = record.get("decline").and_then(Value::as_str);
    let text = record.get("text").and_then(Value::as_str);
    if !valid_request_id
        || connection_id.is_none()
        || accept.is_none()
        || decline.is_none()
        || text.is_none()
    {
        return Ok(None);
    }
    let target = message_target(record.get("target").ok_or_else(invalid)?)?;
    let mut out = Map::new();
    out.insert("requestId".to_string(), request_id.unwrap().clone());
    out.insert(
        "connectionId".to_string(),
        Value::String(connection_id.unwrap().to_string()),
    );
    out.insert("target".to_string(), target);
    out.insert(
        "allowedUserId".to_string(),
        opt_text_or_null(record.get("allowedUserId")),
    );
    out.insert(
        "accept".to_string(),
        Value::String(accept.unwrap().to_string()),
    );
    out.insert(
        "decline".to_string(),
        Value::String(decline.unwrap().to_string()),
    );
    out.insert("text".to_string(), Value::String(text.unwrap().to_string()));
    out.insert(
        "messageId".to_string(),
        opt_text_or_null(record.get("messageId")),
    );
    out.insert(
        "answered".to_string(),
        Value::Bool(
            record
                .get("answered")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
    );
    out.insert(
        "posting".to_string(),
        Value::Bool(
            record
                .get("posting")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
    );
    Ok(Some(Value::Object(out)))
}

fn pending_approval_list(value: Option<&Value>) -> Result<Value, String> {
    let mut out = Vec::new();
    if let Some(items) = value.and_then(Value::as_array) {
        for item in items {
            if let Some(parsed) = pending_approval(item)? {
                out.push(parsed);
            }
        }
    }
    Ok(Value::Array(out))
}

fn reply_to(value: Option<&Value>) -> Value {
    value.and_then(parse_reply_to).unwrap_or(Value::Null)
}

fn inbound_files_value(value: Option<&Value>) -> Value {
    Value::Array(inbound_files(value))
}

fn required_mention_fields(record: &Map<String, Value>, keys: &[&str]) -> Result<(), String> {
    for key in keys {
        record
            .get(*key)
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
    }
    Ok(())
}

fn discord_mention(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    required_mention_fields(
        record,
        &[
            "connectionId",
            "serverName",
            "channelId",
            "channelName",
            "messageId",
            "authorId",
            "authorName",
            "text",
            "receivedAt",
        ],
    )?;
    let mut out = Map::new();
    for key in [
        "connectionId",
        "serverName",
        "channelId",
        "channelName",
        "messageId",
        "authorId",
        "authorName",
    ] {
        out.insert(key.to_string(), record.get(key).unwrap().clone());
    }
    out.insert(
        "authorRoleIds".to_string(),
        Value::Array(string_list(record.get("authorRoleIds"))),
    );
    out.insert("text".to_string(), record.get("text").unwrap().clone());
    out.insert(
        "files".to_string(),
        inbound_files_value(record.get("files")),
    );
    out.insert(
        "receivedAt".to_string(),
        record.get("receivedAt").unwrap().clone(),
    );
    Ok(Value::Object(out))
}

fn telegram_mention(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    required_mention_fields(
        record,
        &[
            "connectionId",
            "chatName",
            "chatId",
            "threadKey",
            "messageId",
            "authorId",
            "authorName",
            "text",
            "receivedAt",
        ],
    )?;
    let mut out = Map::new();
    for key in [
        "connectionId",
        "chatName",
        "chatId",
        "threadKey",
        "messageId",
        "authorId",
        "authorName",
        "text",
        "receivedAt",
    ] {
        out.insert(key.to_string(), record.get(key).unwrap().clone());
    }
    Ok(Value::Object(out))
}

fn slack_mention(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    required_mention_fields(
        record,
        &[
            "connectionId",
            "workspaceName",
            "channelId",
            "channelName",
            "messageId",
            "threadId",
            "authorId",
            "authorName",
            "text",
            "receivedAt",
        ],
    )?;
    let mut out = Map::new();
    for key in [
        "connectionId",
        "workspaceName",
        "channelId",
        "channelName",
        "messageId",
        "threadId",
        "authorId",
        "authorName",
        "text",
    ] {
        out.insert(key.to_string(), record.get(key).unwrap().clone());
    }
    out.insert(
        "files".to_string(),
        inbound_files_value(record.get("files")),
    );
    out.insert(
        "receivedAt".to_string(),
        record.get("receivedAt").unwrap().clone(),
    );
    Ok(Value::Object(out))
}

fn receive_input(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    for key in [
        "connectionId",
        "agentId",
        "platformChannelId",
        "threadKey",
        "title",
        "idempotencyKey",
        "text",
    ] {
        record
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
    }
    let is_direct = record
        .get("isDirect")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let origin = record
        .get("origin")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    required_mention_fields(origin, &["authorId", "authorName", "platformMessageId"])?;
    let reply = reply_to(origin.get("replyTo"));
    let mut origin_out = Map::new();
    origin_out.insert(
        "authorId".to_string(),
        origin.get("authorId").unwrap().clone(),
    );
    origin_out.insert(
        "authorName".to_string(),
        origin.get("authorName").unwrap().clone(),
    );
    origin_out.insert(
        "platformMessageId".to_string(),
        origin.get("platformMessageId").unwrap().clone(),
    );
    if let Some(mentioned) = origin.get("mentioned").and_then(Value::as_bool) {
        origin_out.insert("mentioned".to_string(), Value::Bool(mentioned));
    }
    if !reply.is_null() {
        origin_out.insert("replyTo".to_string(), reply);
    }
    let mut out = Map::new();
    for key in ["connectionId", "agentId", "platformChannelId", "threadKey"] {
        out.insert(key.to_string(), record.get(key).unwrap().clone());
    }
    out.insert("isDirect".to_string(), Value::Bool(is_direct));
    out.insert("title".to_string(), record.get("title").unwrap().clone());
    out.insert("origin".to_string(), Value::Object(origin_out));
    out.insert("text".to_string(), record.get("text").unwrap().clone());
    out.insert(
        "sourcePaths".to_string(),
        Value::Array(string_list(record.get("sourcePaths"))),
    );
    out.insert(
        "idempotencyKey".to_string(),
        record.get("idempotencyKey").unwrap().clone(),
    );
    Ok(Value::Object(out))
}

fn selected_files(value: Option<&Value>) -> Value {
    let mut out = Vec::new();
    if let Some(items) = value.and_then(Value::as_array) {
        for item in items {
            let Some(record) = item.as_object() else {
                continue;
            };
            let Some(label) = record.get("label").and_then(Value::as_str) else {
                continue;
            };
            let Some(file) = record.get("file").and_then(parse_inbound_file) else {
                continue;
            };
            let mut entry = Map::new();
            entry.insert("file".to_string(), file);
            entry.insert("label".to_string(), Value::String(label.to_string()));
            out.push(Value::Object(entry));
        }
    }
    Value::Array(out)
}

fn recent_messages(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let mut messages = Vec::new();
    if let Some(items) = record.get("messages").and_then(Value::as_array) {
        for item in items {
            let Some(entry) = item.as_object() else {
                continue;
            };
            let Some(id) = entry.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(author_name) = entry.get("authorName").and_then(Value::as_str) else {
                continue;
            };
            let Some(text) = entry.get("text").and_then(Value::as_str) else {
                continue;
            };
            let Some(sent_at) = entry.get("sentAt").and_then(Value::as_str) else {
                continue;
            };
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(id.to_string()));
            out.insert(
                "authorName".to_string(),
                Value::String(author_name.to_string()),
            );
            out.insert("text".to_string(), Value::String(text.to_string()));
            out.insert("sentAt".to_string(), Value::String(sent_at.to_string()));
            out.insert("files".to_string(), inbound_files_value(entry.get("files")));
            if let Some(direction) = entry.get("direction").and_then(Value::as_str)
                && (direction == "incoming" || direction == "outgoing")
            {
                out.insert(
                    "direction".to_string(),
                    Value::String(direction.to_string()),
                );
            }
            messages.push(Value::Object(out));
        }
    }
    let mut out = Map::new();
    out.insert("messages".to_string(), Value::Array(messages));
    if let Some(note) = record.get("note").and_then(Value::as_str) {
        out.insert("note".to_string(), Value::String(note.to_string()));
    }
    Ok(Value::Object(out))
}

fn too_large_snapshot(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "isError".to_string(),
        Value::Bool(record.get("isError") == Some(&Value::Bool(true))),
    );
    out.insert("code".to_string(), opt_text_or_null(record.get("code")));
    out.insert(
        "message".to_string(),
        Value::String(
            record
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ),
    );
    Ok(Value::Object(out))
}

fn telegram_not_ready_snapshot(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    required_mention_fields(
        record,
        &[
            "state",
            "relayUnavailableText",
            "serviceUnavailableText",
            "relayCertificateText",
            "relayUnreachableText",
        ],
    )?;
    let mut out = Map::new();
    out.insert("state".to_string(), record.get("state").unwrap().clone());
    out.insert(
        "failure".to_string(),
        opt_text_or_null(record.get("failure")),
    );
    for key in [
        "relayUnavailableText",
        "serviceUnavailableText",
        "relayCertificateText",
        "relayUnreachableText",
    ] {
        out.insert(key.to_string(), record.get(key).unwrap().clone());
    }
    Ok(Value::Object(out))
}

fn refusal_snapshot(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let no_account = record
        .get("noAccountText")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "whatsappRefusedCode".to_string(),
        opt_text_or_null(record.get("whatsappRefusedCode")),
    );
    out.insert(
        "isError".to_string(),
        Value::Bool(record.get("isError") == Some(&Value::Bool(true))),
    );
    out.insert(
        "message".to_string(),
        opt_text_or_null(record.get("message")),
    );
    out.insert(
        "discordCode".to_string(),
        opt_text_or_null(record.get("discordCode")),
    );
    out.insert(
        "telegramCode".to_string(),
        opt_text_or_null(record.get("telegramCode")),
    );
    out.insert(
        "telegramMessage".to_string(),
        opt_text_or_null(record.get("telegramMessage")),
    );
    out.insert(
        "apiCode".to_string(),
        opt_text_or_null(record.get("apiCode")),
    );
    out.insert(
        "noAccountText".to_string(),
        Value::String(no_account.to_string()),
    );
    Ok(Value::Object(out))
}

fn flow_value(run: fn(Value) -> Result<Value, String>, request: Value) -> Result<Value, String> {
    let reply = run(request)?;
    Ok(reply.get("value").cloned().unwrap_or(Value::Null))
}

fn credits_hold(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let reason = if record.get("reason").and_then(Value::as_str) == Some("agentsOff") {
        "agentsOff"
    } else {
        "balance"
    };
    let mut out = Map::new();
    out.insert("reason".to_string(), Value::String(reason.to_string()));
    out.insert(
        "images".to_string(),
        record
            .get("images")
            .filter(|value| value.is_number())
            .cloned()
            .unwrap_or_else(|| Value::from(0)),
    );
    out.insert(
        "videos".to_string(),
        record
            .get("videos")
            .filter(|value| value.is_number())
            .cloned()
            .unwrap_or_else(|| Value::from(0)),
    );
    out.insert(
        "cost".to_string(),
        record
            .get("cost")
            .filter(|value| value.is_number())
            .cloned()
            .unwrap_or_else(|| Value::from(0)),
    );
    out.insert(
        "balance".to_string(),
        record
            .get("balance")
            .filter(|value| value.is_number())
            .cloned()
            .unwrap_or(Value::Null),
    );
    out.insert(
        "canEnable".to_string(),
        Value::Bool(record.get("canEnable") == Some(&Value::Bool(true))),
    );
    Ok(Value::Object(out))
}

fn as_tool_answer(value: &Value, fallback_decision: &str) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let decision = match record.get("decision").and_then(Value::as_str) {
        Some("accept") => "accept",
        Some("decline") => "decline",
        Some("cancel") => "cancel",
        _ => fallback_decision,
    };
    let via = match record.get("via").and_then(Value::as_str) {
        Some("remote") => "remote",
        Some("local") => "local",
        Some("automatic") => "automatic",
        _ => "local",
    };
    let choice = match record.get("choice") {
        Some(entry) if !entry.is_null() => parse_media_choice(entry),
        _ => None,
    };
    let phone = match record.get("phone") {
        Some(entry) if !entry.is_null() => parse_feedback_phone(entry),
        _ => None,
    };
    let mut out = Map::new();
    out.insert("decision".to_string(), Value::String(decision.to_string()));
    out.insert("via".to_string(), Value::String(via.to_string()));
    if let Some(phone) = phone {
        out.insert("phone".to_string(), phone);
    }
    if let Some(choice) = choice
        && decision == "accept"
    {
        out.insert("choice".to_string(), choice);
    }
    Ok(Value::Object(out))
}

fn credits_hold_answer(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    let action = match record.get("action").and_then(Value::as_str) {
        Some("continue") => "continue",
        Some("skip") => "skip",
        Some("mute") => "mute",
        _ => return Value::Null,
    };
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    if let Some(via) = record.get("via").and_then(Value::as_str)
        && matches!(via, "remote" | "local" | "automatic")
    {
        out.insert("via".to_string(), Value::String(via.to_string()));
    }
    if record.get("enabled") == Some(&Value::Bool(true)) {
        out.insert("enabled".to_string(), Value::Bool(true));
    }
    Value::Object(out)
}

fn dynamic_tool_result(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    let Some(success) = record.get("success").and_then(Value::as_bool) else {
        return Value::Null;
    };
    let Some(items) = record.get("contentItems").and_then(Value::as_array) else {
        return Value::Null;
    };
    let mut content_items = Vec::new();
    for item in items {
        let Some(entry) = item.as_object() else {
            continue;
        };
        if entry.get("type").and_then(Value::as_str) == Some("inputText")
            && let Some(text) = entry.get("text").and_then(Value::as_str)
        {
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("inputText".to_string()));
            out.insert("text".to_string(), Value::String(text.to_string()));
            content_items.push(Value::Object(out));
        }
    }
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(success));
    out.insert("contentItems".to_string(), Value::Array(content_items));
    Value::Object(out)
}

fn vault_skip_plan(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    let Some(skipped) = record.get("skipped").and_then(Value::as_str) else {
        return Value::Null;
    };
    let card = match record.get("card").and_then(Value::as_str) {
        Some(
            card @ ("agent-script" | "field-kind" | "login-choice" | "no-secret"
            | "vault-unreadable"),
        ) => Some(card),
        _ => None,
    };
    let mut out = Map::new();
    if let Some(login_id) = record.get("loginId").and_then(Value::as_str) {
        out.insert("loginId".to_string(), Value::String(login_id.to_string()));
    }
    out.insert("skipped".to_string(), Value::String(skipped.to_string()));
    if let Some(card) = card {
        out.insert("card".to_string(), Value::String(card.to_string()));
    }
    Value::Object(out)
}

fn owner_card_call_value(value: &Value) -> Value {
    let Some(record) = value.as_object() else {
        return Value::Null;
    };
    let (Some(key), Some(scope), Some(thread_id), Some(turn_id)) = (
        record.get("key").and_then(Value::as_str),
        record.get("scope").and_then(Value::as_str),
        record.get("threadId").and_then(Value::as_str),
        record.get("turnId").and_then(Value::as_str),
    ) else {
        return Value::Null;
    };
    let mut out = Map::new();
    out.insert("key".to_string(), Value::String(key.to_string()));
    out.insert("scope".to_string(), Value::String(scope.to_string()));
    out.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    out.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    Value::Object(out)
}

fn attention_tool_answer(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = input
        .get("flow")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let fallback = input
        .get("decision")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let request = json!({
        "op": "attentionFlow.toolAnswer",
        "instance": flow,
        "decision": input.get("decision").cloned().unwrap_or(Value::Null),
        "responder": input.get("responder").cloned().unwrap_or(Value::Null),
        "choice": input.get("choice").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::attention_flow::run, request)?;
    as_tool_answer(&value, &fallback)
}

fn attention_owner_card_call(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = input
        .get("flow")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let request = json!({
        "op": "attentionFlow.ownerCardCall",
        "instance": flow,
        "approval": input.get("approval").cloned().unwrap_or(Value::Null),
        "params": input.get("params").cloned().unwrap_or(Value::Null),
        "answerBeforePresent": input.get("answerBeforePresent").cloned().unwrap_or(Value::Bool(false)),
        "dynamic": input.get("dynamic").cloned().unwrap_or(Value::Bool(false))
    });
    let value = flow_value(crate::attention_flow::run, request)?;
    Ok(owner_card_call_value(&value))
}

fn attention_vault_change(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = input
        .get("flow")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let request = json!({
        "op": "attentionFlow.vaultChange",
        "instance": flow,
        "args": input.get("args").cloned().unwrap_or(Value::Null),
        "twoStepKeyInvalid": input.get("twoStepKeyInvalid").cloned().unwrap_or(Value::Bool(false)),
        "urlOrigin": input.get("urlOrigin").cloned().unwrap_or(Value::Null),
        "urlHttp": input.get("urlHttp").cloned().unwrap_or(Value::Bool(false)),
        "urlHostname": input.get("urlHostname").cloned().unwrap_or(Value::Null)
    });
    let result = flow_value(crate::attention_flow::run, request)?;
    let record = result.as_object().ok_or_else(invalid)?;
    if let Some(error) = record.get("error").and_then(Value::as_str) {
        return Ok(Value::String(error.to_string()));
    }
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
    let args = input
        .get("args")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    if kind == "newLogin" {
        let Some(login) = record.get("login").and_then(Value::as_object) else {
            return Err(invalid());
        };
        let (Some(origin), Some(username), Some(password)) = (
            login.get("origin").and_then(Value::as_str),
            login.get("username").and_then(Value::as_str),
            login.get("password").and_then(Value::as_str),
        ) else {
            return Err(invalid());
        };
        let mut login_out = Map::new();
        login_out.insert("origin".to_string(), Value::String(origin.to_string()));
        login_out.insert("username".to_string(), Value::String(username.to_string()));
        login_out.insert("password".to_string(), Value::String(password.to_string()));
        out.insert("login".to_string(), Value::Object(login_out));
        if let Some(key) = record.get("twoStepKey").and_then(Value::as_str) {
            out.insert("twoStepKey".to_string(), Value::String(key.to_string()));
        }
        return Ok(Value::Object(out));
    }
    if kind == "login" {
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            return Err(invalid());
        };
        out.insert("id".to_string(), Value::String(id.to_string()));
        if let Some(username) = record.get("username").and_then(Value::as_str) {
            out.insert("username".to_string(), Value::String(username.to_string()));
        }
        if let Some(password) = record.get("password").and_then(Value::as_str) {
            out.insert("password".to_string(), Value::String(password.to_string()));
        }
        if let Some(key) = record.get("twoStepKey").and_then(Value::as_str) {
            out.insert("twoStepKey".to_string(), Value::String(key.to_string()));
        }
        return Ok(Value::Object(out));
    }
    if kind == "card" {
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            return Err(invalid());
        };
        out.insert("id".to_string(), Value::String(id.to_string()));
        if let Some(label) = record.get("label").and_then(Value::as_str) {
            out.insert("label".to_string(), Value::String(label.to_string()));
        }
        if let Some(name) = record.get("nameOnCard").and_then(Value::as_str) {
            out.insert("nameOnCard".to_string(), Value::String(name.to_string()));
        }
        if let Some(value) = record.get("expMonth").filter(|value| value.is_number()) {
            out.insert("expMonth".to_string(), value.clone());
        }
        if let Some(value) = record.get("expYear").filter(|value| value.is_number()) {
            out.insert("expYear".to_string(), value.clone());
        }
        let billing = match record.get("billingContactId").and_then(Value::as_str) {
            Some(id) => Some(Value::String(id.to_string())),
            None => {
                if matches!(args.get("billingContactId"), Some(Value::Null)) {
                    Some(Value::Null)
                } else {
                    None
                }
            }
        };
        if let Some(billing) = billing {
            out.insert("billingContactId".to_string(), billing);
        }
        return Ok(Value::Object(out));
    }
    if kind == "contact" {
        let Some(fields) = record.get("fields").and_then(Value::as_object) else {
            return Err(invalid());
        };
        let mut out_fields = Map::new();
        for key in [
            "label",
            "fullName",
            "address",
            "address2",
            "city",
            "region",
            "postalCode",
            "country",
            "phone",
            "email",
        ] {
            if let Some(value) = fields.get(key).and_then(Value::as_str) {
                out_fields.insert(key.to_string(), Value::String(value.to_string()));
            }
        }
        let mut contact = Map::new();
        contact.insert("kind".to_string(), Value::String("contact".to_string()));
        if let Some(id) = record.get("id").and_then(Value::as_str) {
            contact.insert("id".to_string(), Value::String(id.to_string()));
        }
        contact.insert("fields".to_string(), Value::Object(out_fields));
        return Ok(Value::Object(contact));
    }
    Err(invalid())
}

fn numeric_or_nan(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Number(number)) => Value::Number(number.clone()),
        _ => Value::Null,
    }
}

fn attention_entered_vault_item(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = input
        .get("flow")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let request = json!({
        "op": "attentionFlow.enteredVaultItem",
        "instance": flow,
        "kind": input.get("kind").cloned().unwrap_or(Value::Null),
        "values": input.get("values").cloned().unwrap_or(Value::Null)
    });
    let result = flow_value(crate::attention_flow::run, request)?;
    if result.is_null() {
        return Ok(Value::Null);
    }
    let record = result.as_object().ok_or_else(invalid)?;
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind == "login" {
        let (Some(website), Some(username), Some(password)) = (
            record.get("website").and_then(Value::as_str),
            record.get("username").and_then(Value::as_str),
            record.get("password").and_then(Value::as_str),
        ) else {
            return Ok(Value::Null);
        };
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("login".to_string()));
        out.insert("id".to_string(), Value::Null);
        out.insert("website".to_string(), Value::String(website.to_string()));
        out.insert("username".to_string(), Value::String(username.to_string()));
        out.insert(
            "notes".to_string(),
            Value::String(
                record
                    .get("notes")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
        );
        out.insert("password".to_string(), Value::String(password.to_string()));
        return Ok(Value::Object(out));
    }
    if kind == "card" {
        let Some(number) = record.get("number").and_then(Value::as_str) else {
            return Ok(Value::Null);
        };
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("card".to_string()));
        out.insert("id".to_string(), Value::Null);
        out.insert(
            "label".to_string(),
            Value::String(
                record
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
        );
        out.insert(
            "nameOnCard".to_string(),
            Value::String(
                record
                    .get("nameOnCard")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
        );
        out.insert(
            "expMonth".to_string(),
            numeric_or_nan(record.get("expMonth")),
        );
        out.insert("expYear".to_string(), numeric_or_nan(record.get("expYear")));
        out.insert("billingContactId".to_string(), Value::Null);
        out.insert("number".to_string(), Value::String(number.to_string()));
        out.insert(
            "securityCode".to_string(),
            opt_text_or_null(record.get("securityCode")),
        );
        return Ok(Value::Object(out));
    }
    if kind == "contact" {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("contact".to_string()));
        out.insert("id".to_string(), Value::Null);
        for key in [
            "label",
            "fullName",
            "address",
            "address2",
            "city",
            "region",
            "postalCode",
            "country",
            "phone",
            "email",
        ] {
            out.insert(
                key.to_string(),
                Value::String(
                    record
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
        }
        return Ok(Value::Object(out));
    }
    Ok(Value::Null)
}

fn parse_built_in_client(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let resource = record.get("resource")?.as_str()?;
    let issuer = record.get("issuer")?.as_str()?;
    let client_id = record.get("clientId")?.as_str()?;
    let redirect_url = record.get("redirectUrl")?.as_str()?;
    let mut out = Map::new();
    out.insert("resource".to_string(), Value::String(resource.to_string()));
    out.insert("issuer".to_string(), Value::String(issuer.to_string()));
    out.insert("clientId".to_string(), Value::String(client_id.to_string()));
    out.insert(
        "redirectUrl".to_string(),
        Value::String(redirect_url.to_string()),
    );
    Some(Value::Object(out))
}

fn mcp_built_in_clients(input: &Map<String, Value>) -> Result<Value, String> {
    let resource = input.get("resource").cloned().unwrap_or(Value::Null);
    let request = json!({ "op": "mcpOAuthFlow.builtInMcpClientsDefault", "resource": resource });
    let value = flow_value(crate::mcp_oauth_flow::run, request)?;
    let out: Vec<Value> = value
        .as_array()
        .map(|items| items.iter().filter_map(parse_built_in_client).collect())
        .unwrap_or_default();
    Ok(Value::Array(out))
}

fn mcp_built_in_client(input: &Map<String, Value>) -> Result<Value, String> {
    let request = json!({
        "op": "mcpOAuthFlow.builtInMcpClientDefault",
        "resource": input.get("resource").cloned().unwrap_or(Value::Null),
        "issuer": input.get("issuer").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::mcp_oauth_flow::run, request)?;
    Ok(parse_built_in_client(&value).unwrap_or(Value::Null))
}

fn parse_app_summary(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    let Some(client_id) = record.get("clientId").and_then(Value::as_str) else {
        return Value::Null;
    };
    let Some(secret_saved) = record.get("secretSaved").and_then(Value::as_bool) else {
        return Value::Null;
    };
    let Some(scope) = record.get("scope").and_then(Value::as_str) else {
        return Value::Null;
    };
    let mut out = Map::new();
    out.insert("clientId".to_string(), Value::String(client_id.to_string()));
    out.insert("secretSaved".to_string(), Value::Bool(secret_saved));
    out.insert("scope".to_string(), Value::String(scope.to_string()));
    Value::Object(out)
}

fn delta_value(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    let (Some(session_id), Some(text)) = (
        record.get("sessionId").and_then(Value::as_str),
        record.get("text").and_then(Value::as_str),
    ) else {
        return Value::Null;
    };
    let mut out = Map::new();
    out.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    out.insert("text".to_string(), Value::String(text.to_string()));
    Value::Object(out)
}

fn messaging_activity_value(value: Option<&Value>, files_override: Option<&Value>) -> Value {
    value
        .and_then(|entry| parse_messaging_activity(entry, files_override))
        .unwrap_or(Value::Null)
}

fn deliver_result(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return json!({ "failure": "unknown" });
    };
    if record.get("posted") == Some(&Value::Bool(true)) {
        return json!({ "posted": true });
    }
    if let Some(failure) = record.get("failure").and_then(Value::as_str)
        && matches!(failure, "gone" | "not-running" | "refused" | "unknown")
    {
        return json!({ "failure": failure });
    }
    json!({ "failure": "unknown" })
}

fn routine_options(value: Option<&Value>) -> Value {
    let mut out = Vec::new();
    if let Some(items) = value.and_then(Value::as_array) {
        for item in items {
            let Some(record) = item.as_object() else {
                continue;
            };
            let Some(connection_id) = record.get("connectionId").and_then(Value::as_str) else {
                continue;
            };
            let Some(platform) = record.get("platform").and_then(Value::as_str) else {
                continue;
            };
            if !matches!(
                platform,
                "slack" | "discord" | "telegram" | "whatsapp" | "whatsapp-agent"
            ) {
                continue;
            }
            let Some(connection_name) = record.get("connectionName").and_then(Value::as_str) else {
                continue;
            };
            let Some(places_failed) = record.get("placesFailed").and_then(Value::as_bool) else {
                continue;
            };
            let Some(places_raw) = record.get("places").and_then(Value::as_array) else {
                continue;
            };
            let mut places = Vec::new();
            for place in places_raw {
                let Some(entry) = place.as_object() else {
                    continue;
                };
                let (Some(id), Some(name)) = (
                    entry.get("id").and_then(Value::as_str),
                    entry.get("name").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let mut out_place = Map::new();
                out_place.insert("id".to_string(), Value::String(id.to_string()));
                out_place.insert("name".to_string(), Value::String(name.to_string()));
                places.push(Value::Object(out_place));
            }
            let mut option = Map::new();
            option.insert(
                "connectionId".to_string(),
                Value::String(connection_id.to_string()),
            );
            option.insert("platform".to_string(), Value::String(platform.to_string()));
            option.insert(
                "connectionName".to_string(),
                Value::String(connection_name.to_string()),
            );
            option.insert("places".to_string(), Value::Array(places));
            option.insert("placesFailed".to_string(), Value::Bool(places_failed));
            out.push(Value::Object(option));
        }
    }
    Value::Array(out)
}

fn teammate_requests(value: Option<&Value>) -> Value {
    let mut out = Vec::new();
    if let Some(items) = value.and_then(Value::as_array) {
        for item in items {
            let Some(record) = item.as_object() else {
                continue;
            };
            let (Some(agent_id), Some(behind)) = (
                record.get("agentId").and_then(Value::as_str),
                record.get("behindOtherWork").and_then(Value::as_bool),
            ) else {
                continue;
            };
            let mut entry = Map::new();
            entry.insert("agentId".to_string(), Value::String(agent_id.to_string()));
            entry.insert("behindOtherWork".to_string(), Value::Bool(behind));
            out.push(Value::Object(entry));
        }
    }
    Value::Array(out)
}

fn link_input(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let mut out = Map::new();
    for key in ["connectionId", "agentId", "platformChannelId", "threadKey"] {
        let text = record
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        out.insert(key.to_string(), Value::String(text.to_string()));
    }
    let is_direct = record
        .get("isDirect")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let title = record
        .get("title")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    out.insert("isDirect".to_string(), Value::Bool(is_direct));
    out.insert("title".to_string(), Value::String(title.to_string()));
    Ok(Value::Object(out))
}

fn memory_save_input(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let source_turn_id = record
        .get("sourceTurnId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let command_id = record
        .get("commandId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(text.to_string()));
    if let Some(memory_id) = record.get("memoryId").and_then(Value::as_str) {
        out.insert("memoryId".to_string(), Value::String(memory_id.to_string()));
    }
    out.insert(
        "sourceTurnId".to_string(),
        Value::String(source_turn_id.to_string()),
    );
    out.insert(
        "commandId".to_string(),
        Value::String(command_id.to_string()),
    );
    Ok(Value::Object(out))
}

fn history_result(input: &Map<String, Value>) -> Result<Value, String> {
    let history = input
        .get("history")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let scope = input
        .get("scope")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let place = history.get("place").cloned().unwrap_or(Value::Null);
    let platform = history.get("platform").cloned().unwrap_or(Value::Null);
    let note = history.get("note").cloned().unwrap_or(Value::Null);
    let messages = history
        .get("messages")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let request = json!({
        "op": "messagingThreadsFlow.hr",
        "h": { "place": place, "platform": platform, "note": note },
        "s": scope,
        "m": messages
    });
    let value = flow_value(crate::messaging_threads_flow::run, request)?;
    let text = serde_json::to_string(&value).map_err(|_| invalid())?;
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(true));
    out.insert(
        "contentItems".to_string(),
        json!([{ "type": "inputText", "text": text }]),
    );
    Ok(Value::Object(out))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let op = op
        .strip_prefix("messagingOauthLogic.")
        .ok_or_else(invalid)?;
    let value = input.get("value");
    let result = match op {
        "toStringRecord" => to_string_record(value),
        "toConnectionPatch" => connection_patch(value),
        "toMessageTarget" => message_target(value.ok_or_else(invalid)?)?,
        "toMessageBody" => message_body(value.ok_or_else(invalid)?)?,
        "toPostPing" => post_ping(value).unwrap_or(Value::Null),
        "toOutPosted" => out_posted(value.ok_or_else(invalid)?)?,
        "toOutPostedOrError" => out_posted_or_error(value)?,
        "toOutResult" => out_result(value)?,
        "toOutError" => out_error(value)?,
        "toSendPlan" => send_plan(value)?,
        "toMessagingConnection" => messaging_connection(value.ok_or_else(invalid)?)?,
        "toPendingFinal" => pending_final(value.ok_or_else(invalid)?)?,
        "toPendingApproval" => match value {
            Some(entry) => pending_approval(entry)?,
            None => None,
        }
        .unwrap_or(Value::Null),
        "toPendingApprovalList" => pending_approval_list(value)?,
        "toReplyTo" => reply_to(value),
        "toInboundFiles" => inbound_files_value(value),
        "toDiscordMention" => discord_mention(value.ok_or_else(invalid)?)?,
        "toTelegramMention" => telegram_mention(value.ok_or_else(invalid)?)?,
        "toSlackMention" => slack_mention(value.ok_or_else(invalid)?)?,
        "toReceiveInput" => receive_input(value.ok_or_else(invalid)?)?,
        "toSelectedFiles" => selected_files(value),
        "toRecentMessages" => recent_messages(value.ok_or_else(invalid)?)?,
        "toTooLargeSnapshot" => too_large_snapshot(value.ok_or_else(invalid)?)?,
        "toTelegramNotReadySnapshot" => telegram_not_ready_snapshot(value.ok_or_else(invalid)?)?,
        "toRefusalSnapshot" => refusal_snapshot(value.ok_or_else(invalid)?)?,
        "asDelta" => delta_value(value),
        "asMessagingOrigin" => parse_origin(value).unwrap_or(Value::Null),
        "asContextMessage" => value
            .and_then(parse_context_message_value)
            .unwrap_or(Value::Null),
        "asMessagingLink" => value.and_then(parse_messaging_link).unwrap_or(Value::Null),
        "asMessagingActivity" => messaging_activity_value(value, input.get("files")),
        "asPingInput" => value.and_then(parse_ping_input).unwrap_or(Value::Null),
        "asDeliverResult" => deliver_result(value),
        "asRoutineOptions" => routine_options(value),
        "asTeammateRequests" => teammate_requests(value),
        "asLinkInput" => link_input(value.ok_or_else(invalid)?)?,
        "asMemorySaveInput" => memory_save_input(value.ok_or_else(invalid)?)?,
        "asPromptInput" => {
            parse_prompt_input(value.ok_or_else(invalid)?, input.get("fallbackMemories"))?
        }
        "asPromptContext" => parse_prompt_context(value.ok_or_else(invalid)?)?,
        "asEnqueueInput" => parse_enqueue_input(value.ok_or_else(invalid)?)?,
        "asUndeliveredMessage" => undelivered_message(value.ok_or_else(invalid)?)?,
        "historyResult" => history_result(input)?,
        "asCreditsHold" => credits_hold(value.ok_or_else(invalid)?)?,
        "toolAnswer" => attention_tool_answer(input)?,
        "ownerCardCall" => attention_owner_card_call(input)?,
        "vaultChange" => attention_vault_change(input)?,
        "enteredVaultItem" => attention_entered_vault_item(input)?,
        "asToolAnswer" => {
            let fallback = input
                .get("fallbackDecision")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            as_tool_answer(value.ok_or_else(invalid)?, fallback)?
        }
        "asCreditsHoldAnswer" => credits_hold_answer(value),
        "asDynamicToolResult" => dynamic_tool_result(value),
        "asVaultSkipPlan" => vault_skip_plan(value),
        "builtInMcpClients" => mcp_built_in_clients(input)?,
        "builtInMcpClient" => mcp_built_in_client(input)?,
        "parseAppSummary" => parse_app_summary(value),
        "connectionSummary" => connection_summary_op(input)?,
        "connectionStopReason" => connection_stop_reason_op(input)?,
        "delegatedStatus" => delegated_status_op(input)?,
        "approvalMeta" => approval_meta_op(input)?,
        "approvalPending" => approval_pending_op(input)?,
        "approvalResolved" => approval_resolved_op(input)?,
        "approvalAnswerStart" => approval_answer_start_op(input)?,
        "receiveGate" => receive_gate_op(input)?,
        "receiveRoute" => receive_route_op(input)?,
        "receivePrepare" => receive_prepare_op(input)?,
        "receiveInput" => receive_input_op(input)?,
        "outboundPrecheck" => outbound_precheck_op(input)?,
        "outboundUploadDone" => outbound_upload_done_op(input)?,
        "outboundCaption" => outbound_caption_op(input)?,
        "outboundPosted" => outbound_posted_op(input)?,
        "outboundPostFailure" => outbound_post_failure_op(input)?,
        "outboundFinish" => outbound_finish_op(input)?,
        "activityTarget" => activity_target_op(input)?,
        "progressBody" => progress_body_op(input)?,
        "startedBody" => started_body_op(input)?,
        "finalPost" => final_post_op(input)?,
        "filterRecent" => filter_recent_op(input)?,
        "tooLargeSnapshot" => too_large_snapshot_op(input)?,
        "telegramNotReadySnapshot" => telegram_not_ready_snapshot_op(input)?,
        "refusalSnapshot" => refusal_snapshot_op(input)?,
        "outboundSend" => outbound_send_op(input)?,
        "parseOAuthRecord" => parse_oauth_record_rust(value).unwrap_or(Value::Null),
        "parseClientInformation" => value
            .and_then(parse_client_information_rust)
            .unwrap_or(Value::Null),
        "parseClientMetadata" => {
            parse_client_metadata_rust(value.ok_or_else(invalid)?).ok_or_else(invalid)?
        }
        "parseTokens" => value.and_then(parse_tokens_rust).unwrap_or(Value::Null),
        "parseRevocationClient" => parse_revocation_client_rust(value),
        "parseDiscovery" => parse_discovery_rust(value).unwrap_or(Value::Null),
        "takeoverStart" => takeover_start_plan(input)?,
        "takeoverPostPrepare" => takeover_post_prepare(input),
        "localizeErrorMessage" => Value::Bool(matches!(
            text_field(input, "key")?,
            "error.backend.mcpSignInAppIssuerChanged"
                | "error.backend.mcpSignInAppRefused"
                | "error.backend.mcpSignInClientRefused"
                | "error.backend.mcpSignInNoBrowser"
                | "error.backend.mcpSignInNotWebPage"
        )),
        "attentionErrorKind" => match text_field(input, "key")? {
            "error.backend.approvalInactive" | "error.backend.authRequestInactive" => "inactive",
            "error.backend.creditsHoldAdminOnly"
            | "error.backend.approvalOwnerOnly"
            | "error.backend.feedbackNeedsPhone" => "forbidden",
            "error.backend.takeoverInactive" | "error.backend.authSubmitting" => "plain",
            _ => "unknown",
        }
        .into(),
        "requireConnectionError" => match text_field(input, "platform")? {
            "discord" => "error.messaging.discordNotConnected",
            "telegram" => "error.messaging.telegramNotConnected",
            "whatsapp" | "whatsapp-agent" => "error.messaging.whatsappNotConnected",
            _ => "error.messaging.notConnected",
        }
        .into(),
        _ => return Err(invalid()),
    };
    value_result(result)
}

fn parse_context_message_value(value: &Value) -> Option<Value> {
    parse_context_message(value)
}

fn record_field<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    value
        .and_then(Value::as_object)
        .and_then(|record| record.get(key))
}

fn record_str<'a>(value: Option<&'a Value>, key: &str) -> &'a str {
    record_field(value, key)
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn record_bool(value: Option<&Value>, key: &str) -> bool {
    record_field(value, key)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn opt_record_text(value: Option<&Value>, key: &str) -> Value {
    record_field(value, key)
        .and_then(Value::as_str)
        .map_or(Value::Null, |text| Value::String(text.to_string()))
}

fn connection_summary_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let request = json!({
        "op": "messagingFlow.connectionSummary",
        "instance": instance,
        "record": input.get("record").cloned().unwrap_or(Value::Null),
        "credentialsStatus": input.get("credentialsStatus").cloned().unwrap_or(Value::Null),
        "values": input.get("values").cloned().unwrap_or(Value::Null),
        "required": input.get("required").cloned().unwrap_or(Value::Null),
        "liveState": input.get("liveState").cloned().unwrap_or(Value::Null),
        "retryAt": input.get("retryAt").cloned().unwrap_or(Value::Null),
        "missingScopes": input.get("missingScopes").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    messaging_connection(&value)
}

fn connection_stop_reason_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let request = json!({
        "op": "messagingFlow.connectionStopReason",
        "instance": instance,
        "enabled": input.get("enabled").cloned().unwrap_or(Value::Bool(false)),
        "state": input.get("state").cloned().unwrap_or(Value::Null),
        "liveIdentity": input.get("liveIdentity").cloned().unwrap_or(Value::Bool(false)),
        "credentialsStatus": input.get("credentialsStatus").cloned().unwrap_or(Value::Null),
        "migratedTo": input.get("migratedTo").cloned().unwrap_or(Value::Null),
        "relinkedEnabled": input.get("relinkedEnabled").cloned().unwrap_or(Value::Bool(false)),
        "relinkedConnectionId": input.get("relinkedConnectionId").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    let Some(record) = value.as_object() else {
        return Ok(Value::Null);
    };
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("none");
    if kind == "none" || !matches!(kind, "keys" | "access" | "removed" | "moved") {
        return Ok(Value::Null);
    }
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    if kind == "moved" {
        out.insert(
            "relinkedAs".to_string(),
            opt_record_text(Some(&value), "relinkedAs"),
        );
    }
    Ok(Value::Object(out))
}

fn delegated_status_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let requests = input
        .get("requests")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let first = requests.first();
    let count = requests.len() as f64;
    let first_behind = first
        .map(|entry| record_bool(Some(entry), "behindOtherWork"))
        .unwrap_or(false);
    let any_behind = requests
        .iter()
        .any(|entry| record_bool(Some(entry), "behindOtherWork"));
    let agent_name = if requests.len() == 1 {
        first
            .and_then(|entry| record_field(Some(entry), "agentId"))
            .and_then(Value::as_str)
            .and_then(|id| {
                agents.iter().find_map(|agent| {
                    if record_str(Some(agent), "id") == id {
                        record_field(Some(agent), "name")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    } else {
                        None
                    }
                })
            })
    } else {
        None
    };
    let request = json!({
        "op": "messagingFlow.delegatedStatus",
        "instance": instance,
        "requestCount": count,
        "firstBehindOtherWork": first_behind,
        "anyBehindOtherWork": any_behind,
        "agentFound": agent_name.is_some(),
        "agentName": agent_name
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    let array = value.as_array().ok_or_else(invalid)?;
    let code = array.first().and_then(Value::as_f64).unwrap_or(0.0);
    let key = array.get(1).and_then(Value::as_str);
    let agent = array.get(2).and_then(Value::as_str);
    if code == 0.0 {
        return Ok(Value::Null);
    }
    let Some(key) = key else {
        return Err(invalid());
    };
    let mut out = Map::new();
    out.insert("key".to_string(), Value::String(key.to_string()));
    out.insert(
        "agent".to_string(),
        agent.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    Ok(Value::Object(out))
}

fn approval_meta_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let request = json!({
        "op": "messagingFlow.approvalLabels",
        "instance": instance,
        "kind": input.get("kind").cloned().unwrap_or(Value::Null),
        "teammateName": input.get("teammateName").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    let array = value.as_array().ok_or_else(invalid)?;
    let kind_key = array.first().and_then(Value::as_str).ok_or_else(invalid)?;
    let title_key = array.get(1).and_then(Value::as_str).ok_or_else(invalid)?;
    let agent = array.get(2).and_then(Value::as_str);
    let mut out = Map::new();
    out.insert("kindKey".to_string(), Value::String(kind_key.to_string()));
    out.insert("titleKey".to_string(), Value::String(title_key.to_string()));
    out.insert(
        "agent".to_string(),
        agent.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    Ok(Value::Object(out))
}

fn approval_pending_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let request = json!({
        "op": "messagingFlow.approvalPending",
        "instance": instance,
        "requestId": input.get("requestId").cloned().unwrap_or(Value::Null),
        "connectionId": input.get("connectionId").cloned().unwrap_or(Value::Null),
        "key": input.get("key").cloned().unwrap_or(Value::Null),
        "postTarget": input.get("postTarget").cloned().unwrap_or(Value::Null),
        "link": input.get("link").cloned().unwrap_or(Value::Null),
        "allowedUserId": input.get("allowedUserId").cloned().unwrap_or(Value::Null),
        "accept": input.get("accept").cloned().unwrap_or(Value::Null),
        "decline": input.get("decline").cloned().unwrap_or(Value::Null),
        "title": input.get("title").cloned().unwrap_or(Value::Null),
        "kind": input.get("kind").cloned().unwrap_or(Value::Null),
        "detail": input.get("detail").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    pending_approval(&value).map(|entry| entry.unwrap_or(Value::Null))
}

fn approval_resolved_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let request = json!({
        "op": "messagingFlow.approvalResolved",
        "instance": instance,
        "requestId": input.get("requestId").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    pending_approval(&value).map(|entry| entry.unwrap_or(Value::Null))
}

fn approval_answer_start_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let request = json!({
        "op": "messagingFlow.approvalAnswerStart",
        "instance": instance,
        "token": input.get("token").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    pending_approval(&value).map(|entry| entry.unwrap_or(Value::Null))
}

fn receive_gate_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let message = input.get("message").cloned().unwrap_or(Value::Null);
    let request = json!({
        "op": "messagingFlow.receiveGate",
        "instance": instance,
        "platform": input.get("platform").cloned().unwrap_or(Value::Null),
        "isDirect": record_bool(Some(&message), "isDirect"),
        "requiresLink": record_bool(Some(&message), "requiresLink"),
        "hasExisting": input.get("hasExisting").cloned().unwrap_or(Value::Bool(false)),
        "authorId": record_field(Some(&message), "authorId").cloned().unwrap_or(Value::Null),
        "botUserId": input.get("botUserId").cloned().unwrap_or(Value::Null),
        "allowedRoles": input.get("allowedRoles").cloned().unwrap_or(Value::Null),
        "authorRoleIds": record_field(Some(&message), "authorRoleIds").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    let array = value.as_array().ok_or_else(invalid)?;
    let allow = array.first().and_then(Value::as_bool).unwrap_or(false);
    let pings = array.get(1).and_then(Value::as_bool).unwrap_or(false);
    let mut out = Map::new();
    out.insert("allow".to_string(), Value::Bool(allow));
    out.insert("pings".to_string(), Value::Bool(pings));
    Ok(Value::Object(out))
}

fn receive_route_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let message = input.get("message").cloned().unwrap_or(Value::Null);
    let existing = input.get("existing").cloned().unwrap_or(Value::Null);
    let pings = input
        .get("pings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let author_id = record_str(Some(&message), "authorId");
    let ping = pings
        .iter()
        .find(|entry| record_str(Some(entry), "userId") == author_id)
        .cloned()
        .unwrap_or(Value::Null);
    let files_count = record_field(Some(&message), "files")
        .and_then(Value::as_array)
        .map_or(0.0, |items| items.len() as f64);
    let request = json!({
        "op": "messagingFlow.receiveRoute",
        "instance": instance,
        "platform": input.get("platform").cloned().unwrap_or(Value::Null),
        "isDirect": record_bool(Some(&message), "isDirect"),
        "requiresLink": record_bool(Some(&message), "requiresLink"),
        "hasExisting": existing.is_object(),
        "pingsCount": pings.len() as f64,
        "ping": ping,
        "authorId": Value::String(author_id.to_string()),
        "botUserId": input.get("botUserId").cloned().unwrap_or(Value::Null),
        "mentioned": record_bool(Some(&message), "mentioned"),
        "everyMessageGroup": input.get("everyMessageGroup").cloned().unwrap_or(Value::Bool(false)),
        "text": record_field(Some(&message), "text").cloned().unwrap_or(Value::Null),
        "filesCount": files_count,
        "connectionId": input.get("connectionId").cloned().unwrap_or(Value::Null),
        "dedupKey": record_field(Some(&message), "dedupKey").cloned().unwrap_or(Value::Null),
        "existingAgentId": if existing.is_object() {
            opt_record_text(Some(&existing), "agentId")
        } else {
            Value::Null
        },
        "orchestratorId": input.get("orchestratorId").cloned().unwrap_or(Value::Null),
        "agents": input.get("agents").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    let array = value.as_array().ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "skip".to_string(),
        Value::Bool(array.first().and_then(Value::as_bool).unwrap_or(false)),
    );
    out.insert(
        "cancel".to_string(),
        Value::Bool(array.get(1).and_then(Value::as_bool).unwrap_or(false)),
    );
    for (index, key) in [(2, "agentId"), (3, "noAgentKey"), (4, "pingAuthor")] {
        out.insert(
            key.to_string(),
            array.get(index).cloned().unwrap_or(Value::Null),
        );
    }
    Ok(Value::Object(out))
}

fn receive_prepare_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let message = input.get("message").cloned().unwrap_or(Value::Null);
    let request = json!({
        "op": "messagingFlow.receivePrepare",
        "instance": instance,
        "text": record_field(Some(&message), "text").cloned().unwrap_or(Value::Null),
        "mentionedNames": input.get("mentionedNames").cloned().unwrap_or(Value::Null),
        "hasExisting": input.get("hasExisting").cloned().unwrap_or(Value::Bool(false)),
        "quote": record_field(Some(&message), "replyTo").cloned().unwrap_or(Value::Null),
        "ping": input.get("ping").cloned().unwrap_or(Value::Null),
        "hasPing": Value::Bool(js_truthy(input.get("ping"))),
        "pingAuthor": input.get("pingAuthor").cloned().unwrap_or(Value::Null),
        "platform": input.get("platform").cloned().unwrap_or(Value::Null),
        "isDirect": record_bool(Some(&message), "isDirect"),
        "connectionId": input.get("connectionId").cloned().unwrap_or(Value::Null),
        "workspaceName": input.get("workspaceName").cloned().unwrap_or(Value::Null),
        "platformChannelId": record_field(Some(&message), "platformChannelId").cloned().unwrap_or(Value::Null),
        "threadKey": record_field(Some(&message), "threadKey").cloned().unwrap_or(Value::Null),
        "messageId": record_field(Some(&message), "platformMessageId").cloned().unwrap_or(Value::Null),
        "authorId": record_field(Some(&message), "authorId").cloned().unwrap_or(Value::Null),
        "authorName": input.get("authorName").cloned().unwrap_or(Value::Null),
        "place": input.get("place").cloned().unwrap_or(Value::Null),
        "files": record_field(Some(&message), "files").cloned().unwrap_or(Value::Null),
        "authorRoleIds": record_field(Some(&message), "authorRoleIds").cloned().unwrap_or(Value::Null),
        "receivedAt": input.get("receivedAt").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    let array = value.as_array().ok_or_else(invalid)?;
    let named = array.first().and_then(Value::as_str).ok_or_else(invalid)?;
    let reply = array.get(1).and_then(parse_reply_to).unwrap_or(Value::Null);
    let workflow_raw = array.get(2).and_then(Value::as_object);
    let k = workflow_raw
        .and_then(|record| record.get("k"))
        .and_then(Value::as_u64)
        .unwrap_or(3);
    let mention = match (workflow_raw.and_then(|record| record.get("p")), k) {
        (Some(payload), 0) => discord_mention(payload)?,
        (Some(payload), 1) => telegram_mention(payload)?,
        (Some(payload), 2) => slack_mention(payload)?,
        (Some(_), 0..=2) => return Err(invalid()),
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert("named".to_string(), Value::String(named.to_string()));
    out.insert("replyTo".to_string(), reply);
    out.insert(
        "workflow".to_string(),
        json!({ "k": if mention.is_null() { 3 } else { k }, "mention": mention }),
    );
    Ok(Value::Object(out))
}

fn receive_input_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let message = input.get("message").cloned().unwrap_or(Value::Null);
    let request = json!({
        "op": "messagingFlow.receivePayload",
        "instance": instance,
        "connectionId": input.get("connectionId").cloned().unwrap_or(Value::Null),
        "agentId": input.get("agentId").cloned().unwrap_or(Value::Null),
        "platformChannelId": record_field(Some(&message), "platformChannelId").cloned().unwrap_or(Value::Null),
        "threadKey": record_field(Some(&message), "threadKey").cloned().unwrap_or(Value::Null),
        "isDirect": record_bool(Some(&message), "isDirect"),
        "authorId": record_field(Some(&message), "authorId").cloned().unwrap_or(Value::Null),
        "authorName": input.get("authorName").cloned().unwrap_or(Value::Null),
        "platformMessageId": record_field(Some(&message), "platformMessageId").cloned().unwrap_or(Value::Null),
        "mentioned": record_bool(Some(&message), "mentioned"),
        "dedupKey": record_field(Some(&message), "dedupKey").cloned().unwrap_or(Value::Null),
        "named": input.get("named").cloned().unwrap_or(Value::Null),
        "place": input.get("place").cloned().unwrap_or(Value::Null),
        "paths": input.get("paths").cloned().unwrap_or(Value::Null),
        "replyTo": input.get("replyTo").cloned().unwrap_or(Value::Null),
        "earlier": input.get("earlier").cloned().unwrap_or(Value::Null),
        "files": record_field(Some(&message), "files").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    receive_input(&value)
}

fn outbound_precheck_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let request = json!({
        "op": "messagingFlow.outboundPrecheck",
        "instance": instance,
        "platform": input.get("platform").cloned().unwrap_or(Value::Null),
        "identity": input.get("identity").cloned().unwrap_or(Value::Null),
        "named": input.get("named").cloned().unwrap_or(Value::Null),
        "mappedChannelId": input.get("mappedChannelId").cloned().unwrap_or(Value::Null),
        "embedsCount": input.get("embedsCount").cloned().unwrap_or(Value::from(0)),
        "hasPostEmbeds": input.get("hasPostEmbeds").cloned().unwrap_or(Value::Bool(false))
    });
    let value = flow_value(crate::messaging_flow::run, request)?;
    if let Some(record) = value.as_object()
        && record.get("failure").and_then(Value::as_str) == Some("refused")
        && let Some(error) = record.get("error").and_then(Value::as_str)
    {
        return Ok(json!({ "failure": "refused", "error": error }));
    }
    let array = value.as_array().ok_or_else(invalid)?;
    let target = message_target(array.first().ok_or_else(invalid)?)?;
    let guild_id = array
        .get(1)
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({ "target": target, "guildId": guild_id }))
}

fn outbound_upload_done_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let mut request = input.clone();
    request.remove("value");
    request.insert(
        "op".to_string(),
        Value::String("messagingFlow.outboundUploadDone".to_string()),
    );
    request.insert("instance".to_string(), instance);
    let value = flow_value(crate::messaging_flow::run, Value::Object(request))?;
    let array = value.as_array().ok_or_else(invalid)?;
    let result = out_posted_or_error(array.first())?;
    let remember_id = array
        .get(1)
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    let remember_text = array
        .get(2)
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({ "result": result, "rememberId": remember_id, "rememberText": remember_text }))
}

fn outbound_caption_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let mode = input
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut request = input.clone();
    request.remove("value");
    request.insert(
        "op".to_string(),
        Value::String("messagingFlow.outboundCaption".to_string()),
    );
    request.insert("instance".to_string(), instance);
    let value = flow_value(crate::messaging_flow::run, Value::Object(request))?;
    let array = value.as_array().ok_or_else(invalid)?;
    let result = if mode == "success" {
        out_posted(array.get(2).ok_or_else(invalid)?)?
    } else {
        out_error(array.get(2))?
    };
    let remember_id = array
        .first()
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    let remember_text = array
        .get(1)
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({ "result": result, "rememberId": remember_id, "rememberText": remember_text }))
}

fn outbound_posted_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let mut request = input.clone();
    request.remove("value");
    request.insert(
        "op".to_string(),
        Value::String("messagingFlow.outboundPosted".to_string()),
    );
    request.insert("instance".to_string(), instance);
    let value = flow_value(crate::messaging_flow::run, Value::Object(request))?;
    out_posted(&value)
}

fn outbound_post_failure_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let mut request = input.clone();
    request.remove("value");
    request.insert(
        "op".to_string(),
        Value::String("messagingFlow.outboundPostFailure".to_string()),
    );
    request.insert("instance".to_string(), instance);
    let value = flow_value(crate::messaging_flow::run, Value::Object(request))?;
    out_error(Some(&value))
}

fn outbound_finish_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let mut request = input.clone();
    request.remove("value");
    request.insert(
        "op".to_string(),
        Value::String("messagingFlow.outboundFinish".to_string()),
    );
    request.insert("instance".to_string(), instance);
    let value = flow_value(crate::messaging_flow::run, Value::Object(request))?;
    let array = value.as_array().ok_or_else(invalid)?;
    let result = out_result(array.get(2))?;
    let remember_id = array
        .first()
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    let remember_text = array
        .get(1)
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({ "result": result, "rememberId": remember_id, "rememberText": remember_text }))
}

fn flow_request(input: &Map<String, Value>, instance: Value, op: &str) -> Value {
    let mut request = input.clone();
    request.remove("value");
    request.insert("op".to_string(), Value::String(op.to_string()));
    request.insert("instance".to_string(), instance);
    Value::Object(request)
}

fn activity_target_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.activityTarget"),
    )?;
    message_target(&value)
}

fn progress_body_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.progressBody"),
    )?;
    message_body(&value)
}

fn started_body_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.startedBody"),
    )?;
    message_body(&value)
}

fn final_post_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.finalPost"),
    )?;
    pending_final(&value)
}

fn filter_recent_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.filterRecent"),
    )?;
    recent_messages(&value)
}

fn too_large_snapshot_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.tooLargeSnapshot"),
    )?;
    too_large_snapshot(&value)
}

fn telegram_not_ready_snapshot_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.telegramNotReadySnapshot"),
    )?;
    telegram_not_ready_snapshot(&value)
}

fn refusal_snapshot_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.refusalSnapshot"),
    )?;
    refusal_snapshot(&value)
}

fn outbound_send_op(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("instance").cloned().ok_or_else(invalid)?;
    let value = flow_value(
        crate::messaging_flow::run,
        flow_request(input, instance, "messagingFlow.outboundSend"),
    )?;
    send_plan(Some(&value))
}

fn is_js_space_char(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

fn url_can_parse(raw: &str) -> bool {
    let text = raw.trim_matches(is_js_space_char);
    if text.is_empty() || text.chars().any(char::is_control) {
        return false;
    }
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let bytes = scheme.as_bytes();
    if bytes.is_empty()
        || !bytes[0].is_ascii_alphabetic()
        || !bytes.iter().all(|byte| {
            byte.is_ascii_alphanumeric() || *byte == b'+' || *byte == b'-' || *byte == b'.'
        })
    {
        return false;
    }
    if let Some(after) = rest.strip_prefix("//") {
        let authority_end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let authority = &after[..authority_end];
        if authority.is_empty() && !scheme.eq_ignore_ascii_case("file") {
            return false;
        }
        let host_port = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        if host_port.starts_with('[') {
            return host_port.contains(']');
        }
        let (host, port) = match host_port.rsplit_once(':') {
            Some((host, port)) if !port.is_empty() => (host, Some(port)),
            _ => (host_port, None),
        };
        if host.is_empty() {
            return false;
        }
        if let Some(port) = port {
            if !port.chars().all(|ch| ch.is_ascii_digit()) {
                return false;
            }
        }
        true
    } else {
        true
    }
}

fn valid_safe_url(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if !url_can_parse(text) {
        return false;
    }
    let scheme = text
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    !matches!(scheme.as_deref(), Some("javascript" | "data" | "vbscript"))
}

fn string_array(value: &Value) -> Option<Vec<Value>> {
    let items = value.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let text = item.as_str()?;
        out.push(Value::String(text.to_string()));
    }
    Some(out)
}

fn safe_url_array(value: &Value) -> Option<Vec<Value>> {
    let items = value.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if !valid_safe_url(item) {
            return None;
        }
        out.push(item.clone());
    }
    Some(out)
}

fn optional_safe_url(value: Option<&Value>) -> Option<Option<Value>> {
    match value {
        None => Some(None),
        Some(Value::String(text)) if text.is_empty() => Some(None),
        Some(entry) if valid_safe_url(entry) => Some(Some(entry.clone())),
        _ => None,
    }
}

fn optional_string_field(record: &Map<String, Value>, key: &str) -> Option<Option<Value>> {
    match record.get(key) {
        None => Some(None),
        Some(Value::String(text)) => Some(Some(Value::String(text.clone()))),
        _ => None,
    }
}

fn optional_string_array_field(record: &Map<String, Value>, key: &str) -> Option<Option<Value>> {
    match record.get(key) {
        None => Some(None),
        Some(value) => string_array(value).map(|items| Some(Value::Array(items))),
    }
}

fn optional_url_field(record: &Map<String, Value>, key: &str) -> Option<Option<Value>> {
    match record.get(key) {
        None => Some(None),
        Some(value) if valid_safe_url(value) => Some(Some(value.clone())),
        _ => None,
    }
}

fn parse_client_metadata_rust(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let redirect_uris = safe_url_array(record.get("redirect_uris")?)?;
    let mut out = Map::new();
    out.insert("redirect_uris".to_string(), Value::Array(redirect_uris));
    if let Some(entry) = optional_string_field(record, "token_endpoint_auth_method")? {
        out.insert("token_endpoint_auth_method".to_string(), entry);
    }
    if let Some(entry) = optional_string_array_field(record, "grant_types")? {
        out.insert("grant_types".to_string(), entry);
    }
    if let Some(entry) = optional_string_array_field(record, "response_types")? {
        out.insert("response_types".to_string(), entry);
    }
    if let Some(entry) = optional_string_field(record, "client_name")? {
        out.insert("client_name".to_string(), entry);
    }
    if let Some(entry) = optional_url_field(record, "client_uri")? {
        out.insert("client_uri".to_string(), entry);
    }
    if let Some(entry) = optional_safe_url(record.get("logo_uri"))? {
        out.insert("logo_uri".to_string(), entry);
    }
    if let Some(entry) = optional_string_field(record, "scope")? {
        out.insert("scope".to_string(), entry);
    }
    if let Some(entry) = optional_string_array_field(record, "contacts")? {
        out.insert("contacts".to_string(), entry);
    }
    if let Some(entry) = optional_safe_url(record.get("tos_uri"))? {
        out.insert("tos_uri".to_string(), entry);
    }
    if let Some(entry) = optional_string_field(record, "policy_uri")? {
        out.insert("policy_uri".to_string(), entry);
    }
    if let Some(entry) = optional_url_field(record, "jwks_uri")? {
        out.insert("jwks_uri".to_string(), entry);
    }
    if let Some(entry) = record.get("jwks") {
        out.insert("jwks".to_string(), entry.clone());
    }
    if let Some(entry) = optional_string_field(record, "software_id")? {
        out.insert("software_id".to_string(), entry);
    }
    if let Some(entry) = optional_string_field(record, "software_version")? {
        out.insert("software_version".to_string(), entry);
    }
    if let Some(entry) = optional_string_field(record, "software_statement")? {
        out.insert("software_statement".to_string(), entry);
    }
    Some(Value::Object(out))
}

fn parse_client_information_rust(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let mut out = parse_client_metadata_rust(value)?.as_object()?.clone();
    let client_id = record.get("client_id")?.as_str()?;
    out.insert(
        "client_id".to_string(),
        Value::String(client_id.to_string()),
    );
    if let Some(entry) = record.get("client_secret") {
        let text = entry.as_str()?;
        out.insert("client_secret".to_string(), Value::String(text.to_string()));
    }
    if let Some(entry) = record.get("client_id_issued_at") {
        if !entry.is_number() {
            return None;
        }
        out.insert("client_id_issued_at".to_string(), entry.clone());
    }
    if let Some(entry) = record.get("client_secret_expires_at") {
        if !entry.is_number() {
            return None;
        }
        out.insert("client_secret_expires_at".to_string(), entry.clone());
    }
    if let Some(entry) = record.get("issuer").and_then(Value::as_str) {
        out.insert("issuer".to_string(), Value::String(entry.to_string()));
    }
    Some(Value::Object(out))
}

fn coerce_number_field(record: &Map<String, Value>, key: &str) -> Option<Option<Value>> {
    let Some(value) = record.get(key) else {
        return Some(None);
    };
    let number = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => {
            if text.trim().is_empty() {
                0.0
            } else {
                text.trim().parse::<f64>().ok()?
            }
        }
        Value::Bool(flag) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Value::Null => 0.0,
        Value::Array(items) => {
            if items.is_empty() {
                0.0
            } else if items.len() == 1 {
                match &items[0] {
                    Value::String(text) => {
                        if text.trim().is_empty() {
                            0.0
                        } else {
                            text.trim().parse::<f64>().ok()?
                        }
                    }
                    Value::Bool(flag) => {
                        if *flag {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    Value::Null => 0.0,
                    _ => return None,
                }
            } else {
                return None;
            }
        }
        Value::Object(_) => return None,
    };
    if !number.is_finite() {
        return None;
    }
    Some(Some(Value::from(number)))
}

fn parse_tokens_rust(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let access_token = record.get("access_token")?.as_str()?;
    let token_type = record.get("token_type")?.as_str()?;
    let mut out = Map::new();
    out.insert(
        "access_token".to_string(),
        Value::String(access_token.to_string()),
    );
    if let Some(entry) = record.get("id_token") {
        let text = entry.as_str()?;
        out.insert("id_token".to_string(), Value::String(text.to_string()));
    }
    out.insert(
        "token_type".to_string(),
        Value::String(token_type.to_string()),
    );
    if let Some(entry) = coerce_number_field(record, "expires_in")? {
        out.insert("expires_in".to_string(), entry);
    }
    if let Some(entry) = optional_string_field(record, "scope")? {
        out.insert("scope".to_string(), entry);
    }
    if let Some(entry) = record.get("refresh_token") {
        let text = entry.as_str()?;
        out.insert("refresh_token".to_string(), Value::String(text.to_string()));
    }
    if let Some(entry) = record.get("issuer").and_then(Value::as_str) {
        out.insert("issuer".to_string(), Value::String(entry.to_string()));
    }
    Some(Value::Object(out))
}

fn parse_metadata_loose(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    record.get("issuer")?.as_str()?;
    if !valid_safe_url(record.get("authorization_endpoint")?) {
        return None;
    }
    if !valid_safe_url(record.get("token_endpoint")?) {
        return None;
    }
    if let Some(entry) = record.get("registration_endpoint") {
        if !valid_safe_url(entry) {
            return None;
        }
    }
    string_array(record.get("response_types_supported")?)?;
    for key in [
        "scopes_supported",
        "response_modes_supported",
        "grant_types_supported",
        "token_endpoint_auth_methods_supported",
        "token_endpoint_auth_signing_alg_values_supported",
        "revocation_endpoint_auth_methods_supported",
        "revocation_endpoint_auth_signing_alg_values_supported",
        "introspection_endpoint_auth_methods_supported",
        "introspection_endpoint_auth_signing_alg_values_supported",
        "code_challenge_methods_supported",
    ] {
        if let Some(entry) = record.get(key) {
            string_array(entry)?;
        }
    }
    for key in ["service_documentation", "revocation_endpoint"] {
        if let Some(entry) = record.get(key) {
            if !valid_safe_url(entry) {
                return None;
            }
        }
    }
    if let Some(entry) = record.get("introspection_endpoint") {
        entry.as_str()?;
    }
    if let Some(entry) = record.get("client_id_metadata_document_supported") {
        entry.as_bool()?;
    }
    Some(Value::Object(record.clone()))
}

fn parse_openid_metadata(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let mut out = Map::new();
    let issuer = record.get("issuer")?.as_str()?;
    out.insert("issuer".to_string(), Value::String(issuer.to_string()));
    for key in ["authorization_endpoint", "token_endpoint"] {
        let entry = record.get(key)?;
        if !valid_safe_url(entry) {
            return None;
        }
        out.insert(key.to_string(), entry.clone());
    }
    if let Some(entry) = optional_url_field(record, "userinfo_endpoint")? {
        out.insert("userinfo_endpoint".to_string(), entry);
    }
    let jwks_uri = record.get("jwks_uri")?;
    if !valid_safe_url(jwks_uri) {
        return None;
    }
    out.insert("jwks_uri".to_string(), jwks_uri.clone());
    if let Some(entry) = optional_url_field(record, "registration_endpoint")? {
        out.insert("registration_endpoint".to_string(), entry);
    }
    for key in [
        "response_types_supported",
        "subject_types_supported",
        "id_token_signing_alg_values_supported",
    ] {
        string_array(record.get(key)?)?;
    }
    for key in [
        "scopes_supported",
        "response_types_supported",
        "response_modes_supported",
        "grant_types_supported",
        "acr_values_supported",
        "subject_types_supported",
        "id_token_signing_alg_values_supported",
        "token_endpoint_auth_methods_supported",
        "token_endpoint_auth_signing_alg_values_supported",
        "display_values_supported",
        "claim_types_supported",
        "claims_supported",
        "service_documentation",
        "claims_locales_supported",
        "ui_locales_supported",
        "code_challenge_methods_supported",
    ] {
        if let Some(entry) = record.get(key) {
            if key == "service_documentation" {
                entry.as_str()?;
            } else {
                string_array(entry)?;
            }
            out.insert(key.to_string(), entry.clone());
        }
    }
    for key in [
        "id_token_encryption_alg_values_supported",
        "id_token_encryption_enc_values_supported",
        "userinfo_signing_alg_values_supported",
        "userinfo_encryption_alg_values_supported",
        "userinfo_encryption_enc_values_supported",
        "request_object_signing_alg_values_supported",
        "request_object_encryption_alg_values_supported",
        "request_object_encryption_enc_values_supported",
    ] {
        if let Some(entry) = record.get(key) {
            string_array(entry)?;
            out.insert(key.to_string(), entry.clone());
        }
    }
    for key in [
        "claims_parameter_supported",
        "request_parameter_supported",
        "request_uri_parameter_supported",
        "require_request_uri_registration",
        "client_id_metadata_document_supported",
    ] {
        if let Some(entry) = record.get(key) {
            entry.as_bool()?;
            out.insert(key.to_string(), entry.clone());
        }
    }
    for key in ["op_policy_uri", "op_tos_uri"] {
        if let Some(entry) = record.get(key) {
            if !valid_safe_url(entry) {
                return None;
            }
            out.insert(key.to_string(), entry.clone());
        }
    }
    Some(Value::Object(out))
}

fn parse_protected_resource_metadata(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let resource = record.get("resource")?.as_str()?;
    if !url_can_parse(resource) {
        return None;
    }
    if let Some(entry) = record.get("authorization_servers") {
        safe_url_array(entry)?;
    }
    for key in ["jwks_uri", "resource_policy_uri", "resource_tos_uri"] {
        if let Some(entry) = record.get(key) {
            let text = entry.as_str()?;
            if !url_can_parse(text) {
                return None;
            }
        }
    }
    for key in [
        "scopes_supported",
        "bearer_methods_supported",
        "resource_signing_alg_values_supported",
        "authorization_details_types_supported",
        "dpop_signing_alg_values_supported",
    ] {
        if let Some(entry) = record.get(key) {
            string_array(entry)?;
        }
    }
    for key in ["resource_name", "resource_documentation"] {
        if let Some(entry) = record.get(key) {
            entry.as_str()?;
        }
    }
    for key in [
        "tls_client_certificate_bound_access_tokens",
        "dpop_bound_access_tokens_required",
    ] {
        if let Some(entry) = record.get(key) {
            entry.as_bool()?;
        }
    }
    Some(Value::Object(record.clone()))
}

fn parse_discovery_rust(value: Option<&Value>) -> Option<Value> {
    let record = value?.as_object()?;
    let auth_url = record.get("authorizationServerUrl")?.as_str()?;
    let mut auth_metadata = None;
    if let Some(entry) = record.get("authorizationServerMetadata") {
        auth_metadata = parse_metadata_loose(entry).or_else(|| parse_openid_metadata(entry));
    }
    let resource_metadata = match record.get("resourceMetadata") {
        Some(entry) => parse_protected_resource_metadata(entry),
        None => None,
    };
    let mut out = Map::new();
    out.insert(
        "authorizationServerUrl".to_string(),
        Value::String(auth_url.to_string()),
    );
    if let Some(entry) = record.get("resourceMetadataUrl").and_then(Value::as_str) {
        out.insert(
            "resourceMetadataUrl".to_string(),
            Value::String(entry.to_string()),
        );
    }
    if let Some(entry) = auth_metadata {
        out.insert("authorizationServerMetadata".to_string(), entry);
    }
    if let Some(entry) = resource_metadata {
        out.insert("resourceMetadata".to_string(), entry);
    }
    Some(Value::Object(out))
}

fn parse_oauth_record_rust(value: Option<&Value>) -> Option<Value> {
    let record = value?.as_object()?;
    let mut out = Map::new();
    if let Some(entry) = record.get("app") {
        let app = entry.as_object()?;
        let client_id = app.get("clientId")?.as_str()?;
        if client_id.is_empty() {
            return None;
        }
        let mut app_out = Map::new();
        app_out.insert("clientId".to_string(), Value::String(client_id.to_string()));
        if let Some(secret) = app.get("clientSecret") {
            let text = secret.as_str()?;
            if text.is_empty() {
                return None;
            }
            app_out.insert("clientSecret".to_string(), Value::String(text.to_string()));
        }
        if let Some(scope) = app.get("scope") {
            let text = scope.as_str()?;
            if text.is_empty() {
                return None;
            }
            app_out.insert("scope".to_string(), Value::String(text.to_string()));
        }
        if let Some(issuer) = app.get("issuer") {
            let text = issuer.as_str()?;
            app_out.insert("issuer".to_string(), Value::String(text.to_string()));
        }
        out.insert("app".to_string(), Value::Object(app_out));
    }
    if let Some(entry) = record.get("client") {
        out.insert("client".to_string(), parse_client_information_rust(entry)?);
    }
    if let Some(entry) = record.get("tokens") {
        out.insert("tokens".to_string(), parse_tokens_rust(entry)?);
    }
    if let Some(entry) = record.get("obtainedAt") {
        if !entry.is_number() {
            return None;
        }
        out.insert("obtainedAt".to_string(), entry.clone());
    }
    if let Some(entry) = record.get("discovery") {
        let discovery = entry.as_object()?;
        let url = discovery.get("authorizationServerUrl")?.as_str()?;
        let mut disc_out = Map::new();
        disc_out.insert(
            "authorizationServerUrl".to_string(),
            Value::String(url.to_string()),
        );
        if let Some(meta_url) = discovery.get("resourceMetadataUrl") {
            let text = meta_url.as_str()?;
            disc_out.insert(
                "resourceMetadataUrl".to_string(),
                Value::String(text.to_string()),
            );
        }
        out.insert("discovery".to_string(), Value::Object(disc_out));
    }
    if let Some(entry) = record.get("lostAt") {
        if !entry.is_number() {
            return None;
        }
        out.insert("lostAt".to_string(), entry.clone());
    }
    if let Some(entry) = record.get("neededScope") {
        let text = entry.as_str()?;
        out.insert("neededScope".to_string(), Value::String(text.to_string()));
    }
    if let Some(entry) = record.get("renewalFailedAt") {
        if !entry.is_number() {
            return None;
        }
        out.insert("renewalFailedAt".to_string(), entry.clone());
    }
    Some(Value::Object(out))
}

fn parse_revocation_client_rust(value: Option<&Value>) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    let Some(client_id) = record.get("client_id").and_then(Value::as_str) else {
        return Value::Null;
    };
    if let Some(full) = parse_client_information_rust(value.unwrap()) {
        return full;
    }
    let mut out = Map::new();
    out.insert(
        "client_id".to_string(),
        Value::String(client_id.to_string()),
    );
    if let Some(secret) = record.get("client_secret").and_then(Value::as_str) {
        out.insert(
            "client_secret".to_string(),
            Value::String(secret.to_string()),
        );
    }
    Value::Object(out)
}

fn takeover_start_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = input
        .get("flow")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let request = json!({
        "op": "attentionFlow.surfaceBrowserTakeover",
        "instance": flow,
        "tabId": input.get("tabId").cloned().unwrap_or(Value::Null),
        "rawThreadId": input.get("rawThreadId").cloned().unwrap_or(Value::Null),
        "publicThreadId": input.get("publicThreadId").cloned().unwrap_or(Value::Null),
        "turnId": input.get("turnId").cloned().unwrap_or(Value::Null),
        "tool": input.get("tool").cloned().unwrap_or(Value::Null),
        "subagent": input.get("subagent").cloned().unwrap_or(Value::Bool(false)),
        "messagingRequest": input.get("messagingRequest").cloned().unwrap_or(Value::Bool(false)),
        "tabHttpSignIn": input.get("tabHttpSignIn").cloned().unwrap_or(Value::Bool(false)),
        "reason": input.get("reason").cloned().unwrap_or(Value::Null)
    });
    let value = flow_value(crate::attention_flow::run, request)?;
    let record = value.as_object().ok_or_else(invalid)?;
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind == "held" {
        let parsed = dynamic_tool_result(record.get("result"));
        if !parsed.is_null() {
            return Ok(json!({ "kind": "result", "result": parsed }));
        }
    }
    if kind == "releasedSameTurn" {
        return Ok(json!({ "kind": "releasedSameTurn" }));
    }
    if kind == "releasedResume" {
        let key = record.get("waitingKey").cloned().unwrap_or(Value::Null);
        if key.is_string() || key.is_number() {
            return Ok(json!({
                "kind": "resume",
                "resume": "released",
                "waitingKey": key,
                "subagent": record.get("subagent") == Some(&Value::Bool(true))
            }));
        }
    }
    if kind == "detachedResume" {
        let key = record.get("waitingKey").cloned().unwrap_or(Value::Null);
        if key.is_string() || key.is_number() {
            return Ok(json!({
                "kind": "resume",
                "resume": "detached",
                "waitingKey": key
            }));
        }
    }
    if kind == "error"
        && let Some(code) = record.get("code").and_then(Value::as_str)
    {
        return Ok(json!({ "kind": "code", "code": code }));
    }
    let include_reason = record.get("includeReason") == Some(&Value::Bool(true))
        && input.get("reason").and_then(Value::as_str) == Some("sign-in-blocked");
    Ok(json!({
        "kind": "create",
        "randomRequestId": record.get("randomRequestId") == Some(&Value::Bool(true)),
        "reason": if include_reason { "sign-in-blocked" } else { "" }
    }))
}

fn takeover_post_prepare(input: &Map<String, Value>) -> Value {
    let flag = |key: &str| input.get(key) == Some(&Value::Bool(true));
    if flag("messagingRequest") {
        return json!({ "code": "messagingRequest", "vaultSkipped": false });
    }
    if flag("hasLoginId") && flag("routineRunsTurn") {
        return json!({ "code": "routineSavedLogin", "vaultSkipped": true });
    }
    if flag("withCode") {
        return json!({ "code": "withCode", "vaultSkipped": true });
    }
    if flag("secretHttp") {
        return json!({ "code": "httpSecret", "vaultSkipped": true });
    }
    if flag("vaultSkipAgentScript") && flag("hasLoginId") {
        return json!({ "code": "agentScriptLogin", "vaultSkipped": true });
    }
    json!({ "code": "", "vaultSkipped": false })
}
