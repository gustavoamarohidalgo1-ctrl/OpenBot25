use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn outcome_result(result: Result<Value, String>) -> Result<Value, String> {
    match result {
        Ok(value) => Ok(json!({ "error": null, "outcome": value })),
        Err(error) => Ok(json!({ "error": error, "outcome": null })),
    }
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key) == Some(&Value::Bool(true))
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn string_array(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = array_field(input, key)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
}

fn state_messages(state: &Value) -> &[Value] {
    state
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn state_deliveries(state: &Value) -> &[Value] {
    state
        .get("deliveries")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn state_generated(state: &Value) -> &[Value] {
    state
        .get("generatedAttachments")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn state_reactions(state: &Value) -> &[Value] {
    state
        .get("reactions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn state_idempotency(state: &Value) -> Option<&Map<String, Value>> {
    state.get("idempotency").and_then(Value::as_object)
}

fn message_by_id<'a>(state: &'a Value, id: &str) -> Option<&'a Value> {
    state_messages(state)
        .iter()
        .find(|message| message.get("id").and_then(Value::as_str) == Some(id))
}

fn delivery_by_id<'a>(state: &'a Value, id: &str) -> Option<&'a Value> {
    state_deliveries(state)
        .iter()
        .find(|delivery| delivery.get("id").and_then(Value::as_str) == Some(id))
}

fn deliveries_of_message<'a>(state: &'a Value, message_id: &str) -> Vec<&'a Value> {
    state_deliveries(state)
        .iter()
        .filter(|delivery| delivery.get("messageId").and_then(Value::as_str) == Some(message_id))
        .collect()
}

fn messages_by_id(state: &Value) -> HashMap<&str, &Value> {
    let mut found = HashMap::new();
    for message in state_messages(state) {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            found.entry(id).or_insert(message);
        }
    }
    found
}

fn deliveries_by_message(state: &Value) -> HashMap<&str, Vec<&Value>> {
    let mut found: HashMap<&str, Vec<&Value>> = HashMap::new();
    for delivery in state_deliveries(state) {
        if let Some(message_id) = delivery.get("messageId").and_then(Value::as_str) {
            found.entry(message_id).or_default().push(delivery);
        }
    }
    found
}

fn deliveries_for_agent<'a>(state: &'a Value, agent_id: &str) -> Vec<&'a Value> {
    state_deliveries(state)
        .iter()
        .filter(|delivery| {
            delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
        })
        .collect()
}

fn text_of<'a>(record: &'a Value, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or("")
}

fn sender_kind(message: &Value) -> &str {
    message
        .get("sender")
        .and_then(|sender| sender.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn sender_agent_id(message: &Value) -> Option<&str> {
    let sender = message.get("sender")?.as_object()?;
    if sender.get("kind").and_then(Value::as_str) != Some("agent") {
        return None;
    }
    sender.get("agentId").and_then(Value::as_str)
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number
            .as_f64()
            .is_some_and(|item| item != 0.0 && !item.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn is_js_space(ch: char) -> bool {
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

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn is_teammate_reply(message: &Map<String, Value>) -> bool {
    let kind = message
        .get("sender")
        .and_then(Value::as_object)
        .and_then(|sender| sender.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    kind == "agent" && message.get("replyToMessageId") != Some(&Value::Null)
}

fn is_answer(message: &Map<String, Value>) -> bool {
    is_teammate_reply(message) && message.get("expectsReply") == Some(&Value::Bool(false))
}

fn is_active_delivery(delivery: &Value) -> bool {
    matches!(
        delivery.get("status").and_then(Value::as_str),
        Some("queued") | Some("starting") | Some("running")
    )
}

fn waits_plan(delivery: &Value) -> bool {
    delivery.get("status").and_then(Value::as_str) == Some("queued")
        && delivery
            .get("planContinuation")
            .and_then(|item| item.get("queued"))
            == Some(&Value::Bool(true))
}

fn compare_queue(left: &Value, right: &Value) -> Ordering {
    let left_order = left
        .get("queueOrder")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let right_order = right
        .get("queueOrder")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if left_order != right_order {
        return left_order
            .partial_cmp(&right_order)
            .unwrap_or(Ordering::Equal);
    }
    let left_created = text_of(left, "createdAt");
    let right_created = text_of(right, "createdAt");
    match left_created.cmp(right_created) {
        Ordering::Equal => text_of(left, "id").cmp(text_of(right, "id")),
        other => other,
    }
}

fn sorted_by_queue(mut deliveries: Vec<&Value>) -> Vec<&Value> {
    deliveries.sort_by(|left, right| compare_queue(left, right));
    deliveries
}

fn source_turn_id_of_key(key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split(':').collect();
    if parts.len() >= 3 {
        Some(parts[parts.len() - 2].to_string())
    } else {
        None
    }
}

fn source_turns(state: &Value) -> HashMap<String, Option<String>> {
    let mut turns = HashMap::new();
    if let Some(idempotency) = state_idempotency(state) {
        for (key, message_id) in idempotency {
            let Some(message_id) = message_id.as_str() else {
                continue;
            };
            if turns.contains_key(message_id) {
                continue;
            }
            turns.insert(message_id.to_string(), source_turn_id_of_key(key));
        }
    }
    turns
}

fn attachment_extension(name: &str) -> Option<String> {
    let basename = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let dot = basename.rfind('.')?;
    if dot < basename.len() - 1 {
        Some(basename[dot + 1..].to_string())
    } else {
        None
    }
}

fn is_supported_attachment_name(name: &str) -> bool {
    let basename = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if matches!(basename.as_str(), "dockerfile" | "makefile" | "procfile") {
        return true;
    }
    attachment_extension(name).is_some_and(|extension| {
        matches!(
            extension.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "avif"
                | "mp3"
                | "mov"
                | "m4a"
                | "wav"
                | "aac"
                | "ogg"
                | "oga"
                | "opus"
                | "flac"
                | "zip"
                | "mp4"
                | "svg"
                | "pdf"
                | "doc"
                | "docx"
                | "odt"
                | "rtf"
                | "xls"
                | "xlsx"
                | "ods"
                | "ppt"
                | "pptx"
                | "odp"
                | "txt"
                | "md"
                | "markdown"
                | "csv"
                | "json"
                | "jsonl"
                | "log"
                | "xml"
                | "yaml"
                | "yml"
                | "bash"
                | "c"
                | "cc"
                | "conf"
                | "cpp"
                | "cs"
                | "css"
                | "cts"
                | "env"
                | "eml"
                | "fish"
                | "go"
                | "gradle"
                | "h"
                | "hpp"
                | "htm"
                | "html"
                | "ini"
                | "ipynb"
                | "java"
                | "js"
                | "jsx"
                | "kt"
                | "kts"
                | "lock"
                | "mjs"
                | "mts"
                | "php"
                | "properties"
                | "ps1"
                | "py"
                | "rb"
                | "rs"
                | "scala"
                | "sh"
                | "sql"
                | "svelte"
                | "swift"
                | "toml"
                | "ts"
                | "tsx"
                | "tex"
                | "vue"
                | "zsh"
        )
    })
}

fn mime_for_name(name: &str) -> String {
    let extension = attachment_extension(name);
    let value = match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("wav") => "audio/wav",
        Some("aac") => "audio/aac",
        Some("ogg") | Some("oga") | Some("opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("mov") => "video/quicktime",
        Some("mp4") => "video/mp4",
        Some("zip") => "application/zip",
        Some("pdf") => "application/pdf",
        Some("svg") => "image/svg+xml",
        Some("eml") => "message/rfc822",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("odt") => "application/vnd.oasis.opendocument.text",
        Some("rtf") => "application/rtf",
        Some("xls") => "application/vnd.ms-excel",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("ods") => "application/vnd.oasis.opendocument.spreadsheet",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("odp") => "application/vnd.oasis.opendocument.presentation",
        Some("md") | Some("markdown") => "text/markdown",
        Some("html") | Some("htm") => "text/html",
        Some("json") | Some("jsonl") | Some("ipynb") => "application/json",
        _ => {
            if is_supported_attachment_name(name) {
                "text/plain"
            } else {
                "application/octet-stream"
            }
        }
    };
    value.to_string()
}

fn attachment_summary(attachment: &Value) -> Value {
    let record = attachment.as_object();
    let name = record
        .and_then(|item| item.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let inferred = mime_for_name(name);
    let explicit = record
        .and_then(|item| item.get("mimeType"))
        .and_then(Value::as_str);
    let mime_type = if inferred.starts_with("audio/")
        || inferred.starts_with("video/")
        || inferred == "application/zip"
        || inferred == "image/svg+xml"
    {
        inferred.clone()
    } else {
        match explicit.map(js_trim).filter(|value| !value.is_empty()) {
            Some(value) => value.to_string(),
            None => inferred,
        }
    };
    let svg = mime_type
        .split(';')
        .next()
        .map(js_trim)
        .is_some_and(|head| head.to_lowercase() == "image/svg+xml");
    let preview_kind = if mime_type.starts_with("image/") {
        "image"
    } else if mime_type == "application/pdf" {
        "pdf"
    } else if mime_type.starts_with("text/")
        || mime_type == "application/json"
        || mime_type == "message/rfc822"
    {
        "text"
    } else {
        "none"
    };
    let kind = if preview_kind == "image" && !svg {
        "image"
    } else {
        "file"
    };
    let mut summary = Map::new();
    summary.insert(
        "id".to_string(),
        record
            .and_then(|item| item.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    summary.insert("name".to_string(), Value::String(name.to_string()));
    summary.insert(
        "size".to_string(),
        record
            .and_then(|item| item.get("size"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    summary.insert("kind".to_string(), Value::String(kind.to_string()));
    summary.insert("mimeType".to_string(), Value::String(mime_type));
    summary.insert(
        "previewKind".to_string(),
        Value::String(preview_kind.to_string()),
    );
    summary.insert(
        "previewUrl".to_string(),
        record
            .and_then(|item| item.get("previewUrl"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    Value::Object(summary)
}

fn attachments_summary(message: &Value) -> Value {
    let rows = message
        .get("attachments")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(attachment_summary).collect())
        .unwrap_or_default();
    Value::Array(rows)
}

fn lane_flags(input: &Map<String, Value>) -> Option<&Map<String, Value>> {
    input.get("lanes").and_then(Value::as_object)
}

fn uses_messaging_lane(lanes: Option<&Map<String, Value>>, agent_id: &str, link_id: &str) -> bool {
    let key = format!("{agent_id}:{link_id}");
    lanes
        .and_then(|record| record.get(&key))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn message_lane(
    message: Option<&Value>,
    agent_id: &str,
    lanes: Option<&Map<String, Value>>,
) -> Option<String> {
    let message = message?;
    let record = message.as_object()?;
    if let Some(task_id) = record
        .get("taskId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        return Some(task_id.to_string());
    }
    if let Some(channel_id) = record
        .get("channelId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        return Some(format!("\u{1}channel:{channel_id}"));
    }
    if record
        .get("messaging")
        .is_some_and(|value| !value.is_null())
    {
        let link_id = record
            .get("messaging")
            .and_then(Value::as_object)
            .and_then(|messaging| messaging.get("linkId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if uses_messaging_lane(lanes, agent_id, link_id) {
            return Some("\u{1}messaging".to_string());
        }
    }
    None
}

fn delivery_lane(
    delivery: &Value,
    state: &Value,
    lanes: Option<&Map<String, Value>>,
) -> Option<String> {
    let message = delivery
        .get("messageId")
        .and_then(Value::as_str)
        .and_then(|message_id| message_by_id(state, message_id));
    message_lane(message, text_of(delivery, "recipientAgentId"), lanes)
}

fn public_delivery(delivery: &Value, positions: &HashMap<String, f64>, message: &Value) -> Value {
    let mut public = delivery.as_object().cloned().unwrap_or_default();
    for key in [
        "editId",
        "finishedEditOutcomes",
        "steeredAt",
        "steerFallback",
        "resumeAfterUsageLimit",
        "planContinuation",
    ] {
        public.remove(key);
    }
    let steer_fallback = delivery.get("steerFallback").cloned();
    let original_status = delivery.get("status").and_then(Value::as_str).unwrap_or("");
    if waits_plan(delivery) {
        public.insert("status".to_string(), Value::String("running".to_string()));
        let last_turn = delivery
            .get("planContinuation")
            .and_then(|item| item.get("turnIds"))
            .and_then(Value::as_array)
            .and_then(|items| items.last())
            .cloned()
            .unwrap_or(Value::Null);
        public.insert("turnId".to_string(), last_turn);
    }
    if let Some(fallback) =
        steer_fallback.filter(|value| js_truthy(Some(value)) && original_status == "queued")
    {
        public.insert("steerFallback".to_string(), fallback);
    }
    public.insert(
        "sender".to_string(),
        message.get("sender").cloned().unwrap_or(Value::Null),
    );
    public.insert(
        "text".to_string(),
        message.get("text").cloned().unwrap_or(Value::Null),
    );
    public.insert("attachments".to_string(), attachments_summary(message));
    public.insert(
        "replyToMessageId".to_string(),
        message
            .get("replyToMessageId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    if message.get("expectsReply") == Some(&Value::Bool(false)) {
        public.insert("expectsReply".to_string(), Value::Bool(false));
    }
    let status_after = public.get("status").and_then(Value::as_str).unwrap_or("");
    let position = if status_after == "queued" {
        delivery
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| positions.get(id))
            .map_or(Value::Null, |value| json!(value))
    } else {
        Value::Null
    };
    public.insert("position".to_string(), position);
    let editing = delivery
        .get("editId")
        .is_some_and(|value| js_truthy(Some(value)));
    public.insert("editing".to_string(), Value::Bool(editing));
    Value::Object(public)
}

fn queued_positions(open: Vec<&Value>) -> HashMap<String, f64> {
    let mut queued: Vec<&Value> = open
        .into_iter()
        .filter(|delivery| {
            delivery.get("status").and_then(Value::as_str) == Some("queued")
                && !waits_plan(delivery)
        })
        .collect();
    queued.sort_by(|left, right| compare_queue(left, right));
    let mut counts: HashMap<String, f64> = HashMap::new();
    let mut positions = HashMap::new();
    for delivery in queued {
        let agent = text_of(delivery, "recipientAgentId").to_string();
        let next = counts.get(&agent).copied().unwrap_or(0.0) + 1.0;
        counts.insert(agent, next);
        if let Some(id) = delivery.get("id").and_then(Value::as_str) {
            positions.insert(id.to_string(), next);
        }
    }
    positions
}

fn queued_position_pairs(state: &Value) -> Vec<(String, f64)> {
    let mut queued: Vec<&Value> = open_deliveries(state)
        .into_iter()
        .filter(|delivery| {
            delivery.get("status").and_then(Value::as_str) == Some("queued")
                && !waits_plan(delivery)
        })
        .collect();
    queued.sort_by(|left, right| compare_queue(left, right));
    let mut counts: HashMap<String, f64> = HashMap::new();
    let mut pairs = Vec::new();
    for delivery in queued {
        let agent = text_of(delivery, "recipientAgentId").to_string();
        let next = counts.get(&agent).copied().unwrap_or(0.0) + 1.0;
        counts.insert(agent, next);
        if let Some(id) = delivery.get("id").and_then(Value::as_str) {
            pairs.push((id.to_string(), next));
        }
    }
    pairs
}

fn open_deliveries(state: &Value) -> Vec<&Value> {
    state_deliveries(state)
        .iter()
        .filter(|delivery| is_active_delivery(delivery))
        .collect()
}

fn open_deliveries_of<'a>(state: &'a Value, agent_id: &str) -> Vec<&'a Value> {
    state_deliveries(state)
        .iter()
        .filter(|delivery| {
            is_active_delivery(delivery)
                && delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
        })
        .collect()
}

fn queued_for<'a>(state: &'a Value, agent_id: &str) -> Vec<&'a Value> {
    let queued: Vec<&Value> = open_deliveries_of(state, agent_id)
        .into_iter()
        .filter(|delivery| delivery.get("status").and_then(Value::as_str) == Some("queued"))
        .collect();
    sorted_by_queue(queued)
}

fn queued_position(state: &Value, delivery: &Value) -> f64 {
    let agent_id = text_of(delivery, "recipientAgentId");
    let mut position = 1.0;
    for candidate in open_deliveries_of(state, agent_id) {
        if candidate.get("status").and_then(Value::as_str) == Some("queued")
            && !waits_plan(candidate)
            && compare_queue(candidate, delivery) == Ordering::Less
        {
            position += 1.0;
        }
    }
    position
}

fn required_message<'a>(state: &'a Value, message_id: &str) -> Result<&'a Value, String> {
    message_by_id(state, message_id)
        .ok_or_else(|| format!("Mailbox message is missing: {message_id}"))
}

fn delivery_context(
    state: &Value,
    delivery: &Value,
    positions: Option<&HashMap<String, f64>>,
) -> Result<Value, String> {
    let message_id = text_of(delivery, "messageId");
    let message = required_message(state, message_id)?;
    let idempotency = state_idempotency(state);
    let restarted_key = format!("restarted-result:{}", text_of(delivery, "id"));
    let restarted = idempotency.is_some_and(|record| record.contains_key(&restarted_key))
        && !js_truthy(delivery.get("resumeAfterUsageLimit"))
        && !js_truthy(delivery.get("planContinuation"));
    let turn_key_prefix = format!("restarted-turn:{}:", text_of(delivery, "id"));
    let restarted_turn_id = if restarted {
        idempotency.and_then(|record| {
            record
                .keys()
                .find(|key| key.starts_with(&turn_key_prefix))
                .map(|key| key[turn_key_prefix.len()..].to_string())
        })
    } else {
        None
    };
    let public = match positions {
        Some(map) => public_delivery(delivery, map, message),
        None => {
            let mut map = HashMap::new();
            map.insert(
                text_of(delivery, "id").to_string(),
                queued_position(state, delivery),
            );
            public_delivery(delivery, &map, message)
        }
    };
    let mut out = Map::new();
    out.insert("delivery".to_string(), public);
    if let Some(value) = delivery.get("resumeAfterUsageLimit") {
        out.insert("resumeAfterUsageLimit".to_string(), value.clone());
    }
    if let Some(value) = delivery.get("planContinuation") {
        out.insert("planContinuation".to_string(), value.clone());
    }
    if let Some(value) = message
        .get("channelId")
        .filter(|value| js_truthy(Some(value)))
    {
        out.insert("channelId".to_string(), value.clone());
    }
    if let Some(value) = message
        .get("senderTaskId")
        .filter(|value| js_truthy(Some(value)))
    {
        out.insert("senderTaskId".to_string(), value.clone());
    }
    if restarted {
        out.insert("restartedResult".to_string(), Value::Bool(true));
    }
    if let Some(turn_id) = restarted_turn_id.filter(|value| !value.is_empty()) {
        out.insert("restartedTurnId".to_string(), Value::String(turn_id));
    }
    let managed: Vec<Value> = message
        .get("attachments")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|attachment| {
                    let mut summary = attachment_summary(attachment);
                    if let Some(record) = summary.as_object_mut() {
                        record.insert(
                            "path".to_string(),
                            attachment.get("path").cloned().unwrap_or(Value::Null),
                        );
                    }
                    summary
                })
                .collect()
        })
        .unwrap_or_default();
    out.insert("managedAttachments".to_string(), Value::Array(managed));
    Ok(Value::Object(out))
}

fn context_for_delivery(state: &Value, delivery: &Value) -> Result<Value, String> {
    let has_queued = delivery.get("status").and_then(Value::as_str) == Some("queued");
    let positions = if has_queued {
        queued_positions(open_deliveries(state))
    } else {
        HashMap::new()
    };
    delivery_context(state, delivery, Some(&positions))
}

fn contexts_for(state: &Value, deliveries: Vec<&Value>) -> Result<Value, String> {
    if deliveries.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    let has_queued = deliveries
        .iter()
        .any(|delivery| delivery.get("status").and_then(Value::as_str) == Some("queued"));
    let positions = if has_queued {
        queued_positions(open_deliveries(state))
    } else {
        HashMap::new()
    };
    let mut out = Vec::with_capacity(deliveries.len());
    for delivery in deliveries {
        out.push(delivery_context(state, delivery, Some(&positions))?);
    }
    Ok(Value::Array(out))
}

fn queued_receipt(state: &Value, message_id: &str) -> Result<Value, String> {
    let positions = queued_positions(open_deliveries(state));
    let mut items = Vec::new();
    for delivery in deliveries_of_message(state, message_id) {
        let message = required_message(state, message_id)?;
        let item = public_delivery(delivery, &positions, message);
        let mut row = Map::new();
        row.insert(
            "id".to_string(),
            item.get("id").cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "recipientAgentId".to_string(),
            item.get("recipientAgentId").cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "status".to_string(),
            item.get("status").cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "position".to_string(),
            item.get("position").cloned().unwrap_or(Value::Null),
        );
        items.push(Value::Object(row));
    }
    Ok(json!({ "messageId": message_id, "deliveries": items }))
}

fn run_id_origins(id: &str) -> Vec<String> {
    let bytes = id.as_bytes();
    let tail = if bytes.len() >= 8 {
        &id[bytes.len() - 8..]
    } else {
        id
    };
    let all_hex = tail.len() == 8 && tail.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !all_hex {
        return vec![id.to_string()];
    }
    let head = if bytes.len() > 8 {
        &id[..bytes.len() - 8]
    } else {
        ""
    };
    let mut tail_value: i128 = 0;
    for byte in tail.bytes() {
        let digit = (byte as char).to_digit(16).unwrap_or(0) as i128;
        tail_value = tail_value * 16 + digit;
    }
    let mut out = vec![id.to_string()];
    for run in 1..=16_i128 {
        out.push(format!("{}{:08x}", head, (tail_value ^ run) as u32));
    }
    out
}

fn request_holders_map(state: &Value) -> HashMap<String, Vec<String>> {
    let mut holders: HashMap<String, Vec<String>> = HashMap::new();
    for message in state_messages(state) {
        let task_id = message
            .get("taskId")
            .and_then(Value::as_str)
            .or_else(|| message.get("senderTaskId").and_then(Value::as_str))
            .unwrap_or("");
        if task_id.is_empty() || sender_kind(message) != "agent" {
            continue;
        }
        let Some(request_ids) = message.get("heldRequestIds").and_then(Value::as_array) else {
            continue;
        };
        let agent = sender_agent_id(message).unwrap_or("");
        for request_id in request_ids {
            let Some(request_id) = request_id.as_str() else {
                continue;
            };
            let key = format!("{agent}:{request_id}");
            let entry = holders.entry(key).or_default();
            if !entry.iter().any(|known| known == task_id) {
                entry.push(task_id.to_string());
            }
        }
    }
    holders
}

fn answered_keys(state: &Value) -> HashSet<String> {
    let mut keys = HashSet::new();
    for message in state_messages(state) {
        if message.as_object().is_some_and(is_answer) {
            keys.insert(format!(
                "{}:{}",
                text_of(message, "replyToMessageId"),
                sender_agent_id(message).unwrap_or("")
            ));
        }
    }
    keys
}

fn source_turn_matches(
    turns: &HashMap<String, Option<String>>,
    message_id: &str,
    turn_id: &str,
) -> bool {
    turns.get(message_id).and_then(|entry| entry.as_deref()) == Some(turn_id)
}

fn agent_message_from_turn_to(
    state: &Value,
    agent_id: &str,
    turn_id: &str,
    recipient_agent_id: &str,
    turn_request_ids: &HashSet<String>,
    counts: impl Fn(&Value) -> bool,
) -> bool {
    let turns = source_turns(state);
    state_messages(state).iter().any(|message| {
        if sender_kind(message) != "agent" || sender_agent_id(message) != Some(agent_id) {
            return false;
        }
        let message_id = text_of(message, "id");
        if !source_turn_matches(&turns, message_id, turn_id) || !counts(message) {
            return false;
        }
        if message
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .is_some_and(|id| turn_request_ids.contains(id))
        {
            return false;
        }
        deliveries_of_message(state, message_id)
            .iter()
            .any(|delivery| {
                delivery.get("recipientAgentId").and_then(Value::as_str) == Some(recipient_agent_id)
            })
    })
}

fn op_receipt(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_id = text_field(input, "messageId")?;
    outcome_result(queued_receipt(state, message_id))
}

fn op_next_queue_order(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let mut max = -1.0;
    for delivery in deliveries_for_agent(state, agent_id) {
        if let Some(order) = delivery.get("queueOrder").and_then(Value::as_f64)
            && order > max
        {
            max = order;
        }
    }
    Ok(json!(max + 1.0))
}

fn op_receipt_for_key(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let key = text_field(input, "key")?;
    let message_id = state_idempotency(state)
        .and_then(|record| record.get(key))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let Some(message_id) = message_id else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(queued_receipt(state, message_id))
}

fn op_task_id_for_key(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let key = text_field(input, "key")?;
    let message_id = state_idempotency(state)
        .and_then(|record| record.get(key))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let Some(message_id) = message_id else {
        return Ok(Value::Null);
    };
    let task_id = message_by_id(state, message_id)
        .and_then(|message| message.get("taskId"))
        .and_then(Value::as_str);
    Ok(task_id.map_or(Value::Null, |value| Value::String(value.to_string())))
}

fn op_delivery_for_key(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let key = text_field(input, "key")?;
    let message_id = state_idempotency(state)
        .and_then(|record| record.get(key))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let Some(message_id) = message_id else {
        return outcome_result(Ok(Value::Null));
    };
    let Some(delivery) = deliveries_of_message(state, message_id).into_iter().next() else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(context_for_delivery(state, delivery))
}

fn op_messaging_origin(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let origin = delivery_by_id(state, delivery_id)
        .and_then(|delivery| delivery.get("messageId"))
        .and_then(Value::as_str)
        .and_then(|message_id| message_by_id(state, message_id))
        .and_then(|message| message.get("messaging"))
        .filter(|value| js_truthy(Some(value)))
        .cloned();
    Ok(origin.unwrap_or(Value::Null))
}

fn op_answer_return(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let recipients = string_array(input, "recipients")?;
    let request_ids = string_array(input, "requestIds")?;
    let first_recipient = recipients.first().cloned().unwrap_or_default();
    let mut origins: Vec<Option<Value>> = Vec::new();
    for request_id in &request_ids {
        let origin = message_by_id(state, request_id).and_then(|message| {
            let sender = message.get("sender")?.as_object()?;
            if sender.get("kind").and_then(Value::as_str) != Some("agent") {
                return None;
            }
            if sender.get("agentId").and_then(Value::as_str) != Some(first_recipient.as_str()) {
                return None;
            }
            message
                .get("messagingReturn")
                .filter(|value| !value.is_null())
                .cloned()
        });
        origins.push(origin);
    }
    let mut found = false;
    let mut found_origin = Value::Null;
    if recipients.len() == 1
        && let Some(Some(first)) = origins.first()
        && let Some(first_link) = first.get("linkId").and_then(Value::as_str)
    {
        let first_platform = first
            .get("platformMessageId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let mismatch = origins.iter().any(|entry| match entry {
            None => true,
            Some(entry) => {
                entry.get("linkId").and_then(Value::as_str) != Some(first_link)
                    || entry
                        .get("platformMessageId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        != first_platform
            }
        });
        if !mismatch {
            found = true;
            found_origin = first.clone();
        }
    }
    Ok(json!({ "found": found, "origin": found_origin }))
}

fn op_answer_task_id(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let sender_agent = text_field(input, "senderAgentId")?;
    let reply_id = text_field(input, "replyToMessageId")?;
    let recipients = string_array(input, "recipientAgentIds")?;
    if recipients.len() != 1 {
        return Ok(Value::Null);
    }
    let Some(request) = message_by_id(state, reply_id) else {
        return Ok(Value::Null);
    };
    let sender_task = request
        .get("senderTaskId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let sender_matches =
        sender_kind(request) == "agent" && sender_agent_id(request) == Some(recipients[0].as_str());
    let Some(sender_task) = sender_task else {
        return Ok(Value::Null);
    };
    if !sender_matches {
        return Ok(Value::Null);
    }
    let received = deliveries_of_message(state, reply_id)
        .iter()
        .any(|delivery| {
            delivery.get("recipientAgentId").and_then(Value::as_str) == Some(sender_agent)
        });
    Ok(if received {
        Value::String(sender_task.to_string())
    } else {
        Value::Null
    })
}

fn op_side_thread_waits(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let message_id = text_field(input, "messageId")?;
    let Some(message) = message_by_id(state, message_id) else {
        return Ok(json!({ "waits": false }));
    };
    let sender_task = message
        .get("senderTaskId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let sender_agent = sender_agent_id(message);
    let (Some(sender_task), Some(sender_agent)) = (sender_task, sender_agent) else {
        return Ok(json!({ "waits": false }));
    };
    let mut waits = false;
    for request in state_messages(state) {
        if request.get("senderTaskId").and_then(Value::as_str) != Some(sender_task) {
            continue;
        }
        if sender_kind(request) != "agent" || sender_agent_id(request) != Some(sender_agent) {
            continue;
        }
        if request.get("expectsReply") == Some(&Value::Bool(false)) {
            continue;
        }
        let Some(request_id) = request.get("id").and_then(Value::as_str) else {
            continue;
        };
        let delivered = state_deliveries(state).iter().any(|delivery| {
            delivery.get("messageId").and_then(Value::as_str) == Some(request_id)
                && delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
        });
        if !delivered {
            continue;
        }
        let answered = state_messages(state).iter().any(|answer| {
            answer.as_object().is_some_and(is_answer)
                && sender_agent_id(answer) == Some(agent_id)
                && answer.get("replyToMessageId").and_then(Value::as_str) == Some(request_id)
        });
        if !answered {
            waits = true;
            break;
        }
    }
    Ok(json!({ "waits": waits }))
}

fn op_unresolved_messaging_deliveries(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let link_id = text_field(input, "linkId")?;
    let mut deliveries: Vec<&Value> = open_deliveries(state)
        .into_iter()
        .filter(|delivery| {
            delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|message_id| message_by_id(state, message_id))
                .and_then(|message| message.get("messaging"))
                .and_then(|messaging| messaging.get("linkId"))
                .and_then(Value::as_str)
                == Some(link_id)
        })
        .collect();
    deliveries.sort_by(|left, right| compare_queue(left, right));
    outcome_result(contexts_for(state, deliveries))
}

fn execution_message_ids(state: &Value) -> HashSet<String> {
    let mut ids = HashSet::new();
    for message in state_messages(state) {
        if (message
            .get("channelId")
            .is_some_and(|value| js_truthy(Some(value)))
            || message
                .get("messaging")
                .is_some_and(|value| js_truthy(Some(value)))
            || message
                .get("taskId")
                .is_some_and(|value| js_truthy(Some(value)))
            || message
                .get("welcome")
                .is_some_and(|value| js_truthy(Some(value))))
            && let Some(id) = message.get("id").and_then(Value::as_str)
        {
            ids.insert(id.to_string());
        }
    }
    ids
}

fn op_queued_execution_delivery_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let execution_ids = execution_message_ids(state);
    let mut deliveries: Vec<&Value> = deliveries_for_agent(state, agent_id)
        .into_iter()
        .filter(|delivery| {
            delivery.get("status").and_then(Value::as_str) == Some("queued")
                && !waits_plan(delivery)
                && delivery
                    .get("messageId")
                    .and_then(Value::as_str)
                    .is_some_and(|message_id| execution_ids.contains(message_id))
        })
        .collect();
    deliveries.sort_by(|left, right| compare_queue(left, right));
    Ok(Value::Array(
        deliveries
            .into_iter()
            .filter_map(|delivery| delivery.get("id").and_then(Value::as_str))
            .map(|id| Value::String(id.to_string()))
            .collect(),
    ))
}

fn op_open_welcome_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let delivery = deliveries_for_agent(state, agent_id)
        .into_iter()
        .find(|delivery| {
            matches!(
                delivery.get("status").and_then(Value::as_str),
                Some("queued") | Some("starting") | Some("running")
            ) && delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|message_id| message_by_id(state, message_id))
                .and_then(|message| message.get("welcome"))
                == Some(&Value::Bool(true))
        });
    Ok(delivery.cloned().unwrap_or(Value::Null))
}

fn op_is_welcome_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let welcome = delivery_by_id(state, delivery_id)
        .and_then(|delivery| delivery.get("messageId"))
        .and_then(Value::as_str)
        .and_then(|message_id| message_by_id(state, message_id))
        .and_then(|message| message.get("welcome"))
        == Some(&Value::Bool(true));
    Ok(Value::Bool(welcome))
}

fn op_is_agent_setup_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let setup = delivery_by_id(state, delivery_id)
        .and_then(|delivery| delivery.get("messageId"))
        .and_then(Value::as_str)
        .and_then(|message_id| message_by_id(state, message_id))
        .and_then(|message| message.get("agentSetup"))
        == Some(&Value::Bool(true));
    Ok(Value::Bool(setup))
}

fn op_task_id_for_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let task_id = delivery_by_id(state, delivery_id)
        .and_then(|delivery| delivery.get("messageId"))
        .and_then(Value::as_str)
        .and_then(|message_id| message_by_id(state, message_id))
        .and_then(|message| message.get("taskId"))
        .and_then(Value::as_str);
    Ok(task_id.map_or(Value::Null, |value| Value::String(value.to_string())))
}

fn op_lane_id_for_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return Ok(Value::Null);
    };
    let lane = delivery_lane(delivery, state, lane_flags(input));
    Ok(lane.map_or(Value::Null, Value::String))
}

fn lanes_with_work(
    state: &Value,
    agent_id: &str,
    queued_only: bool,
    lanes: Option<&Map<String, Value>>,
) -> Vec<String> {
    let deliveries: Vec<&Value> = if queued_only {
        queued_for(state, agent_id)
    } else {
        open_deliveries_of(state, agent_id)
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for delivery in deliveries {
        if let Some(lane) = delivery_lane(delivery, state, lanes)
            && seen.insert(lane.clone())
        {
            out.push(lane);
        }
    }
    out
}

fn channel_lane_id(lane: &str) -> Option<String> {
    lane.strip_prefix("\u{1}channel:").map(str::to_string)
}

fn op_channel_lanes(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let queued_only = flag(input, "queuedOnly");
    let lanes = lanes_with_work(state, agent_id, queued_only, lane_flags(input));
    Ok(Value::Array(
        lanes
            .into_iter()
            .filter(|lane| channel_lane_id(lane).is_some())
            .map(Value::String)
            .collect(),
    ))
}

fn op_side_lanes(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let queued_only = flag(input, "queuedOnly");
    let lanes = lanes_with_work(state, agent_id, queued_only, lane_flags(input));
    Ok(Value::Array(
        lanes
            .into_iter()
            .filter(|lane| lane == "\u{1}messaging" || channel_lane_id(lane).is_some())
            .map(Value::String)
            .collect(),
    ))
}

fn sender_pair(record: &Value) -> (String, String) {
    let sender = record.get("sender").and_then(Value::as_object);
    let kind = sender
        .and_then(|item| item.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let agent = sender
        .and_then(|item| item.get("agentId"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (kind, agent)
}

fn op_routine_run_turns(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let Some(start) = delivery_by_id(state, delivery_id) else {
        return Ok(Value::Null);
    };
    let Some(start_turn) = start
        .get("turnId")
        .and_then(Value::as_str)
        .filter(|turn| !turn.is_empty())
        .map(str::to_string)
    else {
        return Ok(Value::Null);
    };
    let agent_id = text_of(start, "recipientAgentId").to_string();
    let turns_map = source_turns(state);
    let mut deliveries_of: HashMap<String, Vec<Value>> = HashMap::new();
    for delivery in state_deliveries(state) {
        let message_id = text_of(delivery, "messageId").to_string();
        deliveries_of
            .entry(message_id)
            .or_default()
            .push(delivery.clone());
    }
    let mut answers_to: HashMap<String, Vec<Value>> = HashMap::new();
    let mut updates_from: HashMap<String, Vec<Value>> = HashMap::new();
    for message in state_messages(state) {
        let (sender_kind, sender_agent) = sender_pair(message);
        let is_answer = sender_kind == "agent"
            && message.get("replyToMessageId") != Some(&Value::Null)
            && message.get("expectsReply") == Some(&Value::Bool(false));
        if is_answer && let Some(reply_id) = message.get("replyToMessageId").and_then(Value::as_str)
        {
            answers_to
                .entry(reply_id.to_string())
                .or_default()
                .push(message.clone());
        }
        let turn = turns_map
            .get(text_of(message, "id"))
            .and_then(|entry| entry.clone());
        if sender_kind == "agent"
            && message.get("expectsReply") == Some(&Value::Bool(false))
            && let Some(turn) = turn
        {
            updates_from
                .entry(format!("{sender_agent}:{turn}"))
                .or_default()
                .push(message.clone());
        }
    }
    let mut turns: HashSet<String> = HashSet::new();
    turns.insert(start_turn.clone());
    if let Some(previous) = start
        .get("resumeAfterUsageLimit")
        .and_then(|item| item.get("previousTurnIds"))
        .and_then(Value::as_array)
    {
        for turn in previous.iter().filter_map(Value::as_str) {
            turns.insert(turn.to_string());
        }
    }
    let mut checked: HashSet<String> = HashSet::new();
    let mut waiting = false;
    let mut read: Vec<(String, String)> = Vec::new();
    loop {
        let mut found = false;
        for message in state_messages(state) {
            let message_id = text_of(message, "id");
            if checked.contains(message_id) {
                continue;
            }
            let (sender_kind, sender_agent) = sender_pair(message);
            if sender_kind != "agent" || sender_agent != agent_id {
                continue;
            }
            if message.get("expectsReply") == Some(&Value::Bool(false)) {
                continue;
            }
            let turn = turns_map
                .get(message_id)
                .and_then(|entry| entry.clone())
                .unwrap_or_default();
            if !turns.contains(&turn) {
                continue;
            }
            checked.insert(message_id.to_string());
            found = true;
            let sent_list = deliveries_of.get(message_id).cloned().unwrap_or_default();
            for sent in &sent_list {
                let teammate = text_of(sent, "recipientAgentId").to_string();
                if teammate == agent_id {
                    continue;
                }
                let mut teammate_turns: Vec<String> = Vec::new();
                if let Some(turn_id) = sent
                    .get("turnId")
                    .and_then(Value::as_str)
                    .filter(|item| !item.is_empty())
                {
                    teammate_turns.push(turn_id.to_string());
                    if let Some(previous) = sent
                        .get("resumeAfterUsageLimit")
                        .and_then(|item| item.get("previousTurnIds"))
                        .and_then(Value::as_array)
                    {
                        for item in previous.iter().filter_map(Value::as_str) {
                            teammate_turns.push(item.to_string());
                        }
                    }
                }
                let mut answers: Vec<Value> = Vec::new();
                for answer in answers_to.get(message_id).cloned().unwrap_or_default() {
                    let (kind, agent) = sender_pair(&answer);
                    if kind == "agent" && agent == teammate && !answers.contains(&answer) {
                        answers.push(answer);
                    }
                }
                for turn_id in &teammate_turns {
                    for update in updates_from
                        .get(&format!("{teammate}:{turn_id}"))
                        .cloned()
                        .unwrap_or_default()
                    {
                        let update_id = text_of(&update, "id");
                        let receives = deliveries_of.get(update_id).is_some_and(|rows| {
                            rows.iter()
                                .any(|row| text_of(row, "recipientAgentId") == agent_id)
                        });
                        if receives && !answers.contains(&update) {
                            answers.push(update);
                        }
                    }
                }
                let sent_active = sent
                    .get("status")
                    .and_then(Value::as_str)
                    .is_some_and(|status| is_active_delivery(sent) || status == "completed");
                if answers.is_empty() && sent_active {
                    waiting = true;
                }
                for answer in &answers {
                    let answer_id = text_of(answer, "id");
                    for delivery in deliveries_of.get(answer_id).cloned().unwrap_or_default() {
                        if text_of(&delivery, "recipientAgentId") != agent_id {
                            continue;
                        }
                        if delivery
                            .get("status")
                            .and_then(Value::as_str)
                            .is_some_and(|_| is_active_delivery(&delivery))
                        {
                            waiting = true;
                        }
                        let Some(turn_id) = delivery
                            .get("turnId")
                            .and_then(Value::as_str)
                            .filter(|item| !item.is_empty())
                        else {
                            continue;
                        };
                        if delivery.get("status").and_then(Value::as_str) != Some("completed") {
                            continue;
                        }
                        if turns.contains(turn_id) {
                            continue;
                        }
                        if delivery.get("steeredAt").is_some() {
                            continue;
                        }
                        turns.insert(turn_id.to_string());
                        if let Some(previous) = delivery
                            .get("resumeAfterUsageLimit")
                            .and_then(|item| item.get("previousTurnIds"))
                            .and_then(Value::as_array)
                        {
                            for item in previous.iter().filter_map(Value::as_str) {
                                turns.insert(item.to_string());
                            }
                        }
                        let created = text_of(&delivery, "createdAt").to_string();
                        read.push((turn_id.to_string(), created));
                    }
                }
            }
        }
        if !found {
            break;
        }
    }
    read.sort_by(|left, right| right.1.cmp(&left.1));
    let mut turn_ids: Vec<Value> = read
        .into_iter()
        .map(|(turn, _)| Value::String(turn))
        .collect();
    turn_ids.push(Value::String(start_turn));
    Ok(json!({ "turnIds": turn_ids, "waiting": waiting }))
}

fn op_lane_active(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = input.get("taskId").and_then(Value::as_str);
    let lanes = lane_flags(input);
    let active = open_deliveries_of(state, agent_id)
        .into_iter()
        .any(|delivery| {
            matches!(
                delivery.get("status").and_then(Value::as_str),
                Some("starting") | Some("running")
            ) && delivery_lane(delivery, state, lanes).as_deref() == task_id
        });
    Ok(Value::Bool(active))
}

fn op_lane_running_turn_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = input.get("taskId").and_then(Value::as_str);
    let lanes = lane_flags(input);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for delivery in open_deliveries_of(state, agent_id) {
        if delivery.get("status").and_then(Value::as_str) == Some("running")
            && delivery_lane(delivery, state, lanes).as_deref() == task_id
            && let Some(turn_id) = delivery.get("turnId").and_then(Value::as_str)
            && seen.insert(turn_id.to_string())
        {
            out.push(Value::String(turn_id.to_string()));
        }
    }
    Ok(Value::Array(out))
}

fn op_lane_queued_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = input.get("taskId").and_then(Value::as_str);
    let lanes = lane_flags(input);
    let ids = queued_for(state, agent_id)
        .into_iter()
        .filter(|delivery| {
            !waits_plan(delivery) && delivery_lane(delivery, state, lanes).as_deref() == task_id
        })
        .filter_map(|delivery| {
            delivery
                .get("id")
                .and_then(Value::as_str)
                .map(|id| Value::String(id.to_string()))
        })
        .collect();
    Ok(Value::Array(ids))
}

fn op_queued_task_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for delivery in queued_for(state, agent_id) {
        let task_id = delivery
            .get("messageId")
            .and_then(Value::as_str)
            .and_then(|message_id| message_by_id(state, message_id))
            .and_then(|message| message.get("taskId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if !task_id.is_empty() && seen.insert(task_id.to_string()) {
            ids.push(Value::String(task_id.to_string()));
        }
    }
    Ok(Value::Array(ids))
}

fn op_queued_task_messages(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    let teammate_answers = input.get("teammateAnswers") != Some(&Value::Bool(false));
    let mut out = Vec::new();
    for delivery in queued_for(state, agent_id) {
        if waits_plan(delivery) {
            continue;
        }
        let message_id = text_of(delivery, "messageId");
        let message = match required_message(state, message_id) {
            Ok(message) => message,
            Err(error) => return outcome_result(Err(error)),
        };
        if message.get("taskId").and_then(Value::as_str) != Some(task_id) {
            continue;
        }
        if !teammate_answers
            && sender_kind(message) == "agent"
            && sender_agent_id(message) != Some(agent_id)
        {
            continue;
        }
        out.push(json!({
            "deliveryId": delivery.get("id").cloned().unwrap_or(Value::Null),
            "text": message.get("text").cloned().unwrap_or(Value::Null),
            "createdAt": message.get("createdAt").cloned().unwrap_or(Value::Null),
        }));
    }
    outcome_result(Ok(Value::Array(out)))
}

fn op_task_busy(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    let busy = open_deliveries_of(state, agent_id)
        .into_iter()
        .any(|delivery| {
            is_active_delivery(delivery)
                && delivery
                    .get("messageId")
                    .and_then(Value::as_str)
                    .and_then(|message_id| message_by_id(state, message_id))
                    .and_then(|message| message.get("taskId"))
                    .and_then(Value::as_str)
                    == Some(task_id)
        });
    Ok(Value::Bool(busy))
}

fn op_task_awaits_agent(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    let awaits = open_deliveries_of(state, agent_id)
        .into_iter()
        .any(|delivery| {
            if !is_active_delivery(delivery) {
                return false;
            }
            delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|message_id| message_by_id(state, message_id))
                .is_some_and(|message| {
                    message.get("taskId").and_then(Value::as_str) == Some(task_id)
                        && sender_kind(message) == "agent"
                })
        });
    Ok(Value::Bool(awaits))
}

fn has_reply_from(state: &Value, agent_id: &str, message_id: &str) -> bool {
    state_messages(state).iter().any(|message| {
        sender_kind(message) == "agent"
            && sender_agent_id(message) == Some(agent_id)
            && message.get("replyToMessageId").and_then(Value::as_str) == Some(message_id)
    })
}

fn task_has_own_work(state: &Value, agent_id: &str, task_id: &str) -> bool {
    deliveries_for_agent(state, agent_id)
        .into_iter()
        .any(|delivery| {
            if !is_active_delivery(delivery) {
                return false;
            }
            delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|message_id| message_by_id(state, message_id))
                .is_some_and(|message| {
                    message.get("taskId").and_then(Value::as_str) == Some(task_id)
                        || (message.get("senderTaskId").and_then(Value::as_str) == Some(task_id)
                            && sender_kind(message) == "agent"
                            && sender_agent_id(message) == Some(agent_id))
                })
        })
}

fn answered_request_of<'a>(state: &'a Value, agent_id: &str, reply_to: &str) -> Option<&'a Value> {
    let request = message_by_id(state, reply_to)?;
    if sender_kind(request) != "agent" || sender_agent_id(request) != Some(agent_id) {
        return None;
    }
    if request.get("expectsReply") == Some(&Value::Bool(false)) {
        return None;
    }
    Some(request)
}

type ProviderFlags = HashMap<(String, String), bool>;

fn provider_flags(input: &Map<String, Value>) -> ProviderFlags {
    let mut flags = HashMap::new();
    if let Some(items) = input.get("providerFlags").and_then(Value::as_array) {
        for item in items {
            let Some(pair) = item.as_array() else {
                continue;
            };
            let agent = pair.first().and_then(Value::as_str);
            let task = pair.get(1).and_then(Value::as_str);
            let flag = pair.get(2).and_then(Value::as_bool).unwrap_or(false);
            if let (Some(agent), Some(task)) = (agent, task) {
                flags.insert((agent.to_string(), task.to_string()), flag);
            }
        }
    }
    flags
}

fn provider_probe(flags: &ProviderFlags, agent: &str, task: &str) -> bool {
    flags
        .get(&(agent.to_string(), task.to_string()))
        .copied()
        .unwrap_or(false)
}

fn task_awaits_teammate_ctx(awaited_requests: &[Value], agent_id: &str, task_id: &str) -> bool {
    awaited_requests.iter().any(|request| {
        request.get("taskId").and_then(Value::as_str) == Some(task_id)
            && request.get("senderAgentId").and_then(Value::as_str) == Some(agent_id)
    })
}

fn task_still_works_ctx(
    state: &Value,
    agent_id: &str,
    task_id: &str,
    awaited_requests: &[Value],
    provider: &ProviderFlags,
) -> bool {
    task_has_own_work(state, agent_id, task_id)
        || provider_probe(provider, agent_id, task_id)
        || task_awaits_teammate_ctx(awaited_requests, agent_id, task_id)
}

fn held_by_own_work(
    state: &Value,
    holders: &HashMap<String, Vec<String>>,
    agent_id: &str,
    request_id: &str,
    provider: &ProviderFlags,
) -> bool {
    let key = format!("{agent_id}:{request_id}");
    holders.get(&key).is_some_and(|tasks| {
        tasks.iter().any(|task| {
            task_has_own_work(state, agent_id, task) || provider_probe(provider, agent_id, task)
        })
    })
}

fn awaited_thread_requests(state: &Value, provider: &ProviderFlags) -> Vec<Value> {
    let states: Vec<String> = ["queued", "starting", "running"]
        .iter()
        .map(|value| (*value).to_string())
        .collect();
    let candidates = awaited_candidates(state, &states);
    let holders = request_holders_map(state);
    let mut requests = Vec::new();
    for candidate in candidates {
        let completed = candidate.get("completed") == Some(&Value::Bool(true));
        let request = candidate.get("request").cloned().unwrap_or(Value::Null);
        if completed {
            let recipient = text_of(&request, "recipientAgentId");
            let message_id = text_of(&request, "messageId");
            if !held_by_own_work(state, &holders, recipient, message_id, provider) {
                continue;
            }
        }
        requests.push(request);
    }
    requests
}

fn held_by_task_ctx(
    state: &Value,
    holders: &HashMap<String, Vec<String>>,
    awaited_requests: &[Value],
    provider: &ProviderFlags,
    agent_id: &str,
    request_id: &str,
    except_task_ids: &HashSet<String>,
) -> bool {
    let key = format!("{agent_id}:{request_id}");
    let Some(task_ids) = holders.get(&key) else {
        return false;
    };
    let candidates: Vec<&String> = task_ids
        .iter()
        .filter(|task_id| !except_task_ids.contains(*task_id))
        .collect();
    if candidates.is_empty() || has_reply_from(state, agent_id, request_id) {
        return false;
    }
    candidates
        .into_iter()
        .any(|task_id| task_still_works_ctx(state, agent_id, task_id, awaited_requests, provider))
}

fn still_works_on_ctx(
    state: &Value,
    holders: &HashMap<String, Vec<String>>,
    awaited_requests: &[Value],
    provider: &ProviderFlags,
    delivery: &Value,
    request_id: &str,
) -> bool {
    is_active_delivery(delivery)
        || (delivery.get("status").and_then(Value::as_str) == Some("completed")
            && held_by_task_ctx(
                state,
                holders,
                awaited_requests,
                provider,
                text_of(delivery, "recipientAgentId"),
                request_id,
                &HashSet::new(),
            ))
}

fn turn_after_request_ended(
    state: &Value,
    held: &Value,
    request: &Value,
    lanes: Option<&Map<String, Value>>,
) -> bool {
    let lane = delivery_lane(held, state, lanes);
    let agent_id = text_of(held, "recipientAgentId");
    let request_created = text_of(request, "createdAt");
    state_deliveries(state).iter().any(|candidate| {
        text_of(candidate, "recipientAgentId") == agent_id
            && candidate
                .get("turnId")
                .is_some_and(|value| !value.is_null())
            && candidate.get("steeredAt").is_none()
            && !is_active_delivery(candidate)
            && text_of(candidate, "createdAt") > request_created
            && delivery_lane(candidate, state, lanes) == lane
    })
}

fn is_held_reply_ctx(
    state: &Value,
    delivery: &Value,
    lanes: Option<&Map<String, Value>>,
    holders: &HashMap<String, Vec<String>>,
    awaited_requests: &[Value],
    provider: &ProviderFlags,
) -> Result<bool, String> {
    let message_id = text_of(delivery, "messageId");
    let reply = required_message(state, message_id)?;
    if !reply.as_object().is_some_and(is_answer) {
        return Ok(false);
    }
    let reply_to = reply
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let agent_id = text_of(delivery, "recipientAgentId");
    let Some(request) = answered_request_of(state, agent_id, reply_to) else {
        return Ok(false);
    };
    let answered_by = sender_agent_id(reply).unwrap_or("");
    let request_id = text_of(request, "id");
    let held = deliveries_of_message(state, request_id)
        .into_iter()
        .any(|candidate| {
            text_of(candidate, "recipientAgentId") != answered_by
                && still_works_on_ctx(
                    state,
                    holders,
                    awaited_requests,
                    provider,
                    candidate,
                    request_id,
                )
                && !turn_after_request_ended(state, delivery, request, lanes)
        });
    Ok(held)
}

fn is_chat_message_from_person(message: &Value) -> bool {
    if sender_kind(message) != "user" || message.get("welcome") == Some(&Value::Bool(true)) {
        return false;
    }
    let Some(record) = message.as_object() else {
        return false;
    };
    !record.contains_key("channelId")
        && !record.contains_key("messaging")
        && !record.contains_key("messagingReturn")
}

fn may_start(
    delivery: &Value,
    edit_held: &HashSet<String>,
    queue_updating: &HashSet<String>,
) -> bool {
    let id = text_of(delivery, "id");
    !edit_held.contains(id) && !queue_updating.contains(id)
}

fn string_set(input: &Map<String, Value>, key: &str) -> Result<HashSet<String>, String> {
    Ok(string_array(input, key)?.into_iter().collect())
}

fn optional_turn_id(delivery: &Value) -> Option<Value> {
    let limit = delivery
        .get("resumeAfterUsageLimit")
        .filter(|value| !value.is_null())?;
    limit.get("turnId").cloned()
}

fn sender_member_id(message: &Value) -> Option<Value> {
    let member = message
        .get("senderMember")
        .filter(|value| !value.is_null())?;
    member.get("id").cloned()
}

fn plain_own_task_report(state: &Value, message: &Value, delivery: &Value) -> bool {
    let present = |record: &Value, key: &str| record.get(key).is_some_and(|value| !value.is_null());
    let count = |key: &str| match message.get(key) {
        Some(Value::Array(items)) => items.len() as f64,
        _ => 0.0,
    };
    let idempotency_key = format!("restarted-result:{}", text_of(delivery, "id"));
    let idempotency_undefined =
        !state_idempotency(state).is_some_and(|record| record.contains_key(&idempotency_key));
    let sender_task_present = present(message, "senderTaskId");
    let sender_is_agent = sender_kind(message) == "agent";
    let sender_is_recipient =
        sender_agent_id(message) == Some(text_of(delivery, "recipientAgentId"));
    let channel_present = present(message, "channelId");
    let messaging_present = present(message, "messaging");
    let expects_reply_false = message.get("expectsReply") == Some(&Value::Bool(false));
    let reply_to_null = message.get("replyToMessageId") == Some(&Value::Null);
    let held_count = count("heldRequestIds");
    let requester_count = count("requesterIds");
    let plan_continuation_undefined = !delivery
        .as_object()
        .is_some_and(|record| record.contains_key("planContinuation"));
    sender_task_present
        && sender_is_agent
        && sender_is_recipient
        && !channel_present
        && !messaging_present
        && expects_reply_false
        && reply_to_null
        && held_count == 0.0
        && requester_count == 0.0
        && plan_continuation_undefined
        && idempotency_undefined
}

fn awaited_candidates(state: &Value, awaited_states: &[String]) -> Vec<Value> {
    let answered = answered_keys(state);
    let mut candidates = Vec::new();
    for delivery in state_deliveries(state) {
        let status = text_of(delivery, "status");
        let completed = status == "completed";
        let candidate_status = if completed {
            "running"
        } else if awaited_states.iter().any(|value| value == status) {
            status
        } else {
            continue;
        };
        let message_id = text_of(delivery, "messageId");
        let Some(message) = message_by_id(state, message_id) else {
            continue;
        };
        let sender_task = message.get("senderTaskId").and_then(Value::as_str);
        let is_task_request = sender_task.is_some_and(|text| !text.is_empty())
            && sender_kind(message) == "agent"
            && message.get("expectsReply") != Some(&Value::Bool(false));
        if !is_task_request {
            continue;
        }
        let recipient = text_of(delivery, "recipientAgentId");
        if answered.contains(&format!("{message_id}:{recipient}")) {
            continue;
        }
        let mut request = Map::new();
        request.insert(
            "deliveryId".to_string(),
            delivery.get("id").cloned().unwrap_or(Value::Null),
        );
        request.insert(
            "senderAgentId".to_string(),
            sender_agent_id(message).map_or(Value::Null, |text| Value::String(text.to_string())),
        );
        request.insert(
            "taskId".to_string(),
            sender_task.map_or(Value::Null, |text| Value::String(text.to_string())),
        );
        request.insert(
            "messageId".to_string(),
            Value::String(message_id.to_string()),
        );
        request.insert(
            "recipientAgentId".to_string(),
            Value::String(recipient.to_string()),
        );
        request.insert(
            "status".to_string(),
            Value::String(candidate_status.to_string()),
        );
        let mut candidate = Map::new();
        candidate.insert("completed".to_string(), Value::Bool(completed));
        candidate.insert("request".to_string(), Value::Object(request));
        candidates.push(Value::Object(candidate));
    }
    candidates
}

fn op_awaited_candidates(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let awaited_states = string_array(input, "awaitedStates")?;
    Ok(Value::Array(awaited_candidates(state, &awaited_states)))
}

fn messaging_return_of<'a>(state: &'a Value, delivery: &Value) -> Option<&'a Map<String, Value>> {
    let message = message_by_id(state, text_of(delivery, "messageId"))?;
    message
        .get("messagingReturn")
        .filter(|value| !value.is_null())?
        .as_object()
}

fn op_pending_messaging_returns(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let link_id = text_field(input, "linkId")?;
    let platform = input
        .get("platformMessageId")
        .cloned()
        .unwrap_or(Value::Null);
    let lanes = lane_flags(input);
    let provider = provider_flags(input);
    let awaited_requests = awaited_thread_requests(state, &provider);
    let holders = request_holders_map(state);
    let on_link: Vec<&Value> = open_deliveries(state)
        .into_iter()
        .filter(|delivery| {
            messaging_return_of(state, delivery)
                .and_then(|value| value.get("linkId"))
                .and_then(Value::as_str)
                == Some(link_id)
        })
        .collect();
    let for_message: Vec<&Value> = on_link
        .iter()
        .copied()
        .filter(|delivery| {
            messaging_return_of(state, delivery)
                .and_then(|value| value.get("platformMessageId"))
                .is_some_and(|stored| stored == &platform)
        })
        .collect();
    let linked = if for_message.is_empty() {
        on_link
    } else {
        for_message
    };
    let linked_ids: HashSet<String> = linked
        .iter()
        .filter_map(|delivery| {
            delivery
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let mut entries = Vec::new();
    for delivery in &linked {
        let status = text_of(delivery, "status");
        let agent_id = text_of(delivery, "recipientAgentId");
        let lane = delivery_lane(delivery, state, lanes);
        let lane_active = if status == "queued" {
            open_deliveries_of(state, agent_id)
                .into_iter()
                .any(|candidate| {
                    matches!(
                        candidate.get("status").and_then(Value::as_str),
                        Some("starting") | Some("running")
                    ) && delivery_lane(candidate, state, lanes) == lane
                })
        } else {
            false
        };
        let first_queued = if status == "queued" {
            let mut found = None;
            for candidate in queued_for(state, agent_id) {
                if waits_plan(candidate) {
                    continue;
                }
                if delivery_lane(candidate, state, lanes) != lane {
                    continue;
                }
                match is_held_reply_ctx(
                    state,
                    candidate,
                    lanes,
                    &holders,
                    &awaited_requests,
                    &provider,
                ) {
                    Ok(true) => continue,
                    Ok(false) => {
                        found = Some(candidate);
                        break;
                    }
                    Err(error) => return outcome_result(Err(error)),
                }
            }
            found
        } else {
            None
        };
        let mut entry = Map::new();
        entry.insert(
            "id".to_string(),
            delivery.get("id").cloned().unwrap_or(Value::Null),
        );
        entry.insert("agentId".to_string(), Value::String(agent_id.to_string()));
        entry.insert("lane".to_string(), Value::String(lane.unwrap_or_default()));
        entry.insert("status".to_string(), Value::String(status.to_string()));
        entry.insert(
            "firstQueuedId".to_string(),
            first_queued
                .and_then(|delivery| delivery.get("id").cloned())
                .unwrap_or(Value::Null),
        );
        entry.insert("laneActive".to_string(), Value::Bool(lane_active));
        entries.push(Value::Object(entry));
    }
    let mut order: Vec<String> = Vec::new();
    let mut by_agent: HashMap<String, Map<String, Value>> = HashMap::new();
    let set_request = |order: &mut Vec<String>,
                       by_agent: &mut HashMap<String, Map<String, Value>>,
                       agent_id: String,
                       entry: Map<String, Value>| {
        if !by_agent.contains_key(&agent_id) {
            order.push(agent_id.clone());
        }
        by_agent.insert(agent_id, entry);
    };
    for entry in &entries {
        let agent_id = text_of(entry, "agentId").to_string();
        let lane = text_of(entry, "lane").to_string();
        let status = text_of(entry, "status");
        let mut out_entry = Map::new();
        out_entry.insert("agentId".to_string(), Value::String(agent_id.clone()));
        out_entry.insert("lane".to_string(), Value::String(lane));
        if status != "queued" {
            out_entry.insert("started".to_string(), Value::Bool(true));
            out_entry.insert("behindOtherWork".to_string(), Value::Bool(false));
            set_request(&mut order, &mut by_agent, agent_id, out_entry);
            continue;
        }
        if by_agent.contains_key(&agent_id) {
            continue;
        }
        let first_queued_id = entry.get("firstQueuedId").and_then(Value::as_str);
        let lane_active = entry.get("laneActive") == Some(&Value::Bool(true));
        let behind =
            lane_active || first_queued_id.is_some_and(|first| !linked_ids.contains(first));
        out_entry.insert("started".to_string(), Value::Bool(false));
        out_entry.insert("behindOtherWork".to_string(), Value::Bool(behind));
        set_request(&mut order, &mut by_agent, agent_id, out_entry);
    }
    let requests: Vec<Value> = order
        .into_iter()
        .filter_map(|agent_id| by_agent.remove(&agent_id).map(Value::Object))
        .collect();
    outcome_result(Ok(Value::Array(requests)))
}

fn has_answered(state: &Value, request_id: &str, agent_id: &str) -> bool {
    state_messages(state).iter().any(|message| {
        message.as_object().is_some_and(is_answer)
            && sender_agent_id(message) == Some(agent_id)
            && message.get("replyToMessageId").and_then(Value::as_str) == Some(request_id)
    })
}

fn op_still_working_recipients(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let request_id = text_field(input, "requestId")?;
    if answered_request_of(state, agent_id, request_id).is_none() {
        return Ok(Value::Array(Vec::new()));
    }
    let provider = provider_flags(input);
    let awaited_requests = awaited_thread_requests(state, &provider);
    let holders = request_holders_map(state);
    let mut out = Vec::new();
    for delivery in state_deliveries(state) {
        if delivery.get("messageId").and_then(Value::as_str) == Some(request_id)
            && still_works_on_ctx(
                state,
                &holders,
                &awaited_requests,
                &provider,
                delivery,
                request_id,
            )
            && !has_answered(state, request_id, text_of(delivery, "recipientAgentId"))
        {
            out.push(Value::String(
                text_of(delivery, "recipientAgentId").to_string(),
            ));
        }
    }
    Ok(Value::Array(out))
}

fn op_answered_request(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return Ok(Value::Bool(false));
    };
    let Some(request) = message_by_id(state, text_of(delivery, "messageId")) else {
        return Ok(Value::Bool(false));
    };
    if sender_kind(request) != "agent"
        || request
            .get("channelId")
            .is_some_and(|value| js_truthy(Some(value)))
    {
        return Ok(Value::Bool(false));
    }
    let key = format!(
        "{}:{}",
        text_of(request, "id"),
        text_of(delivery, "recipientAgentId")
    );
    Ok(Value::Bool(answered_keys(state).contains(&key)))
}

fn op_next_queued(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = input.get("taskId").and_then(Value::as_str);
    let lanes = lane_flags(input);
    let edit_held = string_set(input, "editHeldIds")?;
    let queue_updating = string_set(input, "queueUpdatingIds")?;
    let provider = provider_flags(input);
    let awaited_requests = awaited_thread_requests(state, &provider);
    let holders = request_holders_map(state);
    let lane_active = open_deliveries_of(state, agent_id)
        .into_iter()
        .any(|delivery| {
            matches!(
                delivery.get("status").and_then(Value::as_str),
                Some("starting") | Some("running")
            ) && delivery_lane(delivery, state, lanes).as_deref() == task_id
        });
    if lane_active {
        return outcome_result(Ok(Value::Null));
    }
    let mut found = None;
    for candidate in queued_for(state, agent_id) {
        if delivery_lane(candidate, state, lanes).as_deref() != task_id {
            continue;
        }
        match is_held_reply_ctx(
            state,
            candidate,
            lanes,
            &holders,
            &awaited_requests,
            &provider,
        ) {
            Ok(true) => continue,
            Ok(false) => {
                found = Some(candidate);
                break;
            }
            Err(error) => return outcome_result(Err(error)),
        }
    }
    let Some(delivery) = found else {
        return outcome_result(Ok(Value::Null));
    };
    if !may_start(delivery, &edit_held, &queue_updating) {
        return outcome_result(Ok(Value::Null));
    }
    outcome_result(delivery_context(state, delivery, None))
}

fn op_replies_to_start_with(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let lanes = lane_flags(input);
    let edit_held = string_set(input, "editHeldIds")?;
    let queue_updating = string_set(input, "queueUpdatingIds")?;
    let Some(next) = delivery_by_id(state, delivery_id) else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    let message_id = text_of(next, "messageId");
    let message = match required_message(state, message_id) {
        Ok(message) => message,
        Err(error) => return outcome_result(Err(error)),
    };
    let request_id = if message.as_object().is_some_and(is_answer) {
        message
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    } else {
        None
    };
    let Some(request_id) = request_id else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    let lane = delivery_lane(next, state, lanes);
    let mut selected: Vec<&Value> = Vec::new();
    for candidate in queued_for(state, text_of(next, "recipientAgentId")) {
        if text_of(candidate, "id") == text_of(next, "id")
            || !may_start(candidate, &edit_held, &queue_updating)
            || delivery_lane(candidate, state, lanes) != lane
        {
            continue;
        }
        let candidate_id = text_of(candidate, "messageId");
        let reply = match required_message(state, candidate_id) {
            Ok(reply) => reply,
            Err(error) => return outcome_result(Err(error)),
        };
        if reply.as_object().is_some_and(is_answer)
            && reply.get("replyToMessageId").and_then(Value::as_str) == Some(request_id.as_str())
        {
            selected.push(candidate);
        }
    }
    outcome_result(contexts_for(state, selected))
}

fn op_user_messages_to_start_with(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let lanes = lane_flags(input);
    let edit_held = string_set(input, "editHeldIds")?;
    let queue_updating = string_set(input, "queueUpdatingIds")?;
    let provider = provider_flags(input);
    let awaited_requests = awaited_thread_requests(state, &provider);
    let holders = request_holders_map(state);
    let next = delivery_by_id(state, delivery_id);
    let first = match next {
        Some(next) => match required_message(state, text_of(next, "messageId")) {
            Ok(message) => Some(message),
            Err(error) => return outcome_result(Err(error)),
        },
        None => None,
    };
    let Some(next) = next else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    let Some(first) = first else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    if !is_chat_message_from_person(first) {
        return outcome_result(Ok(Value::Array(Vec::new())));
    }
    let lane = delivery_lane(next, state, lanes);
    let agent_id = text_of(next, "recipientAgentId");
    let mut queued = Vec::new();
    for candidate in queued_for(state, agent_id) {
        if delivery_lane(candidate, state, lanes) != lane {
            continue;
        }
        match is_held_reply_ctx(
            state,
            candidate,
            lanes,
            &holders,
            &awaited_requests,
            &provider,
        ) {
            Ok(true) => continue,
            Ok(false) => queued.push(candidate),
            Err(error) => return outcome_result(Err(error)),
        }
    }
    let start = queued
        .iter()
        .position(|candidate| text_of(candidate, "id") == text_of(next, "id"));
    let Some(start) = start else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    let next_turn = optional_turn_id(next);
    let first_member = sender_member_id(first);
    let mut run = Vec::new();
    for candidate in queued.into_iter().skip(start + 1) {
        let message = match required_message(state, text_of(candidate, "messageId")) {
            Ok(message) => message,
            Err(error) => return outcome_result(Err(error)),
        };
        if !may_start(candidate, &edit_held, &queue_updating)
            || optional_turn_id(candidate) != next_turn
            || !is_chat_message_from_person(message)
            || sender_member_id(message) != first_member
        {
            break;
        }
        run.push(candidate);
    }
    outcome_result(contexts_for(state, run))
}

fn op_own_task_reports_to_start_with(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let lanes = lane_flags(input);
    let edit_held = string_set(input, "editHeldIds")?;
    let queue_updating = string_set(input, "queueUpdatingIds")?;
    let provider = provider_flags(input);
    let awaited_requests = awaited_thread_requests(state, &provider);
    let holders = request_holders_map(state);
    let next = delivery_by_id(state, delivery_id);
    let first_plain = match next {
        Some(next) => {
            let message = match required_message(state, text_of(next, "messageId")) {
                Ok(message) => message,
                Err(error) => return outcome_result(Err(error)),
            };
            plain_own_task_report(state, message, next)
        }
        None => false,
    };
    let Some(next) = next else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    if !first_plain {
        return outcome_result(Ok(Value::Array(Vec::new())));
    }
    let lane = delivery_lane(next, state, lanes);
    let agent_id = text_of(next, "recipientAgentId");
    let mut queued = Vec::new();
    for candidate in queued_for(state, agent_id) {
        if delivery_lane(candidate, state, lanes) != lane {
            continue;
        }
        match is_held_reply_ctx(
            state,
            candidate,
            lanes,
            &holders,
            &awaited_requests,
            &provider,
        ) {
            Ok(true) => continue,
            Ok(false) => queued.push(candidate),
            Err(error) => return outcome_result(Err(error)),
        }
    }
    let start = queued
        .iter()
        .position(|candidate| text_of(candidate, "id") == text_of(next, "id"));
    let Some(start) = start else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    let next_turn = optional_turn_id(next);
    let mut run = Vec::new();
    for candidate in queued.into_iter().skip(start + 1) {
        if !may_start(candidate, &edit_held, &queue_updating)
            || optional_turn_id(candidate) != next_turn
        {
            break;
        }
        let message = match required_message(state, text_of(candidate, "messageId")) {
            Ok(message) => message,
            Err(error) => return outcome_result(Err(error)),
        };
        if !plain_own_task_report(state, message, candidate) {
            break;
        }
        run.push(candidate);
    }
    outcome_result(contexts_for(state, run))
}

fn op_plan_continuations_to_start_with(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let lanes = lane_flags(input);
    let Some(next) = delivery_by_id(state, delivery_id) else {
        return outcome_result(Ok(Value::Array(Vec::new())));
    };
    if !waits_plan(next) {
        return outcome_result(Ok(Value::Array(Vec::new())));
    }
    let lane = delivery_lane(next, state, lanes);
    let agent_id = text_of(next, "recipientAgentId");
    let selected: Vec<&Value> = queued_for(state, agent_id)
        .into_iter()
        .filter(|candidate| {
            text_of(candidate, "id") != text_of(next, "id")
                && waits_plan(candidate)
                && delivery_lane(candidate, state, lanes) == lane
        })
        .collect();
    outcome_result(contexts_for(state, selected))
}

fn queued_positions_for_agent(deliveries: &[&Value], agent_id: &str) -> HashMap<String, f64> {
    let mut queued: Vec<&Value> = deliveries
        .iter()
        .copied()
        .filter(|delivery| {
            text_of(delivery, "status") == "queued"
                && !waits_plan(delivery)
                && text_of(delivery, "recipientAgentId") == agent_id
        })
        .collect();
    queued.sort_by(|left, right| compare_queue(left, right));
    let mut counts: HashMap<String, f64> = HashMap::new();
    let mut positions = HashMap::new();
    for delivery in queued {
        let recipient = text_of(delivery, "recipientAgentId").to_string();
        let next = counts.get(&recipient).copied().unwrap_or(0.0) + 1.0;
        counts.insert(recipient, next);
        if let Some(id) = delivery.get("id").and_then(Value::as_str) {
            positions.insert(id.to_string(), next);
        }
    }
    positions
}

fn execution_ids_from_messages<'a>(messages: impl Iterator<Item = &'a Value>) -> HashSet<String> {
    let mut ids = HashSet::new();
    for message in messages {
        if (message
            .get("channelId")
            .is_some_and(|value| js_truthy(Some(value)))
            || message
                .get("messaging")
                .is_some_and(|value| js_truthy(Some(value)))
            || message
                .get("taskId")
                .is_some_and(|value| js_truthy(Some(value)))
            || message
                .get("welcome")
                .is_some_and(|value| js_truthy(Some(value))))
            && let Some(id) = message.get("id").and_then(Value::as_str)
        {
            ids.insert(id.to_string());
        }
    }
    ids
}

fn queue_snapshot(
    state: &Value,
    agent_id: &str,
    deliveries: &[&Value],
    execution_ids: &HashSet<String>,
) -> (Value, Vec<Value>) {
    let positions = queued_positions_for_agent(deliveries, agent_id);
    let welcome = deliveries.iter().any(|delivery| {
        matches!(
            delivery.get("status").and_then(Value::as_str),
            Some("queued") | Some("starting") | Some("running")
        ) && delivery
            .get("messageId")
            .and_then(Value::as_str)
            .and_then(|message_id| message_by_id(state, message_id))
            .and_then(|message| message.get("welcome"))
            == Some(&Value::Bool(true))
    });
    let mut rows: Vec<&Value> = deliveries
        .iter()
        .copied()
        .filter(|delivery| !execution_ids.contains(text_of(delivery, "messageId")))
        .collect();
    rows.sort_by(|left, right| compare_queue(left, right));
    let mut listed = Vec::new();
    let mut missing = Vec::new();
    for delivery in rows {
        let message_id = text_of(delivery, "messageId");
        match message_by_id(state, message_id) {
            Some(message) => listed.push(public_delivery(delivery, &positions, message)),
            None => missing.push(json!({
                "deliveryId": delivery.get("id").cloned().unwrap_or(Value::Null),
                "messageId": delivery.get("messageId").cloned().unwrap_or(Value::Null),
            })),
        }
    }
    let mut snapshot = Map::new();
    snapshot.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    if welcome {
        snapshot.insert("welcome".to_string(), Value::Bool(true));
    }
    snapshot.insert("deliveries".to_string(), Value::Array(listed));
    (Value::Object(snapshot), missing)
}

fn op_queue_list(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let deliveries = deliveries_for_agent(state, agent_id);
    let execution_ids = execution_ids_from_messages(state_messages(state).iter());
    let (snapshot, missing) = queue_snapshot(state, agent_id, &deliveries, &execution_ids);
    Ok(json!({ "snapshot": snapshot, "missing": missing }))
}

fn failed_turns_map(input: &Map<String, Value>) -> Result<HashMap<String, String>, String> {
    let mut map = HashMap::new();
    for entry in array_field(input, "failedTurns")? {
        let pair = entry.as_array().ok_or_else(invalid)?;
        let agent = pair.first().and_then(Value::as_str).ok_or_else(invalid)?;
        let turn = pair.get(1).and_then(Value::as_str).ok_or_else(invalid)?;
        map.insert(agent.to_string(), turn.to_string());
    }
    Ok(map)
}

fn op_queue_active_list(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_ids = string_array(input, "agentIds")?;
    let failed_turns = failed_turns_map(input)?;
    let mut targets = Vec::new();
    let mut seen = HashSet::new();
    for agent in agent_ids {
        if seen.insert(agent.clone()) {
            targets.push(agent);
        }
    }
    let execution_ids = execution_ids_from_messages(state_messages(state).iter());
    let mut snapshots = Vec::new();
    let mut missing = Vec::new();
    for agent_id in &targets {
        let mut deliveries = open_deliveries_of(state, agent_id);
        for delivery in state_deliveries(state) {
            if delivery.get("status").and_then(Value::as_str) != Some("failed") {
                continue;
            }
            let recipient = text_of(delivery, "recipientAgentId");
            if recipient != agent_id {
                continue;
            }
            let Some(turn) = failed_turns.get(recipient) else {
                continue;
            };
            if delivery.get("turnId").and_then(Value::as_str) == Some(turn.as_str()) {
                deliveries.push(delivery);
            }
        }
        let (snapshot, mut agent_missing) =
            queue_snapshot(state, agent_id, &deliveries, &execution_ids);
        snapshots.push(snapshot);
        missing.append(&mut agent_missing);
    }
    Ok(json!({ "snapshots": snapshots, "missing": missing }))
}

fn op_queue_routine_list(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let deliveries = deliveries_for_agent(state, agent_id);
    let selected: Vec<&Value> = deliveries
        .iter()
        .copied()
        .filter(|delivery| {
            message_by_id(state, text_of(delivery, "messageId")).is_some_and(|message| {
                message
                    .get("taskId")
                    .is_some_and(|value| js_truthy(Some(value)))
                    && sender_kind(message) == "routine"
            })
        })
        .collect();
    if selected.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    let positions = queued_positions_for_agent(&deliveries, agent_id);
    let out: Vec<Value> = selected
        .into_iter()
        .filter_map(|delivery| {
            let message = message_by_id(state, text_of(delivery, "messageId"))?;
            Some(public_delivery(delivery, &positions, message))
        })
        .collect();
    Ok(Value::Array(out))
}

fn op_task_work_view(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let deliveries = deliveries_for_agent(state, agent_id);
    let mut queued: Vec<&Value> = Vec::new();
    let mut active: Vec<&Value> = Vec::new();
    for delivery in &deliveries {
        match delivery.get("status").and_then(Value::as_str) {
            Some("queued") => {
                if !waits_plan(delivery) {
                    queued.push(delivery);
                }
            }
            Some("starting") | Some("running") => active.push(delivery),
            _ => {}
        }
    }
    queued.sort_by(|left, right| compare_queue(left, right));
    let message_task_id = |delivery: &Value| -> Option<String> {
        message_by_id(state, text_of(delivery, "messageId"))
            .and_then(|message| message.get("taskId"))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let mut groups: Vec<(String, bool, Vec<Value>, Vec<Value>)> = Vec::new();
    let group_index =
        |groups: &mut Vec<(String, bool, Vec<Value>, Vec<Value>)>, task_id: &str| -> usize {
            match groups.iter().position(|(known, _, _, _)| known == task_id) {
                Some(index) => index,
                None => {
                    groups.push((task_id.to_string(), false, Vec::new(), Vec::new()));
                    groups.len() - 1
                }
            }
        };
    for delivery in &active {
        let task_id = message_task_id(delivery).unwrap_or_default();
        if !task_id.is_empty() {
            let index = group_index(&mut groups, &task_id);
            groups[index].1 = true;
        }
    }
    let mut queued_by_task: Vec<(String, Vec<&Value>)> = Vec::new();
    for delivery in &queued {
        let Some(task_id) = message_task_id(delivery) else {
            continue;
        };
        match queued_by_task
            .iter_mut()
            .find(|(known, _)| *known == task_id)
        {
            Some((_, items)) => items.push(delivery),
            None => queued_by_task.push((task_id, vec![delivery])),
        }
    }
    for (task_id, items) in &queued_by_task {
        let index = group_index(&mut groups, task_id);
        for (position, delivery) in items.iter().enumerate() {
            let message = message_by_id(state, text_of(delivery, "messageId"));
            let text = message
                .and_then(|message| message.get("text"))
                .filter(|value| !value.is_null())
                .cloned()
                .unwrap_or(Value::String(String::new()));
            let created_at = message
                .and_then(|message| message.get("createdAt"))
                .filter(|value| !value.is_null())
                .cloned()
                .unwrap_or(Value::String(String::new()));
            let mut queued_message = Map::new();
            queued_message.insert(
                "deliveryId".to_string(),
                delivery
                    .get("id")
                    .cloned()
                    .unwrap_or(Value::String(String::new())),
            );
            queued_message.insert("text".to_string(), text);
            queued_message.insert("createdAt".to_string(), created_at);
            groups[index].2.push(Value::Object(queued_message));
            groups[index].3.push(json!([
                delivery.get("id").cloned().unwrap_or(Value::Null),
                position + 1,
            ]));
        }
    }
    let mut rendered = Vec::new();
    for (task_id, active_flag, queued_messages, queue) in groups {
        let mut positions = HashMap::new();
        for entry in &queue {
            if let Some(pair) = entry.as_array()
                && let (Some(id), Some(position)) = (
                    pair.first().and_then(Value::as_str),
                    pair.get(1).and_then(Value::as_f64),
                )
            {
                positions.insert(id.to_string(), position);
            }
        }
        let mut queue_rows = Vec::new();
        for entry in &queue {
            let delivery_id = entry
                .as_array()
                .and_then(|pair| pair.first())
                .and_then(Value::as_str)
                .unwrap_or("");
            let Some(delivery) = deliveries
                .iter()
                .find(|delivery| text_of(delivery, "id") == delivery_id)
            else {
                continue;
            };
            let Some(message) = message_by_id(state, text_of(delivery, "messageId")) else {
                continue;
            };
            queue_rows.push(public_delivery(delivery, &positions, message));
        }
        let mut item = Map::new();
        item.insert("taskId".to_string(), Value::String(task_id));
        item.insert("active".to_string(), Value::Bool(active_flag));
        item.insert("queuedMessages".to_string(), Value::Array(queued_messages));
        item.insert("queue".to_string(), Value::Array(queue_rows));
        rendered.push(Value::Object(item));
    }
    Ok(Value::Array(rendered))
}

fn op_awaits_teammate(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = input.get("taskId").and_then(Value::as_str);
    let provider = provider_flags(input);
    let awaited_requests = awaited_thread_requests(state, &provider);
    let holders = request_holders_map(state);
    let turn_ids: Option<HashSet<String>> =
        input.get("turnIds").and_then(Value::as_array).map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });
    let turns = source_turns(state);
    let waits = state_deliveries(state).iter().any(|delivery| {
        awaits_teammate_delivery_ctx(
            state,
            agent_id,
            task_id,
            delivery,
            &holders,
            &awaited_requests,
            &provider,
        ) && match &turn_ids {
            None => true,
            Some(ids) => {
                let turn = turns
                    .get(text_of(delivery, "messageId"))
                    .and_then(|entry| entry.as_deref())
                    .unwrap_or("");
                ids.contains(turn)
            }
        }
    });
    Ok(Value::Bool(waits))
}

fn awaits_teammate_delivery_ctx(
    state: &Value,
    agent_id: &str,
    task_id: Option<&str>,
    delivery: &Value,
    holders: &HashMap<String, Vec<String>>,
    awaited_requests: &[Value],
    provider: &ProviderFlags,
) -> bool {
    let held = text_of(delivery, "status") == "completed";
    if (!held && !is_active_delivery(delivery)) || text_of(delivery, "recipientAgentId") == agent_id
    {
        return false;
    }
    let Some(request) = message_by_id(state, text_of(delivery, "messageId")) else {
        return false;
    };
    if sender_kind(request) != "agent" || sender_agent_id(request) != Some(agent_id) {
        return false;
    }
    if request.get("expectsReply") == Some(&Value::Bool(false)) {
        return false;
    }
    let request_task = request.get("senderTaskId").and_then(Value::as_str);
    if request_task != task_id {
        return false;
    }
    if !held {
        return true;
    }
    let request_id = text_of(request, "id");
    held_by_task_ctx(
        state,
        holders,
        awaited_requests,
        provider,
        text_of(delivery, "recipientAgentId"),
        request_id,
        &HashSet::new(),
    )
}

fn op_teammate_still_works(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = input.get("taskId").and_then(Value::as_str);
    let provider = provider_flags(input);
    let awaited_requests = awaited_thread_requests(state, &provider);
    let holders = request_holders_map(state);
    let works = state_deliveries(state).iter().any(|delivery| {
        text_of(delivery, "status") != "queued"
            && awaits_teammate_delivery_ctx(
                state,
                agent_id,
                task_id,
                delivery,
                &holders,
                &awaited_requests,
                &provider,
            )
            && !has_reply_from(
                state,
                text_of(delivery, "recipientAgentId"),
                text_of(delivery, "messageId"),
            )
    });
    Ok(Value::Bool(works))
}

fn op_unfinished_task_deliveries(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let mut out = Vec::new();
    for delivery in open_deliveries(state) {
        let Some(message) = message_by_id(state, text_of(delivery, "messageId")) else {
            continue;
        };
        let Some(task_id) = message
            .get("taskId")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
        else {
            continue;
        };
        out.push(json!({
            "agentId": delivery.get("recipientAgentId").cloned().unwrap_or(Value::Null),
            "deliveryId": delivery.get("id").cloned().unwrap_or(Value::Null),
            "taskId": task_id,
            "queued": text_of(delivery, "status") == "queued",
        }));
    }
    Ok(Value::Array(out))
}

fn op_sender_agent_ids_for_recipient(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let mut agents = Vec::new();
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for delivery in deliveries_for_agent(state, agent_id) {
        let message_id = text_of(delivery, "messageId");
        let Some(message) = message_by_id(state, message_id) else {
            missing.push(json!({
                "deliveryId": delivery.get("id").cloned().unwrap_or(Value::Null),
                "messageId": delivery.get("messageId").cloned().unwrap_or(Value::Null),
            }));
            continue;
        };
        if sender_kind(message) == "agent"
            && let Some(sender) = sender_agent_id(message)
            && seen.insert(sender.to_string())
        {
            agents.push(Value::String(sender.to_string()));
        }
    }
    Ok(json!({ "agents": agents, "missing": missing }))
}

fn op_return_task_answers_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    let mut ids = Vec::new();
    let mut patched = Vec::new();
    let mut seen = HashSet::new();
    for delivery in queued_for(state, agent_id) {
        let message_id = text_of(delivery, "messageId");
        let Some(message) = message_by_id(state, message_id) else {
            return outcome_result(Err(format!("Mailbox message is missing: {message_id}")));
        };
        let sender_agent = sender_agent_id(message).unwrap_or("");
        let reply_not_null = message.get("replyToMessageId") != Some(&Value::Null);
        let matches = message.get("taskId").and_then(Value::as_str) == Some(task_id)
            && sender_kind(message) == "agent"
            && (sender_agent != agent_id || reply_not_null);
        if matches {
            let id = text_of(message, "id").to_string();
            if seen.insert(id.clone()) {
                let mut answer = message.as_object().cloned().unwrap_or_default();
                answer.remove("taskId");
                ids.push(Value::String(id));
                patched.push(Value::Object(answer));
            }
        }
    }
    outcome_result(Ok(json!({ "ids": ids, "messages": patched })))
}

fn op_move_to_task_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let delivery_id = text_field(input, "deliveryId")?;
    let task_id = text_field(input, "taskId")?;
    let queue_updating = flag(input, "queueUpdating");
    let delivery = delivery_by_id(state, delivery_id)
        .filter(|delivery| text_of(delivery, "recipientAgentId") == agent_id);
    let Some(delivery) = delivery else {
        return Ok(
            json!({ "error": "error.backend.queuedMessageUnavailable", "message": Value::Null }),
        );
    };
    if text_of(delivery, "status") != "queued"
        || js_truthy(delivery.get("editId"))
        || queue_updating
    {
        return Ok(
            json!({ "error": "error.backend.queuedMessageUnavailable", "message": Value::Null }),
        );
    }
    let message_id = text_of(delivery, "messageId");
    let Some(message) = message_by_id(state, message_id) else {
        return Ok(json!({
            "error": format!("Mailbox message is missing: {message_id}"),
            "message": Value::Null,
        }));
    };
    let deliveries = deliveries_of_message(state, message_id);
    if sender_kind(message) != "user"
        || message
            .get("channelId")
            .is_some_and(|value| js_truthy(Some(value)))
        || message
            .get("messaging")
            .is_some_and(|value| js_truthy(Some(value)))
        || message
            .get("taskId")
            .is_some_and(|value| js_truthy(Some(value)))
        || deliveries.len() != 1
    {
        return Ok(json!({ "error": "error.backend.threadMoveRefused", "message": Value::Null }));
    }
    let mut updated = message.as_object().cloned().unwrap_or_default();
    updated.insert("taskId".to_string(), Value::String(task_id.to_string()));
    Ok(json!({ "error": null, "message": Value::Object(updated) }))
}

fn op_reorder_queue_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let delivery_ids = string_array(input, "deliveryIds")?;
    let deliveries: Vec<&Value> = state_deliveries(state)
        .iter()
        .filter(|delivery| {
            text_of(delivery, "recipientAgentId") == agent_id
                && text_of(delivery, "status") == "queued"
        })
        .collect();
    let is_held = |delivery: &&Value| js_truthy(delivery.get("editId")) || waits_plan(delivery);
    let mut held_ids = HashSet::new();
    for delivery in &deliveries {
        if is_held(delivery)
            && let Some(id) = delivery.get("id").and_then(Value::as_str)
        {
            held_ids.insert(id.to_string());
        }
    }
    let requested: Vec<String> = delivery_ids
        .iter()
        .filter(|id| !held_ids.contains(*id))
        .cloned()
        .collect();
    let queued: Vec<&&Value> = deliveries
        .iter()
        .filter(|delivery| !is_held(delivery))
        .collect();
    let expected: HashSet<String> = queued
        .iter()
        .filter_map(|delivery| delivery.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let requested_unique: HashSet<&str> = requested.iter().map(String::as_str).collect();
    if requested.len() != queued.len()
        || requested_unique.len() != requested.len()
        || requested.iter().any(|id| !expected.contains(id))
    {
        return Ok(json!({ "error": "error.backend.queueOrderStale", "orders": [] }));
    }
    let mut sorted: Vec<&Value> = deliveries.clone();
    sorted.sort_by(|left, right| compare_queue(left, right));
    let mut next_visible = 0usize;
    let mut ordered_ids: Vec<String> = Vec::new();
    for delivery in &sorted {
        if is_held(delivery) {
            ordered_ids.push(
                delivery
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
        } else {
            ordered_ids.push(requested.get(next_visible).cloned().unwrap_or_default());
            next_visible += 1;
        }
    }
    let mut orders_by_id: HashMap<String, usize> = HashMap::new();
    for (index, id) in ordered_ids.iter().enumerate() {
        orders_by_id.insert(id.clone(), index);
    }
    let mut orders = Vec::new();
    for delivery in &deliveries {
        let id = delivery.get("id").and_then(Value::as_str).unwrap_or("");
        match orders_by_id.get(id) {
            Some(index) => orders.push(json!(*index)),
            None => orders.push(delivery.get("queueOrder").cloned().unwrap_or(json!(0))),
        }
    }
    Ok(json!({ "error": null, "orders": orders }))
}

fn op_mark_continuation_recaps_sent(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let lanes = lane_flags(input);
    let mut steps: HashMap<String, String> = HashMap::new();
    for entry in array_field(input, "sentWorkSteps")? {
        let pair = entry.as_array().ok_or_else(invalid)?;
        let turn = pair.first().and_then(Value::as_str).ok_or_else(invalid)?;
        let work = pair.get(1).and_then(Value::as_str).ok_or_else(invalid)?;
        steps.insert(turn.to_string(), work.to_string());
    }
    let lane_value = input.get("lane");
    let lane = lane_value.and_then(Value::as_str);
    let lane_present = lane_value.is_some_and(|value| !value.is_null());
    let mut updates = Vec::new();
    for delivery in queued_for(state, agent_id) {
        let Some(continuation) = delivery
            .get("resumeAfterUsageLimit")
            .filter(|value| js_truthy(Some(value)))
        else {
            continue;
        };
        if js_truthy(continuation.get("recapSent")) {
            continue;
        }
        let turn = continuation
            .get("turnId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let work = continuation.get("workSteps").and_then(Value::as_str);
        if steps.get(turn).map(String::as_str) != work {
            continue;
        }
        let delivery_lane_value = delivery_lane(delivery, state, lanes);
        let matches_lane = if lane_present {
            delivery_lane_value.as_deref() == lane
        } else {
            delivery_lane_value.is_none()
        };
        if !matches_lane {
            continue;
        }
        let mut updated = continuation.as_object().cloned().unwrap_or_default();
        updated.insert("recapSent".to_string(), Value::Bool(true));
        updates.push(json!({
            "id": delivery.get("id").cloned().unwrap_or(Value::Null),
            "continuation": Value::Object(updated),
        }));
    }
    Ok(Value::Array(updates))
}

fn op_settle_plan_continuations(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let lanes = lane_flags(input);
    let has_task = input.get("taskId").is_some();
    let task_id = input.get("taskId").and_then(Value::as_str);
    let mut updates = Vec::new();
    for delivery in state_deliveries(state) {
        if text_of(delivery, "recipientAgentId") != agent_id || !waits_plan(delivery) {
            continue;
        }
        if has_task && delivery_lane(delivery, state, lanes).as_deref() != task_id {
            continue;
        }
        let turn_ids = delivery
            .get("planContinuation")
            .and_then(|value| value.get("turnIds"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let last_turn = turn_ids.last().cloned().unwrap_or(Value::Null);
        updates.push(json!({
            "id": delivery.get("id").cloned().unwrap_or(Value::Null),
            "patch": {
                "status": "completed",
                "turnId": last_turn,
                "error": Value::Null,
                "planContinuation": { "turnIds": turn_ids },
            },
        }));
    }
    Ok(Value::Array(updates))
}

fn op_has_unfinished_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    Ok(Value::Bool(!open_deliveries_of(state, agent_id).is_empty()))
}

fn op_has_unfinished_delivery_outside_tasks(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let include_channels = flag(input, "includeChannels");
    let include_messaging = input.get("includeMessaging") != Some(&Value::Bool(false));
    let except_queued = string_array(input, "exceptQueued")?;
    let lanes = lane_flags(input);
    let result = open_deliveries_of(state, agent_id)
        .into_iter()
        .any(|delivery| {
            if text_of(delivery, "status") == "queued"
                && except_queued.iter().any(|id| id == text_of(delivery, "id"))
            {
                return false;
            }
            let lane = delivery_lane(delivery, state, lanes);
            lane.is_none()
                || (include_messaging && lane.as_deref() == Some("\u{1}messaging"))
                || (include_channels
                    && lane
                        .as_deref()
                        .is_some_and(|lane| channel_lane_id(lane).is_some()))
        });
    Ok(Value::Bool(result))
}

fn op_has_queued_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    Ok(Value::Bool(
        open_deliveries_of(state, agent_id)
            .into_iter()
            .any(|delivery| text_of(delivery, "status") == "queued"),
    ))
}

fn op_has_started_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    Ok(Value::Bool(
        open_deliveries_of(state, agent_id)
            .into_iter()
            .any(|delivery| matches!(text_of(delivery, "status"), "starting" | "running")),
    ))
}

fn op_unresolved_agent_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for delivery in open_deliveries(state) {
        if matches!(text_of(delivery, "status"), "starting" | "running") {
            let agent = text_of(delivery, "recipientAgentId").to_string();
            if seen.insert(agent.clone()) {
                out.push(Value::String(agent));
            }
        }
    }
    Ok(Value::Array(out))
}

fn op_unresolved_deliveries(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let deliveries: Vec<&Value> = open_deliveries(state)
        .into_iter()
        .filter(|delivery| matches!(text_of(delivery, "status"), "starting" | "running"))
        .collect();
    outcome_result(contexts_for(state, deliveries))
}

fn op_queued_delivery_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let ids = queued_for(state, agent_id)
        .into_iter()
        .filter_map(|delivery| {
            delivery
                .get("id")
                .and_then(Value::as_str)
                .map(|id| Value::String(id.to_string()))
        })
        .collect();
    Ok(Value::Array(ids))
}

fn op_reaction_apply(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?;
    let message_id = text_field(input, "messageId")?;
    let actor = input.get("actor").cloned().unwrap_or(Value::Null);
    let emoji = input.get("emoji").cloned().unwrap_or(Value::Null);
    let mut reactions = array_field(input, "reactions")?.clone();
    let index = reactions.iter().position(|reaction| {
        text_of(reaction, "agentId") == agent_id
            && text_of(reaction, "messageId") == message_id
            && reaction
                .get("actor")
                .is_some_and(|candidate| reaction_actors_equal(candidate, &actor))
    });
    if emoji.is_null() {
        match index {
            Some(index) => {
                reactions.remove(index);
            }
            None => return Ok(json!({ "changed": false, "reactions": reactions })),
        }
    } else {
        let mut entry = Map::new();
        entry.insert("agentId".to_string(), Value::String(agent_id.to_string()));
        entry.insert(
            "messageId".to_string(),
            Value::String(message_id.to_string()),
        );
        entry.insert("emoji".to_string(), emoji);
        entry.insert("actor".to_string(), actor);
        entry.insert(
            "updatedAt".to_string(),
            input.get("updatedAt").cloned().unwrap_or(Value::Null),
        );
        match index {
            Some(index) => reactions[index] = Value::Object(entry),
            None => reactions.push(Value::Object(entry)),
        }
    }
    Ok(json!({ "changed": true, "reactions": reactions }))
}

fn op_list_stored_files(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let dates = array_field(input, "messageDates")?;
    let mut first_recipient: HashMap<String, String> = HashMap::new();
    for delivery in state_deliveries(state) {
        let message_id = text_of(delivery, "messageId").to_string();
        let recipient = text_of(delivery, "recipientAgentId").to_string();
        first_recipient.entry(message_id).or_insert(recipient);
    }
    let mut files = Vec::new();
    for (index, message) in state_messages(state).iter().enumerate() {
        let message_id = text_of(message, "id");
        let sender_is_agent = sender_kind(message) == "agent";
        let agent_id = if sender_is_agent {
            sender_agent_id(message).map(str::to_string)
        } else {
            first_recipient.get(message_id).cloned()
        };
        let created_at = dates.get(index).and_then(Value::as_f64).unwrap_or(0.0);
        let mut message_files: Vec<&Value> = message
            .get("attachments")
            .and_then(Value::as_array)
            .map(|items| items.iter().collect())
            .unwrap_or_default();
        if let Some(voice) = message
            .get("voiceRecording")
            .filter(|value| js_truthy(Some(value)))
        {
            message_files.push(voice);
        }
        for attachment in message_files {
            if attachment
                .get("deletedAt")
                .is_some_and(|value| js_truthy(Some(value)))
            {
                continue;
            }
            files.push(json!({
                "attachment": attachment_summary(attachment),
                "path": attachment.get("path").cloned().unwrap_or(Value::String(String::new())),
                "source": "attachment",
                "messageId": message_id,
                "agentId": agent_id.clone().map_or(Value::Null, Value::String),
                "createdAt": created_at,
            }));
        }
    }
    for attachment in state_generated(state) {
        if attachment
            .get("deletedAt")
            .is_some_and(|value| js_truthy(Some(value)))
        {
            continue;
        }
        files.push(json!({
            "attachment": attachment_summary(attachment),
            "path": attachment.get("path").cloned().unwrap_or(Value::String(String::new())),
            "source": "generated",
            "messageId": Value::Null,
            "agentId": attachment.get("ownerAgentId").and_then(Value::as_str).map_or(Value::Null, |value| Value::String(value.to_string())),
            "createdAt": Value::Null,
        }));
    }
    Ok(Value::Array(files))
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn validation_failure(error: &str) -> Value {
    json!({ "error": error, "draftGoneId": null, "data": null })
}

fn draft_gone_failure(id: &str) -> Value {
    json!({ "error": null, "draftGoneId": id, "data": null })
}

fn op_enqueue_validate(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_input = input
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let drafts = state
        .get("drafts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let raw_recipients = message_input
        .get("recipientAgentIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut recipients: Vec<String> = Vec::new();
    let mut seen_recipients: HashSet<String> = HashSet::new();
    for item in raw_recipients {
        let text = item.as_str().unwrap_or("").to_string();
        if seen_recipients.insert(text.clone()) {
            recipients.push(text);
        }
    }
    if recipients.is_empty() {
        return Ok(validation_failure("At least one recipient is required."));
    }
    if message_input.get("taskId").is_some() && recipients.len() != 1 {
        return Ok(validation_failure("A task message has one recipient."));
    }
    if recipients.len() > 32 {
        return Ok(validation_failure(
            "A message can have at most 32 recipients.",
        ));
    }
    if recipients
        .iter()
        .any(|id| id.is_empty() || utf16_len(id) > 128)
    {
        return Ok(validation_failure("A message recipient is invalid."));
    }
    if message_input.get("idempotencyKey").is_some() {
        let key = message_input
            .get("idempotencyKey")
            .and_then(Value::as_str)
            .unwrap_or("");
        if utf16_len(key) > 128 {
            return Ok(validation_failure("The idempotency key is too long."));
        }
    }
    let raw_text = message_input
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("");
    let text = js_trim(raw_text).to_string();
    if utf16_len(&text) > 100_000 {
        return Ok(validation_failure("Message is too long."));
    }
    let draft_ids = message_input
        .get("draftIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut draft_indices: Vec<usize> = Vec::new();
    let mut selected_ids: HashSet<String> = HashSet::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(draft_gone_failure(id));
        };
        if js_truthy(drafts[index].get("ownerEditId")) {
            return Ok(validation_failure("An attachment belongs to a queue edit."));
        }
        draft_indices.push(index);
        selected_ids.insert(id.to_string());
    }
    if draft_ids.len() != selected_ids.len() {
        return Ok(validation_failure("Duplicate attachment draft."));
    }
    let mut voice_index: Option<usize> = None;
    if let Some(voice_value) = message_input.get("voiceRecordingDraftId") {
        let voice_id = voice_value.as_str().unwrap_or("");
        voice_index = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(voice_id));
        let sender_kind = message_input
            .get("sender")
            .and_then(|sender| sender.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let valid = match voice_index {
            Some(index) => {
                let draft = &drafts[index];
                let mime = draft.get("mimeType").and_then(Value::as_str).unwrap_or("");
                !js_truthy(draft.get("ownerEditId"))
                    && sender_kind == "user"
                    && !draft_indices.contains(&index)
                    && mime.starts_with("audio/")
            }
            None => false,
        };
        if !valid {
            return Ok(validation_failure("Invalid voice recording draft."));
        }
    }
    let mut source_paths: Vec<Value> = Vec::new();
    for index in &draft_indices {
        if let Some(path) = drafts.get(*index).and_then(|draft| draft.get("path")) {
            source_paths.push(path.clone());
        }
    }
    if let Some(extra) = message_input.get("sourcePaths").and_then(Value::as_array) {
        for path in extra {
            source_paths.push(path.clone());
        }
    }
    if text.is_empty() && source_paths.is_empty() {
        return Ok(validation_failure("Message cannot be empty."));
    }
    if source_paths.len() > 10 {
        return Ok(validation_failure("Attach at most 10 files."));
    }
    Ok(json!({
        "error": null,
        "draftGoneId": null,
        "data": {
            "recipients": recipients,
            "text": text,
            "draftIndices": draft_indices,
            "voiceDraftIndex": voice_index,
            "sourcePaths": source_paths,
        },
    }))
}

fn op_channel_attachments_validate(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_input = input
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let drafts = state
        .get("drafts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let draft_ids = message_input
        .get("draftIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut unique_ids: HashSet<String> = HashSet::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("").to_string();
        if !unique_ids.insert(id) {
            return Ok(validation_failure("Duplicate attachment drafts."));
        }
    }
    let mut draft_indices: Vec<usize> = Vec::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(draft_gone_failure(id));
        };
        if js_truthy(drafts[index].get("ownerEditId")) {
            return Ok(validation_failure("An attachment belongs to a queue edit."));
        }
        draft_indices.push(index);
    }
    let mut source_paths: Vec<Value> = Vec::new();
    for index in &draft_indices {
        if let Some(path) = drafts.get(*index).and_then(|draft| draft.get("path")) {
            source_paths.push(path.clone());
        }
    }
    if let Some(extra) = message_input.get("sourcePaths").and_then(Value::as_array) {
        for path in extra {
            source_paths.push(path.clone());
        }
    }
    if source_paths.len() > 10 {
        return Ok(validation_failure("Attach at most 10 files."));
    }
    Ok(json!({
        "error": null,
        "draftGoneId": null,
        "data": {
            "draftIndices": draft_indices,
            "sourcePaths": source_paths,
        },
    }))
}

fn op_queued_edit_validate(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let delivery_id = text_field(input, "deliveryId")?;
    let drafts = state
        .get("drafts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let delivery = delivery_by_id(state, delivery_id)
        .filter(|delivery| text_of(delivery, "recipientAgentId") == agent_id);
    let Some(delivery) = delivery else {
        return Ok(validation_failure("Queued message was not found."));
    };
    if text_of(delivery, "status") != "queued" {
        return Ok(validation_failure("Only queued messages can be edited."));
    }
    let delivery_edit = delivery.get("editId").and_then(Value::as_str);
    let edit_id = input.get("editId").and_then(Value::as_str);
    if delivery_edit != edit_id {
        return Ok(validation_failure(
            "This message is being edited on another device.",
        ));
    }
    let message_id = text_of(delivery, "messageId");
    let Some(message) = message_by_id(state, message_id) else {
        return Ok(validation_failure(&format!(
            "Mailbox message is missing: {message_id}"
        )));
    };
    if delivery_edit.is_some() && delivery_edit != edit_id {
        return Ok(validation_failure(
            "This message is being edited on another device.",
        ));
    }
    let keep_ids = input
        .get("keepAttachmentIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let keep_set: HashSet<String> = keep_ids
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    if keep_set.len() != keep_ids.len() {
        return Ok(validation_failure("Duplicate attachments."));
    }
    let message_attachments = message
        .get("attachments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if keep_ids.iter().filter_map(Value::as_str).any(|id| {
        !message_attachments
            .iter()
            .any(|attachment| attachment.get("id").and_then(Value::as_str) == Some(id))
    }) {
        return Ok(validation_failure(
            "An attachment does not belong to the queued message.",
        ));
    }
    let draft_ids = input
        .get("attachmentDraftIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut unique_ids: HashSet<String> = HashSet::new();
    for item in &draft_ids {
        if !unique_ids.insert(item.as_str().unwrap_or("").to_string()) {
            return Ok(validation_failure("Duplicate attachment drafts."));
        }
    }
    let mut draft_indices: Vec<usize> = Vec::new();
    let mut draft_paths: Vec<Value> = Vec::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(draft_gone_failure(id));
        };
        let draft = &drafts[index];
        if let Some(owner) = draft
            .get("ownerEditId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            && edit_id != Some(owner)
        {
            return Ok(validation_failure("An attachment belongs to another edit."));
        }
        draft_indices.push(index);
        draft_paths.push(draft.get("path").cloned().unwrap_or(Value::Null));
    }
    if keep_ids.len() + draft_indices.len() > 10 {
        return Ok(validation_failure("Attach at most 10 files."));
    }
    let raw_text = input.get("text").and_then(Value::as_str).unwrap_or("");
    let normalized = js_trim(raw_text).to_string();
    if normalized.is_empty() && keep_ids.is_empty() && draft_indices.is_empty() {
        return Ok(validation_failure("Message cannot be empty."));
    }
    let old_paths: Vec<Value> = message_attachments
        .iter()
        .filter(|attachment| {
            !attachment
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| keep_set.contains(id))
        })
        .map(|attachment| attachment.get("path").cloned().unwrap_or(Value::Null))
        .collect();
    Ok(json!({
        "error": null,
        "draftGoneId": null,
        "data": {
            "normalizedText": normalized,
            "draftIndices": draft_indices,
            "oldAttachmentPaths": old_paths,
            "draftAttachmentPaths": draft_paths,
        },
    }))
}

fn op_retain_queue_edit_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let delivery_id = text_field(input, "deliveryId")?;
    let edit_id = text_field(input, "editId")?;
    if flag(input, "queueUpdating") {
        return Ok(json!({ "error": "beingSaved", "draftGoneId": null, "draftIndices": [] }));
    }
    let delivery = delivery_by_id(state, delivery_id)
        .filter(|delivery| text_of(delivery, "recipientAgentId") == agent_id);
    let status = delivery.map(|delivery| text_of(delivery, "status"));
    let delivery_edit = delivery
        .and_then(|delivery| delivery.get("editId"))
        .and_then(Value::as_str);
    if status != Some("queued") || delivery_edit != Some(edit_id) {
        return Ok(json!({ "error": "editUnavailable", "draftGoneId": null, "draftIndices": [] }));
    }
    let draft_ids = input
        .get("draftIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let unique: HashSet<&str> = draft_ids.iter().filter_map(Value::as_str).collect();
    if draft_ids.len() > 10 || unique.len() != draft_ids.len() {
        return Ok(json!({ "error": "countInvalid", "draftGoneId": null, "draftIndices": [] }));
    }
    let drafts = state
        .get("drafts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut indices: Vec<usize> = Vec::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(draft_gone_failure(id));
        };
        let draft = &drafts[index];
        if let Some(owner) = draft
            .get("ownerEditId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            && owner != edit_id
        {
            return Ok(validation_failure("An attachment belongs to another edit."));
        }
        indices.push(index);
    }
    Ok(json!({ "error": null, "draftGoneId": null, "draftIndices": indices }))
}

const MB_SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn mb_sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_length = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in message.chunks(64) {
        let mut schedule = [0u32; 64];
        for (index, slot) in schedule.iter_mut().take(16).enumerate() {
            let offset = index * 4;
            *slot = u32::from_be_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(MB_SHA256_K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut hex = String::with_capacity(64);
    for word in state {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

fn mb_routine_name_in_limit(name: &str, limit: usize) -> String {
    if name.len() <= limit {
        return name.to_string();
    }
    let mut units = 0;
    for (offset, character) in name.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return name[..offset].to_string();
        }
    }
    name.to_string()
}

fn mb_rewrite_attachments(text: &str, attachments_by_draft: &HashMap<String, Value>) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut cursor = 0usize;
    let mut search = 0usize;
    while let Some(relative) = text[search..].find("@[") {
        let start = search + relative;
        if start < cursor {
            search = start + 1;
            continue;
        }
        let group_start = start + 2;
        let mut group_end = None;
        for (offset, character) in text[group_start..].char_indices() {
            if character == ']' || character == '\r' || character == '\n' {
                group_end = Some((group_start + offset, character));
                break;
            }
        }
        let Some((name_end, terminator)) = group_end else {
            search = start + 1;
            continue;
        };
        let name = &text[group_start..name_end];
        if name.is_empty() || terminator != ']' || !text[name_end..].starts_with("](attachment:") {
            search = start + 1;
            continue;
        }
        let id_start = name_end + "](attachment:".len();
        let mut id_end = None;
        for (offset, character) in text[id_start..].char_indices() {
            if character == ')' || character == '\r' || character == '\n' {
                id_end = Some((id_start + offset, character));
                break;
            }
        }
        let Some((id_end, terminator)) = id_end else {
            search = start + 1;
            continue;
        };
        let id = &text[id_start..id_end];
        if id.is_empty() || terminator != ')' {
            search = start + 1;
            continue;
        }
        let end = id_end + 1;
        out.push_str(&text[cursor..start]);
        match attachments_by_draft.get(id) {
            Some(attachment) if attachment.is_object() => {
                let safe_name: String = name
                    .chars()
                    .map(|ch| {
                        if ch == ']' || ch == '\r' || ch == '\n' {
                            ' '
                        } else {
                            ch
                        }
                    })
                    .collect();
                let safe_name = js_trim(&safe_name);
                let safe_name = if safe_name.is_empty() {
                    "file"
                } else {
                    safe_name
                };
                let safe_id: String = id
                    .chars()
                    .filter(|ch| *ch != ')' && *ch != '\r' && *ch != '\n')
                    .collect();
                let safe_id = js_trim(&safe_id);
                let resolved_id = attachment
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or(safe_id);
                let resolved_name = attachment
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(safe_name);
                out.push_str("@[");
                out.push_str(resolved_name);
                out.push_str("](attachment:");
                out.push_str(resolved_id);
                out.push(')');
            }
            _ => out.push_str(name),
        }
        cursor = end;
        search = end;
    }
    out.push_str(&text[cursor..]);
    if bytes.is_empty() { String::new() } else { out }
}

fn op_lane_pairs(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut pairs = Vec::new();
    for delivery in state_deliveries(state) {
        let Some(message) = message_by_id(state, text_of(delivery, "messageId")) else {
            continue;
        };
        let Some(link_id) = message
            .get("messaging")
            .and_then(|messaging| messaging.get("linkId"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let agent_id = text_of(delivery, "recipientAgentId");
        let key = format!("{agent_id}:{link_id}");
        if seen.insert(key) {
            pairs.push(json!([agent_id, link_id]));
        }
    }
    Ok(Value::Array(pairs))
}

fn op_provider_pairs(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut pairs = Vec::new();
    for message in state_messages(state) {
        let task_id = message
            .get("taskId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        if let Some(task_id) = task_id {
            for delivery in state_deliveries(state) {
                if text_of(delivery, "messageId") == text_of(message, "id") {
                    let agent_id = text_of(delivery, "recipientAgentId");
                    let key = format!("{agent_id}\u{0}{task_id}");
                    if seen.insert(key) {
                        pairs.push(json!([agent_id, task_id]));
                    }
                }
            }
        }
        if sender_kind(message) == "agent" {
            let agent_id = sender_agent_id(message).unwrap_or("");
            if let Some(task_id) = task_id {
                let key = format!("{agent_id}\u{0}{task_id}");
                if seen.insert(key) {
                    pairs.push(json!([agent_id, task_id]));
                }
            }
            if let Some(sender_task_id) = message
                .get("senderTaskId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                let key = format!("{agent_id}\u{0}{sender_task_id}");
                if seen.insert(key) {
                    pairs.push(json!([agent_id, sender_task_id]));
                }
            }
        }
    }
    Ok(Value::Array(pairs))
}

fn op_enqueue_build(input: &Map<String, Value>) -> Result<Value, String> {
    let source = input
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let attachments = input
        .get("attachments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let drafts = input
        .get("drafts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let recipients = input
        .get("recipients")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let delivery_ids = input
        .get("deliveryIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let queue_orders = input
        .get("queueOrders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let message_id = text_field(input, "messageId")?;
    let created_at = text_field(input, "createdAt")?;
    let text = text_field(input, "text")?;
    let mut by_draft: HashMap<String, Value> = HashMap::new();
    for (index, draft) in drafts.iter().enumerate() {
        if let Some(id) = draft.get("id").and_then(Value::as_str)
            && let Some(attachment) = attachments.get(index)
        {
            by_draft.insert(id.to_string(), attachment.clone());
        }
    }
    let mut message = Map::new();
    if let Some(value) = source.get("channelId") {
        message.insert("channelId".to_string(), value.clone());
    }
    if let Some(value) = input.get("messaging").filter(|item| js_truthy(Some(item))) {
        message.insert("messaging".to_string(), value.clone());
    }
    if let Some(value) = source
        .get("messagingReturn")
        .filter(|item| js_truthy(Some(item)))
    {
        message.insert("messagingReturn".to_string(), value.clone());
    }
    if let Some(value) = source.get("taskId").filter(|item| js_truthy(Some(item))) {
        message.insert("taskId".to_string(), value.clone());
    }
    if let Some(value) = source
        .get("senderTaskId")
        .filter(|item| js_truthy(Some(item)))
    {
        message.insert("senderTaskId".to_string(), value.clone());
    }
    if (js_truthy(source.get("taskId")) || js_truthy(source.get("senderTaskId")))
        && let Some(held) = source
            .get("heldRequestIds")
            .and_then(Value::as_array)
            .filter(|items| !items.is_empty())
    {
        message.insert("heldRequestIds".to_string(), Value::Array(held.clone()));
    }
    message.insert("id".to_string(), Value::String(message_id.to_string()));
    let mut sender = source.get("sender").cloned().unwrap_or(Value::Null);
    let sender_kind = sender
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if sender_kind == "routine"
        && let Some(record) = sender.as_object_mut()
        && let Some(name) = record
            .get("routineName")
            .and_then(Value::as_str)
            .map(str::to_string)
    {
        record.insert(
            "routineName".to_string(),
            Value::String(mb_routine_name_in_limit(&name, 80)),
        );
    }
    message.insert("sender".to_string(), sender);
    if sender_kind == "user"
        && let Some(value) = source
            .get("senderMember")
            .filter(|item| js_truthy(Some(item)))
    {
        message.insert("senderMember".to_string(), value.clone());
    }
    if sender_kind == "agent"
        && let Some(value) = source
            .get("requesterIds")
            .and_then(Value::as_array)
            .filter(|items| !items.is_empty())
    {
        message.insert("requesterIds".to_string(), Value::Array(value.clone()));
    }
    message.insert(
        "text".to_string(),
        Value::String(mb_rewrite_attachments(text, &by_draft)),
    );
    message.insert("attachments".to_string(), Value::Array(attachments.clone()));
    if let Some(voice) = input.get("voice").and_then(Value::as_object)
        && let Some(committed) = voice.get("committed").filter(|item| js_truthy(Some(item)))
    {
        let mut recording = committed.as_object().cloned().unwrap_or_default();
        if let Some(mime) = voice
            .get("draft")
            .and_then(|draft| draft.get("mimeType"))
            .cloned()
        {
            recording.insert("mimeType".to_string(), mime);
        }
        message.insert("voiceRecording".to_string(), Value::Object(recording));
    }
    let reply_to = match source.get("replyToMessageId") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    message.insert("replyToMessageId".to_string(), reply_to);
    if source.get("expectsReply") == Some(&Value::Bool(false)) {
        message.insert("expectsReply".to_string(), Value::Bool(false));
    }
    if js_truthy(source.get("welcome")) {
        message.insert("welcome".to_string(), Value::Bool(true));
    }
    if js_truthy(source.get("agentSetup")) {
        message.insert("agentSetup".to_string(), Value::Bool(true));
    }
    message.insert(
        "createdAt".to_string(),
        Value::String(created_at.to_string()),
    );
    let mut deliveries = Vec::new();
    for (index, recipient) in recipients.iter().enumerate() {
        let mut delivery = Map::new();
        delivery.insert(
            "id".to_string(),
            delivery_ids.get(index).cloned().unwrap_or(Value::Null),
        );
        delivery.insert(
            "messageId".to_string(),
            Value::String(message_id.to_string()),
        );
        delivery.insert("recipientAgentId".to_string(), recipient.clone());
        delivery.insert(
            "queueOrder".to_string(),
            queue_orders.get(index).cloned().unwrap_or(Value::from(0)),
        );
        delivery.insert("status".to_string(), Value::String("queued".to_string()));
        delivery.insert("turnId".to_string(), Value::Null);
        delivery.insert("error".to_string(), Value::Null);
        delivery.insert(
            "createdAt".to_string(),
            Value::String(created_at.to_string()),
        );
        deliveries.push(Value::Object(delivery));
    }
    Ok(json!({
        "message": Value::Object(message),
        "deliveries": Value::Array(deliveries),
    }))
}

fn op_channel_attachments_build(input: &Map<String, Value>) -> Result<Value, String> {
    let source = input
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let attachments = input
        .get("attachments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let drafts = input
        .get("drafts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let created_at = text_field(input, "createdAt")?;
    let mut by_draft: HashMap<String, Value> = HashMap::new();
    for (index, draft) in drafts.iter().enumerate() {
        if let Some(id) = draft.get("id").and_then(Value::as_str)
            && let Some(attachment) = attachments.get(index)
        {
            by_draft.insert(id.to_string(), attachment.clone());
        }
    }
    let sender = match source.get("sender") {
        None | Some(Value::Null) => json!({ "kind": "user" }),
        Some(value) => value.clone(),
    };
    let mut message = Map::new();
    message.insert(
        "channelId".to_string(),
        source.get("channelId").cloned().unwrap_or(Value::Null),
    );
    message.insert(
        "id".to_string(),
        source.get("messageId").cloned().unwrap_or(Value::Null),
    );
    message.insert("sender".to_string(), sender);
    let text = source.get("text").and_then(Value::as_str).unwrap_or("");
    message.insert(
        "text".to_string(),
        Value::String(mb_rewrite_attachments(text, &by_draft)),
    );
    message.insert("attachments".to_string(), Value::Array(attachments));
    message.insert("replyToMessageId".to_string(), Value::Null);
    message.insert(
        "createdAt".to_string(),
        Value::String(created_at.to_string()),
    );
    Ok(json!({ "message": Value::Object(message) }))
}

fn op_queued_edit_apply(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input
        .get("message")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let drafts = input
        .get("drafts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let committed = input
        .get("committed")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let keep_ids = input
        .get("keepAttachmentIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let message_attachments = message
        .get("attachments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut kept: Vec<Value> = Vec::new();
    for id in keep_ids.iter().filter_map(Value::as_str) {
        for attachment in &message_attachments {
            if attachment.get("id").and_then(Value::as_str) == Some(id) {
                kept.push(attachment.clone());
            }
        }
    }
    let mut replacement: Vec<Value> = kept.clone();
    replacement.extend(committed.iter().cloned());
    let mut by_reference: HashMap<String, Value> = HashMap::new();
    for attachment in &kept {
        if let Some(id) = attachment.get("id").and_then(Value::as_str) {
            by_reference.insert(id.to_string(), attachment.clone());
        }
    }
    for (index, draft) in drafts.iter().enumerate() {
        if let Some(id) = draft.get("id").and_then(Value::as_str)
            && let Some(attachment) = committed.get(index).filter(|item| item.is_object())
        {
            by_reference.insert(id.to_string(), attachment.clone());
        }
    }
    let normalized = input.get("text").and_then(Value::as_str).unwrap_or("");
    let rewritten = mb_rewrite_attachments(normalized, &by_reference);
    let new_paths: Vec<Value> = replacement
        .iter()
        .filter(|attachment| {
            let id = attachment.get("id").and_then(Value::as_str);
            !message_attachments
                .iter()
                .any(|existing| existing.get("id").and_then(Value::as_str) == id)
        })
        .map(|attachment| attachment.get("path").cloned().unwrap_or(Value::Null))
        .collect();
    let sender_is_user = message
        .get("sender")
        .and_then(|sender| sender.get("kind"))
        .and_then(Value::as_str)
        == Some("user");
    let (sender_action, sender_member) = if sender_is_user {
        match input.get("sender").filter(|value| js_truthy(Some(value))) {
            Some(value) => ("set", value.clone()),
            None => ("delete", Value::Null),
        }
    } else {
        ("keep", Value::Null)
    };
    let edit_id = input
        .get("editId")
        .and_then(Value::as_str)
        .filter(|item| !item.is_empty());
    let mut outcomes = input
        .get("delivery")
        .and_then(|delivery| delivery.get("finishedEditOutcomes"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(edit_id) = edit_id {
        let raw_text = input.get("rawText").and_then(Value::as_str).unwrap_or("");
        let draft_ids = input
            .get("attachmentDraftIds")
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        let payload = json!([
            Value::String(raw_text.to_string()),
            Value::Array(keep_ids),
            draft_ids,
        ]);
        let save_hash = mb_sha256_hex(
            serde_json::to_string(&payload)
                .map_err(|_| invalid())?
                .as_bytes(),
        );
        outcomes.insert(
            edit_id.to_string(),
            json!({ "action": "save", "saveHash": save_hash }),
        );
    }
    Ok(json!({
        "text": rewritten,
        "attachments": Value::Array(replacement),
        "newAttachmentPaths": Value::Array(new_paths),
        "finishedEditOutcomes": Value::Object(outcomes),
        "senderMemberAction": sender_action,
        "senderMember": sender_member,
    }))
}

fn routine_tables(input: &Map<String, Value>) -> Result<&Value, String> {
    input.get("tables").ok_or_else(invalid)
}

fn table_text<'a>(tables: &'a Value, key: &str) -> Result<&'a str, String> {
    tables.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn table_flag(tables: &Value, key: &str) -> bool {
    tables.get(key) == Some(&Value::Bool(true))
}

fn routine_limit_policy(
    schedule_kind: Option<&str>,
    requested: Option<&Value>,
) -> Result<String, String> {
    if schedule_kind == Some("once") || requested.is_none() {
        return Ok("wait".to_string());
    }
    let value = requested.and_then(Value::as_str).ok_or_else(invalid)?;
    Ok(value.to_string())
}

fn routine_default_missed_policy(schedule_kind: &str) -> &'static str {
    if schedule_kind == "once" {
        "run-once"
    } else {
        "skip"
    }
}

fn non_null<'a>(record: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Value> {
    record
        .and_then(|record| record.get(key))
        .filter(|value| !value.is_null())
}

fn json_text(value: &Value) -> Result<String, String> {
    serde_json::to_string(value).map_err(|_| invalid())
}

fn op_routine_sql(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_table = table_text(tables, "routineTable")?;
    let trigger_table = table_text(tables, "triggerTable")?;
    let webhook_table = table_text(tables, "webhookTable")?;
    let owner_column = table_text(tables, "ownerColumn")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let key = text_field(input, "key")?;
    let value = match key {
        "routineColumns" => {
            let run_in = if table_flag(tables, "runInColumn") {
                "run_in, "
            } else {
                ""
            };
            let check_script = if table_flag(tables, "checkScriptColumn") {
                "check_script, "
            } else {
                ""
            };
            format!(
                "routine_id, {owner_column}, name, instruction, active, timezone, limit_policy, missed_policy,\n            {run_in}{check_script}created_at, updated_at,\n            (SELECT payload_json FROM orchestration_events\n             WHERE sequence = {routine_table}.last_event_sequence AND event_type = '{event_prefix}.paused-by-run')\n              AS paused_by_run"
            )
        }
        "runColumns" => {
            let handle_column = table_text(tables, "handleColumn")?;
            format!(
                "run_id, routine_id, {owner_column}, trigger_id, run_kind, scheduled_for, routine_name,\n            instruction, {handle_column}, status, error, missed_count, missed_until, run_source, created_at,\n            updated_at"
            )
        }
        "hasSchedule" => {
            format!(
                "EXISTS (SELECT 1 FROM {trigger_table} WHERE routine_id = {routine_table}.routine_id)"
            )
        }
        "hasTrigger" => {
            format!(
                "(EXISTS (SELECT 1 FROM {trigger_table} WHERE routine_id = {routine_table}.routine_id) OR EXISTS (SELECT 1 FROM {webhook_table}\n             WHERE routine_id = {routine_table}.routine_id))"
            )
        }
        _ => return Err(invalid()),
    };
    Ok(Value::String(value))
}

fn routine_event(
    aggregate_type: &str,
    aggregate_id: &str,
    event_type: &str,
    payload: Value,
) -> Value {
    json!({
        "aggregateType": aggregate_type,
        "aggregateId": aggregate_id,
        "eventType": event_type,
        "payload": payload,
    })
}

fn op_routine_create_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let owner_id = text_field(input, "ownerId")?;
    let routine_input = input
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let schedule = input.get("schedule").ok_or_else(invalid)?;
    let routine_id = text_field(input, "routineId")?;
    let now_iso = text_field(input, "nowIso")?;
    let schedule_kind = schedule.get("kind").and_then(Value::as_str);
    let limit_policy = routine_limit_policy(schedule_kind, routine_input.get("limitPolicy"))?;
    let missed_policy = routine_input
        .get("missedPolicy")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| routine_default_missed_policy(schedule_kind.unwrap_or("")).to_string());
    let active_value = if js_truthy(routine_input.get("active")) {
        1
    } else {
        0
    };
    let mut payload = routine_input.clone();
    payload.insert("ownerId".to_string(), Value::String(owner_id.to_string()));
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let events = vec![routine_event(
        routine_aggregate,
        routine_id,
        &format!("{event_prefix}.created"),
        Value::Object(payload),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}:create:{routine_id}"),
        "events": events,
        "name": js_trim(routine_input.get("name").and_then(Value::as_str).unwrap_or("")),
        "instruction": js_trim(routine_input.get("instruction").and_then(Value::as_str).unwrap_or("")),
        "activeValue": active_value,
        "limitPolicy": limit_policy,
        "missedPolicy": missed_policy,
        "createdAt": now_iso,
        "runIn": routine_input.get("runIn").and_then(Value::as_str).unwrap_or("chat"),
    }))
}

fn op_routine_update_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let owner_id = text_field(input, "ownerId")?;
    let routine_input = input
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let current = input
        .get("current")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let schedule = input.get("schedule").ok_or_else(invalid)?;
    let now_iso = text_field(input, "nowIso")?;
    let token = text_field(input, "token")?;
    let schedule_kind = schedule.get("kind").and_then(Value::as_str);
    let routine_id = routine_input
        .get("routineId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let name = routine_input
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| current.get("name").and_then(Value::as_str))
        .unwrap_or("");
    let instruction = routine_input
        .get("instruction")
        .and_then(Value::as_str)
        .or_else(|| current.get("instruction").and_then(Value::as_str))
        .unwrap_or("");
    let active = routine_input
        .get("active")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| current.get("active") == Some(&Value::Bool(true)));
    let current_active = current.get("active") == Some(&Value::Bool(true));
    let reactivating = !current_active && active;
    let requested = routine_input
        .get("limitPolicy")
        .filter(|value| !value.is_null())
        .or_else(|| current.get("limitPolicy").filter(|value| !value.is_null()));
    let limit_policy = routine_limit_policy(schedule_kind, requested)?;
    let missed_policy = routine_input
        .get("missedPolicy")
        .filter(|value| !value.is_null())
        .or_else(|| current.get("missedPolicy").filter(|value| !value.is_null()))
        .and_then(Value::as_str)
        .unwrap_or("skip")
        .to_string();
    let mut payload = routine_input.clone();
    payload.insert("ownerId".to_string(), Value::String(owner_id.to_string()));
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let events = vec![routine_event(
        routine_aggregate,
        routine_id,
        &format!("{event_prefix}.updated"),
        Value::Object(payload),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}:update:{routine_id}:{token}"),
        "events": events,
        "name": js_trim(name),
        "instruction": js_trim(instruction),
        "activeValue": if active { 1 } else { 0 },
        "active": active,
        "limitPolicy": limit_policy,
        "missedPolicy": missed_policy,
        "updatedAt": now_iso,
        "reactivating": reactivating,
    }))
}

fn op_routine_save_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let owner_id = text_field(input, "ownerId")?;
    let routine_input = input
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let current = input.get("current").and_then(Value::as_object);
    let schedule = input.get("schedule").filter(|value| !value.is_null());
    let id = text_field(input, "id")?;
    let now_iso = text_field(input, "nowIso")?;
    let token = text_field(input, "token")?;
    let trigger = routine_input.get("trigger").ok_or_else(invalid)?;
    let trigger_kind = trigger.get("kind").and_then(Value::as_str).unwrap_or("");
    let schedule_kind = schedule
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str);
    let requested_limit = routine_input
        .get("limitPolicy")
        .filter(|value| !value.is_null())
        .or_else(|| non_null(current, "limitPolicy"));
    let limit_policy = if schedule.is_some() {
        routine_limit_policy(schedule_kind, requested_limit)?
    } else {
        requested_limit
            .and_then(Value::as_str)
            .unwrap_or("wait")
            .to_string()
    };
    let missed_policy = routine_input
        .get("missedPolicy")
        .filter(|value| !value.is_null())
        .or_else(|| non_null(current, "missedPolicy"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            if schedule.is_some() {
                routine_default_missed_policy(schedule_kind.unwrap_or("")).to_string()
            } else {
                "skip".to_string()
            }
        });
    let run_in = if table_flag(tables, "runInColumn") {
        routine_input
            .get("runIn")
            .filter(|value| !value.is_null())
            .and_then(Value::as_str)
            .or_else(|| non_null(current, "runIn").and_then(Value::as_str))
            .unwrap_or("chat")
            .to_string()
    } else {
        String::new()
    };
    let timestamp = now_iso.to_string();
    let current_active =
        current.is_some_and(|record| record.get("active") == Some(&Value::Bool(true)));
    let current_trigger = current.and_then(|record| record.get("trigger"));
    let current_schedule = current_trigger
        .filter(|trigger| trigger.get("kind").and_then(Value::as_str) == Some("schedule"));
    let input_timezone = routine_input.get("timezone").and_then(Value::as_str);
    let current_schedule_same =
        current_schedule.is_some_and(|current_trigger| {
            current
                .and_then(|record| record.get("timezone"))
                .and_then(Value::as_str)
                == input_timezone
                && schedule.zip(current_trigger.get("schedule")).is_some_and(
                    |(candidate, stored)| json_text(candidate).ok() == json_text(stored).ok(),
                )
        });
    let running = current_active && current_schedule_same;
    let unchanged = current_schedule_same;
    let revoke_webhooks = schedule.is_some()
        && current_trigger
            .is_some_and(|trigger| trigger.get("kind").and_then(Value::as_str) == Some("webhook"));
    let input_active = routine_input.get("active") == Some(&Value::Bool(true));
    let advance_by_routine = unchanged && !current_active && input_active;
    let update_webhook = schedule.is_none()
        && trigger_kind == "webhook"
        && current_trigger
            .is_some_and(|trigger| trigger.get("kind").and_then(Value::as_str) == Some("webhook"));
    let filters_json = if trigger_kind == "webhook" {
        trigger
            .get("filters")
            .map(json_text)
            .transpose()?
            .unwrap_or_else(|| "null".to_string())
    } else {
        String::new()
    };
    let event_trigger = if let Some(schedule) = schedule {
        json!({ "kind": "schedule", "schedule": schedule })
    } else {
        json!({
            "kind": "webhook",
            "eventType": trigger.get("eventType").cloned().unwrap_or(Value::Null),
            "filters": trigger.get("filters").cloned().unwrap_or(Value::Null),
        })
    };
    let mut payload = Map::new();
    payload.insert("ownerId".to_string(), Value::String(owner_id.to_string()));
    payload.insert(
        "name".to_string(),
        routine_input.get("name").cloned().unwrap_or(Value::Null),
    );
    payload.insert(
        "instruction".to_string(),
        routine_input
            .get("instruction")
            .cloned()
            .unwrap_or(Value::Null),
    );
    payload.insert(
        "active".to_string(),
        routine_input.get("active").cloned().unwrap_or(Value::Null),
    );
    payload.insert(
        "timezone".to_string(),
        routine_input
            .get("timezone")
            .cloned()
            .unwrap_or(Value::Null),
    );
    payload.insert(
        "limitPolicy".to_string(),
        Value::String(limit_policy.clone()),
    );
    payload.insert(
        "missedPolicy".to_string(),
        Value::String(missed_policy.clone()),
    );
    if !run_in.is_empty() {
        payload.insert("runIn".to_string(), Value::String(run_in.clone()));
    }
    payload.insert("trigger".to_string(), event_trigger);
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let key = if current.is_some() {
        "update"
    } else {
        "create"
    };
    let events = vec![routine_event(
        routine_aggregate,
        id,
        &format!(
            "{event_prefix}.{}",
            if current.is_some() {
                "updated"
            } else {
                "created"
            }
        ),
        Value::Object(payload),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}:{key}:{id}:{token}"),
        "events": events,
        "name": js_trim(routine_input.get("name").and_then(Value::as_str).unwrap_or("")),
        "instruction": js_trim(routine_input.get("instruction").and_then(Value::as_str).unwrap_or("")),
        "activeValue": if input_active { 1 } else { 0 },
        "timezone": routine_input.get("timezone").cloned().unwrap_or(Value::Null),
        "limitPolicy": limit_policy,
        "missedPolicy": missed_policy,
        "runIn": if run_in.is_empty() { Value::Null } else { Value::String(run_in) },
        "createdAt": current
            .and_then(|record| record.get("createdAt"))
            .cloned()
            .unwrap_or_else(|| Value::String(timestamp.clone())),
        "timestamp": timestamp,
        "running": running,
        "revokeWebhooks": revoke_webhooks,
        "unchanged": unchanged,
        "advanceByRoutine": advance_by_routine,
        "updateWebhook": update_webhook,
        "filtersJson": filters_json,
    }))
}

fn op_routine_skipped_rows_before(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = input
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
    let end = rows
        .iter()
        .position(|row| row.get("missed_count") == Some(&Value::Null));
    let take = end.unwrap_or(rows.len());
    let selected: Vec<Value> = rows.into_iter().take(take).collect();
    let complete = end.is_some() || selected.len() < limit;
    Ok(json!({ "rows": selected, "complete": complete }))
}

fn op_routine_extend_skipped_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine = input.get("routine").ok_or_else(invalid)?;
    let run_id = text_field(input, "runId")?;
    let count = input
        .get("count")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let until = text_field(input, "until")?;
    let next = text_field(input, "next")?;
    let limit = input
        .get("limit")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let missed_count = if count < limit { count } else { limit };
    let routine_id = routine
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let trigger_id = routine
        .get("trigger")
        .and_then(|trigger| trigger.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let run_aggregate = table_text(tables, "runAggregate")?;
    let events = vec![
        routine_event(
            run_aggregate,
            routine_id,
            &format!("{event_prefix}.run-missed"),
            json!({ "runId": run_id, "triggerId": trigger_id, "until": until, "count": missed_count }),
        ),
        routine_event(
            routine_aggregate,
            routine_id,
            &format!("{event_prefix}.trigger-advanced"),
            json!({ "triggerId": trigger_id, "nextRunAt": next }),
        ),
    ];
    Ok(json!({
        "commandId": format!("{command_prefix}-trigger:skipped:{trigger_id}:{until}"),
        "events": events,
        "missedCount": missed_count,
        "missedUntil": until,
        "next": next,
        "triggerId": trigger_id,
        "routineId": routine_id,
    }))
}

fn op_routine_record_missed_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine = input.get("routine").ok_or_else(invalid)?;
    let run_id = text_field(input, "runId")?;
    let scheduled_for = text_field(input, "scheduledFor")?;
    let until = input.get("until").cloned().unwrap_or(Value::Null);
    let count = input
        .get("count")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let next = input
        .get("next")
        .filter(|value| !value.is_null())
        .and_then(Value::as_str);
    let reason = input.get("reason").and_then(Value::as_str);
    let routine_id = routine
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let trigger_id = routine
        .get("trigger")
        .and_then(|trigger| trigger.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let run_aggregate = table_text(tables, "runAggregate")?;
    let mut events = vec![routine_event(
        run_aggregate,
        routine_id,
        &format!("{event_prefix}.run-missed"),
        json!({
            "runId": run_id,
            "triggerId": trigger_id,
            "scheduledFor": scheduled_for,
            "until": until,
            "count": count,
        }),
    )];
    if let Some(next) = next {
        events.push(routine_event(
            routine_aggregate,
            routine_id,
            &format!("{event_prefix}.trigger-advanced"),
            json!({ "triggerId": trigger_id, "nextRunAt": next }),
        ));
    } else {
        events.push(routine_event(
            routine_aggregate,
            routine_id,
            &format!("{event_prefix}.trigger-completed"),
            json!({ "triggerId": trigger_id }),
        ));
    }
    let command_kind = if reason.is_some_and(|value| !value.is_empty()) {
        "skipped"
    } else {
        "missed"
    };
    Ok(json!({
        "commandId": format!("{command_prefix}-trigger:{command_kind}:{trigger_id}:{scheduled_for}"),
        "events": events,
        "routineId": routine_id,
        "ownerId": routine.get("ownerId").cloned().unwrap_or(Value::Null),
        "triggerId": trigger_id,
        "scheduledFor": scheduled_for,
        "until": until,
        "next": next.map_or(Value::Null, |value| Value::String(value.to_string())),
        "reason": reason.map_or(Value::Null, |value| Value::String(value.to_string())),
        "count": count,
    }))
}

fn op_routine_import_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_id = text_field(input, "routineId")?;
    let owner_id = text_field(input, "ownerId")?;
    let runs = input
        .get("runs")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let run_ids = string_array(input, "runIds")?;
    if runs.len() != run_ids.len() {
        return Err(invalid());
    }
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let run_aggregate = table_text(tables, "runAggregate")?;
    let token = text_field(input, "token")?;
    let mut events = Vec::new();
    let mut params = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        let run_id = run_ids.get(index).cloned().ok_or_else(invalid)?;
        events.push(routine_event(
            run_aggregate,
            routine_id,
            &format!("{event_prefix}.run-imported"),
            json!({
                "runId": run_id,
                "status": run.get("status").cloned().unwrap_or(Value::Null),
                "scheduledFor": run.get("scheduledFor").cloned().unwrap_or(Value::Null),
            }),
        ));
        params.push(json!([
            run_id,
            routine_id,
            owner_id,
            run.get("kind").cloned().unwrap_or(Value::Null),
            run.get("source").cloned().unwrap_or(Value::Null),
            run.get("scheduledFor").cloned().unwrap_or(Value::Null),
            run.get("routineName").cloned().unwrap_or(Value::Null),
            run.get("instruction").cloned().unwrap_or(Value::Null),
            run.get("status").cloned().unwrap_or(Value::Null),
            run.get("error").cloned().unwrap_or(Value::Null),
            run.get("missed")
                .and_then(|value| value.get("count"))
                .cloned()
                .unwrap_or(Value::Null),
            run.get("missed")
                .and_then(|value| value.get("until"))
                .cloned()
                .unwrap_or(Value::Null),
            run.get("createdAt").cloned().unwrap_or(Value::Null),
            run.get("updatedAt").cloned().unwrap_or(Value::Null),
        ]));
    }
    Ok(json!({
        "commandId": format!("{command_prefix}-run:import:{routine_id}:{token}"),
        "events": events,
        "params": params,
        "runIds": run_ids,
    }))
}

fn op_routine_delete_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let owner_id = text_field(input, "ownerId")?;
    let routine_id = text_field(input, "routineId")?;
    let token = text_field(input, "token")?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let events = vec![routine_event(
        routine_aggregate,
        routine_id,
        &format!("{event_prefix}.deleted"),
        json!({ "ownerId": owner_id }),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}:delete:{routine_id}:{token}"),
        "events": events,
    }))
}

fn op_routine_advance_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_id = text_field(input, "routineId")?;
    let trigger_id = text_field(input, "triggerId")?;
    let next_run_at = text_field(input, "nextRunAt")?;
    let sequence = input
        .get("lastEventSequence")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let sequence_text = if sequence.fract() == 0.0 {
        format!("{}", sequence as i64)
    } else {
        format!("{sequence}")
    };
    let events = vec![routine_event(
        routine_aggregate,
        routine_id,
        &format!("{event_prefix}.trigger-advanced"),
        json!({ "triggerId": trigger_id, "nextRunAt": next_run_at }),
    )];
    Ok(json!({
        "commandId": format!(
            "{command_prefix}-trigger:advance:{trigger_id}:{sequence_text}:{next_run_at}"
        ),
        "events": events,
    }))
}

fn op_routine_complete_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_id = text_field(input, "routineId")?;
    let trigger_id = text_field(input, "triggerId")?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let events = vec![routine_event(
        routine_aggregate,
        routine_id,
        &format!("{event_prefix}.trigger-completed"),
        json!({ "triggerId": trigger_id }),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}-trigger:complete:{trigger_id}"),
        "events": events,
    }))
}

fn op_routine_paused_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_id = text_field(input, "routineId")?;
    let scheduled_for = text_field(input, "scheduledFor")?;
    let token = text_field(input, "token")?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let routine_aggregate = table_text(tables, "routineAggregate")?;
    let events = vec![routine_event(
        routine_aggregate,
        routine_id,
        &format!("{event_prefix}.paused-by-run"),
        json!({ "scheduledFor": scheduled_for }),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}:paused-by-run:{routine_id}:{token}"),
        "events": events,
    }))
}

fn op_routine_webhook_run_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_id = text_field(input, "routineId")?;
    let run_id = text_field(input, "runId")?;
    let received_at = text_field(input, "receivedAt")?;
    let token = text_field(input, "token")?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let run_aggregate = table_text(tables, "runAggregate")?;
    let events = vec![routine_event(
        run_aggregate,
        routine_id,
        &format!("{event_prefix}.run-created"),
        json!({
            "runId": run_id,
            "triggerId": Value::Null,
            "kind": "manual",
            "source": "webhook",
            "scheduledFor": received_at,
        }),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}-run:webhook:{routine_id}:{token}"),
        "events": events,
    }))
}

fn op_routine_run_create_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_id = text_field(input, "routineId")?;
    let run_id = text_field(input, "runId")?;
    let scheduled_for = text_field(input, "scheduledFor")?;
    let start = text_field(input, "start")?;
    let raw_trigger_id = input.get("triggerId").filter(|value| !value.is_null());
    let trigger_id = raw_trigger_id
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let command_prefix = table_text(tables, "commandPrefix")?;
    let event_prefix = table_text(tables, "eventPrefix")?;
    let run_aggregate = table_text(tables, "runAggregate")?;
    let command_id = if let Some(trigger) = trigger_id {
        format!("{command_prefix}-run:scheduled:{trigger}:{scheduled_for}")
    } else {
        let token = text_field(input, "token")?;
        format!("{command_prefix}-run:manual:{routine_id}:{token}")
    };
    let mut payload = Map::new();
    payload.insert("runId".to_string(), Value::String(run_id.to_string()));
    payload.insert(
        "triggerId".to_string(),
        raw_trigger_id.cloned().unwrap_or(Value::Null),
    );
    if start == "scheduled" {
        payload.insert("kind".to_string(), Value::String("scheduled".to_string()));
    } else {
        payload.insert("kind".to_string(), Value::String("manual".to_string()));
        payload.insert("source".to_string(), Value::String(start.to_string()));
    }
    payload.insert(
        "scheduledFor".to_string(),
        Value::String(scheduled_for.to_string()),
    );
    let events = vec![routine_event(
        run_aggregate,
        routine_id,
        &format!("{event_prefix}.run-created"),
        Value::Object(payload),
    )];
    Ok(json!({
        "commandId": command_id,
        "events": events,
    }))
}

fn op_routine_run_update_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = routine_tables(input)?;
    let routine_id = text_field(input, "routineId")?;
    let run_id = text_field(input, "runId")?;
    let event_type = text_field(input, "eventType")?;
    let token = text_field(input, "token")?;
    let command_prefix = table_text(tables, "commandPrefix")?;
    let run_aggregate = table_text(tables, "runAggregate")?;
    let events = vec![routine_event(
        run_aggregate,
        routine_id,
        event_type,
        json!({ "runId": run_id }),
    )];
    Ok(json!({
        "commandId": format!("{command_prefix}-run:update:{run_id}:{token}"),
        "events": events,
    }))
}

fn op_routine_skip_decide(input: &Map<String, Value>) -> Result<Value, String> {
    let now_ms = input
        .get("nowMs")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let due_ms = input
        .get("dueMs")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let held = flag(input, "held");
    let held_since = input.get("heldSinceMs").and_then(Value::as_i64);
    let held_until = input.get("heldUntilMs").and_then(Value::as_i64);
    if held
        && held_since.is_some_and(|since| due_ms >= since)
        && held_until.is_some_and(|until| due_ms <= until)
    {
        return Ok(json!({ "action": "skip-held" }));
    }
    let kind = input
        .get("scheduleKind")
        .and_then(Value::as_str)
        .unwrap_or("");
    if kind == "once" {
        let action = if due_ms <= now_ms {
            "settle-once"
        } else {
            "skip"
        };
        return Ok(json!({ "action": action }));
    }
    if due_ms > now_ms {
        return Ok(json!({
            "action": "advance",
            "at": input.get("nextIso").cloned().unwrap_or(Value::Null),
        }));
    }
    let first_ms = input
        .get("firstMs")
        .and_then(Value::as_i64)
        .unwrap_or(due_ms);
    if first_ms > now_ms {
        return Ok(json!({ "action": "advance-first", "firstMs": first_ms }));
    }
    let policy = input.get("policy").and_then(Value::as_str).unwrap_or("");
    let missed_count = input
        .get("missedCount")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let previous_ms = input.get("missedPreviousMs").and_then(Value::as_i64);
    let last_ms = input
        .get("missedLastMs")
        .and_then(Value::as_i64)
        .unwrap_or(first_ms);
    if policy == "run-once" {
        let Some(previous) = previous_ms else {
            return Ok(json!({ "action": "skip" }));
        };
        let count = if flag(input, "missedTruncated") {
            missed_count
        } else {
            missed_count - 1
        };
        return Ok(json!({
            "action": "record-missed",
            "firstMs": first_ms,
            "untilMs": previous,
            "count": count,
            "nextMs": last_ms,
        }));
    }
    Ok(json!({
        "action": "record-missed",
        "firstMs": first_ms,
        "untilMs": last_ms,
        "count": missed_count,
        "nextMs": input.get("missedNextMs").and_then(Value::as_i64),
    }))
}

fn op_routine_settle_once(input: &Map<String, Value>) -> Result<Value, String> {
    let has_latest = flag(input, "hasLatestScheduledRun");
    let policy = input.get("policy").and_then(Value::as_str);
    let action = if has_latest {
        "complete"
    } else if policy == Some("run-once") {
        "nothing"
    } else {
        "record-once"
    };
    Ok(json!({ "action": action }))
}

fn op_failed_request_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let recovered = flag(input, "recovered");
    let temporary = flag(input, "temporary");
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return Ok(json!({ "present": false }));
    };
    let steered = delivery.get("status").and_then(Value::as_str) == Some("interrupted")
        && delivery.get("steeredAt").is_some()
        && delivery.get("turnId").and_then(Value::as_str)
            != delivery.get("id").and_then(Value::as_str);
    let outcome = match text_of(delivery, "status") {
        "failed" => Some("failed"),
        "interrupted" if steered || recovered => Some("interrupted"),
        _ => None,
    };
    let Some(outcome) = outcome else {
        return Ok(json!({ "present": false }));
    };
    let Some(request_message) = delivery
        .get("messageId")
        .and_then(Value::as_str)
        .and_then(|id| message_by_id(state, id))
    else {
        return Ok(json!({ "present": false }));
    };
    let sender = request_message.get("sender");
    let sender_type = sender
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if sender_type != "agent"
        || request_message
            .get("channelId")
            .is_some_and(|value| js_truthy(Some(value)))
    {
        return Ok(json!({ "present": false }));
    }
    let teammate_id = text_of(delivery, "recipientAgentId").to_string();
    let requester_id = sender
        .and_then(|value| value.get("agentId"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if requester_id == teammate_id || requester_id.is_empty() {
        return Ok(json!({ "present": false }));
    }
    let request_id = text_of(request_message, "id").to_string();
    let mut visited = HashSet::new();
    let mut current = Some(request_message.clone());
    let mut origin: Option<String> = None;
    while let Some(message) = current {
        let Some(id) = message.get("id").and_then(Value::as_str) else {
            break;
        };
        if !visited.insert(id.to_string()) {
            break;
        }
        let parent = message
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .and_then(|parent_id| message_by_id(state, parent_id).cloned());
        match parent {
            None => {
                origin = message
                    .get("sender")
                    .filter(|sender| sender.get("kind").and_then(Value::as_str) == Some("agent"))
                    .and_then(|sender| sender.get("agentId"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                break;
            }
            Some(parent) => current = Some(parent),
        }
    }
    if origin
        .as_deref()
        .is_none_or(|value| value.is_empty() || value == teammate_id)
    {
        return Ok(json!({ "present": false }));
    }
    if request_message.get("expectsReply") == Some(&Value::Bool(false)) {
        return Ok(json!({ "present": false }));
    }
    let has_reply = state_messages(state).iter().any(|message| {
        sender_kind(message) == "agent"
            && sender_agent_id(message) == Some(teammate_id.as_str())
            && message.get("replyToMessageId").and_then(Value::as_str) == Some(request_id.as_str())
    });
    if has_reply {
        return Ok(json!({ "present": false }));
    }
    let sender_task_present = request_message
        .get("senderTaskId")
        .is_some_and(|value| js_truthy(Some(value)));
    let received = state_deliveries(state).iter().any(|delivery| {
        delivery.get("messageId").and_then(Value::as_str) == Some(request_id.as_str())
            && delivery.get("recipientAgentId").and_then(Value::as_str)
                == Some(teammate_id.as_str())
    });
    let answer_task_id = if sender_task_present
        && sender
            .and_then(|item| item.get("agentId"))
            .and_then(Value::as_str)
            == Some(requester_id.as_str())
        && received
    {
        request_message
            .get("senderTaskId")
            .cloned()
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let error_text = match delivery.get("error") {
        None | Some(Value::Null) => "The provider gave no reason.".to_string(),
        Some(value) => value.as_str().unwrap_or("").to_string(),
    };
    let error_part = mb_utf16_slice(&error_text, 2_000);
    let result_line = if outcome == "failed" {
        format!(
            "Result: OpenBot note, not written by this teammate: the request failed before the teammate answered. {error_part}"
        )
    } else if steered {
        "Result: OpenBot note, not written by this teammate: the request went into a running turn of the teammate, and that turn ended before the teammate answered.".to_string()
    } else {
        "Result: OpenBot note, not written by this teammate: the teammate's turn stopped when OpenBot or its provider restarted, before the teammate answered. Part of the work can be done.".to_string()
    };
    let unblock_line = if outcome == "failed" && temporary {
        "Unblock: The failure can be temporary. Send the request again one time if you still need the result. If it fails again, tell the user."
    } else if outcome == "failed" {
        "Unblock: The user must fix the cause, then ask for the request again."
    } else if steered {
        "Unblock: Send the request again if you still need the result."
    } else {
        "Unblock: Check what the teammate already did, then send the request again if you still need the result."
    };
    let text = format!("Status: blocked\n{result_line}\nEvidence: none\n{unblock_line}");
    let mut result_input = Map::new();
    result_input.insert(
        "sender".to_string(),
        json!({ "kind": "agent", "agentId": teammate_id }),
    );
    if let Some(requester_ids) = request_message
        .get("requesterIds")
        .filter(|value| js_truthy(Some(value)))
    {
        result_input.insert("requesterIds".to_string(), requester_ids.clone());
    }
    result_input.insert("recipientAgentIds".to_string(), json!([requester_id]));
    result_input.insert("text".to_string(), Value::String(text));
    result_input.insert("replyToMessageId".to_string(), Value::String(request_id));
    result_input.insert("expectsReply".to_string(), Value::Bool(false));
    result_input.insert(
        "idempotencyKey".to_string(),
        Value::String(format!("failed-request:{delivery_id}")),
    );
    Ok(json!({
        "present": true,
        "requesterId": requester_id,
        "answerTaskId": answer_task_id,
        "input": result_input,
    }))
}

fn op_task_requester_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let task_id = text_field(input, "taskId")?;
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for message in state_messages(state) {
        if message.get("taskId").and_then(Value::as_str) == Some(task_id)
            && sender_kind(message) == "agent"
            && let Some(requester_ids) = message.get("requesterIds").and_then(Value::as_array)
        {
            for id in requester_ids.iter().filter_map(Value::as_str) {
                if seen.insert(id.to_string()) {
                    ids.push(Value::String(id.to_string()));
                }
            }
        }
    }
    Ok(Value::Array(ids))
}

fn op_open_teammate_request_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let mut out = Vec::new();
    for delivery in open_deliveries_of(state, agent_id) {
        if delivery.get("turnId").and_then(Value::as_str) != Some(turn_id) {
            continue;
        }
        if !matches!(
            delivery.get("status").and_then(Value::as_str),
            Some("starting") | Some("running")
        ) {
            continue;
        }
        let message_id = text_of(delivery, "messageId");
        let Some(message) = message_by_id(state, message_id) else {
            return outcome_result(Err(format!("Mailbox message is missing: {message_id}")));
        };
        if sender_kind(message) != "agent" || sender_agent_id(message) == Some(agent_id) {
            continue;
        }
        if message
            .get("channelId")
            .is_some_and(|value| js_truthy(Some(value)))
        {
            continue;
        }
        if message
            .get("replyToMessageId")
            .is_some_and(|value| *value != Value::Null)
        {
            continue;
        }
        if message.get("expectsReply") == Some(&Value::Bool(false)) {
            continue;
        }
        if !has_reply_from(state, agent_id, message_id) {
            out.push(Value::String(message_id.to_string()));
        }
    }
    outcome_result(Ok(Value::Array(out)))
}

fn collect_task_request_ids(
    state: &Value,
    agent_id: &str,
    task_id: &str,
    open_only: bool,
) -> Vec<Value> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for message in state_messages(state) {
        let message_task = message
            .get("taskId")
            .and_then(Value::as_str)
            .or_else(|| message.get("senderTaskId").and_then(Value::as_str))
            .unwrap_or("");
        if message_task == task_id
            && sender_kind(message) == "agent"
            && sender_agent_id(message) == Some(agent_id)
            && let Some(request_ids) = message.get("heldRequestIds").and_then(Value::as_array)
        {
            for id in request_ids.iter().filter_map(Value::as_str) {
                if open_only && has_reply_from(state, agent_id, id) {
                    continue;
                }
                if seen.insert(id.to_string()) {
                    ids.push(Value::String(id.to_string()));
                }
            }
        }
    }
    ids
}

fn op_requests_held_by_task(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    Ok(Value::Array(collect_task_request_ids(
        state, agent_id, task_id, false,
    )))
}

fn op_open_requests_held_by_task(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    Ok(Value::Array(collect_task_request_ids(
        state, agent_id, task_id, true,
    )))
}

fn op_held_request_ids_of(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_id = text_field(input, "messageId")?;
    let ids = message_by_id(state, message_id)
        .and_then(|message| message.get("heldRequestIds"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(ids))
}

fn op_request_sender_agent_id(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let request_id = text_field(input, "requestId")?;
    let agent = message_by_id(state, request_id)
        .filter(|message| sender_kind(message) == "agent")
        .and_then(sender_agent_id);
    Ok(agent.map_or(Value::Null, |value| Value::String(value.to_string())))
}

fn op_joins_running_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return outcome_result(Ok(Value::Bool(false)));
    };
    if delivery.get("status").and_then(Value::as_str) != Some("queued") {
        return outcome_result(Ok(Value::Bool(false)));
    }
    let message_id = text_of(delivery, "messageId");
    let message = match required_message(state, message_id) {
        Ok(message) => message,
        Err(error) => return outcome_result(Err(error)),
    };
    if message
        .get("channelId")
        .is_some_and(|value| js_truthy(Some(value)))
        || message
            .get("messaging")
            .is_some_and(|value| js_truthy(Some(value)))
    {
        return outcome_result(Ok(Value::Bool(false)));
    }
    if message.get("replyToMessageId") != Some(&Value::Null)
        && message.get("expectsReply") != Some(&Value::Bool(false))
    {
        return outcome_result(Ok(Value::Bool(false)));
    }
    if !message.as_object().is_some_and(is_answer) {
        return outcome_result(Ok(Value::Bool(true)));
    }
    let count = message
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .map(|reply_id| deliveries_of_message(state, reply_id).len())
        .unwrap_or(0);
    outcome_result(Ok(Value::Bool(count < 2)))
}

fn op_get_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(context_for_delivery(state, delivery))
}

fn delivery_for_provider_message<'a>(
    state: &'a Value,
    agent_id: &str,
    message_id: &str,
) -> Option<&'a Value> {
    let candidate = deliveries_for_agent(state, agent_id)
        .into_iter()
        .find(|candidate| {
            text_of(candidate, "id") == message_id
                || (candidate.get("resumeAfterUsageLimit").is_some()
                    && (candidate.get("turnId").and_then(Value::as_str) == Some(message_id)
                        || candidate
                            .get("resumeAfterUsageLimit")
                            .and_then(|value| value.get("previousTurnIds"))
                            .and_then(Value::as_array)
                            .is_some_and(|items| {
                                items.iter().any(|item| item.as_str() == Some(message_id))
                            })))
                || candidate
                    .get("planContinuation")
                    .and_then(|value| value.get("turnIds"))
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(message_id)))
        });
    if let Some(candidate) = candidate {
        return Some(candidate);
    }
    for origin in run_id_origins(message_id).into_iter().skip(1) {
        if let Some(delivery) = delivery_by_id(state, &origin)
            && delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
        {
            return Some(delivery);
        }
    }
    None
}

fn op_delivery_for_provider_message(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let message_id = text_field(input, "messageId")?;
    let Some(delivery) = delivery_for_provider_message(state, agent_id, message_id) else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(context_for_delivery(state, delivery))
}

fn op_delivery_for_message(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_id = text_field(input, "messageId")?;
    let recipient_agent_id = text_field(input, "recipientAgentId")?;
    let delivery = deliveries_of_message(state, message_id)
        .into_iter()
        .find(|candidate| {
            candidate.get("recipientAgentId").and_then(Value::as_str) == Some(recipient_agent_id)
        });
    let Some(delivery) = delivery else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(context_for_delivery(state, delivery))
}

fn op_steered_into_other_work(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let result = delivery_by_id(state, delivery_id).is_some_and(|delivery| {
        delivery
            .get("steeredAt")
            .is_some_and(|value| !value.is_null())
            && delivery.get("turnId") != Some(&delivery.get("id").cloned().unwrap_or(Value::Null))
    });
    Ok(Value::Bool(result))
}

fn op_find_delivery_by_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let turn_id = text_field(input, "turnId")?;
    let delivery = state_deliveries(state)
        .iter()
        .find(|candidate| candidate.get("turnId").and_then(Value::as_str) == Some(turn_id));
    let Some(delivery) = delivery else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(context_for_delivery(state, delivery))
}

fn op_messaging_request_origin(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let mut origin = Value::Null;
    for delivery in state_deliveries(state) {
        if delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id)
            || delivery.get("turnId").and_then(Value::as_str) != Some(turn_id)
            || delivery
                .get("steeredAt")
                .is_some_and(|value| !value.is_null())
            || !matches!(
                delivery.get("status").and_then(Value::as_str),
                Some("starting") | Some("running")
            )
        {
            continue;
        }
        if let Some(value) = delivery
            .get("messageId")
            .and_then(Value::as_str)
            .and_then(|message_id| message_by_id(state, message_id))
            .and_then(|message| message.get("messagingReturn"))
            .filter(|value| js_truthy(Some(value)))
        {
            origin = value.clone();
            break;
        }
    }
    Ok(origin)
}

fn serves_external(
    state: &Value,
    agent: &str,
    turn: &str,
    active_only: bool,
    seen: &mut HashSet<String>,
    source_turns: &HashMap<String, String>,
) -> bool {
    let key = format!("{agent}:{turn}");
    if !seen.insert(key) {
        return false;
    }
    for delivery in state_deliveries(state) {
        if text_of(delivery, "recipientAgentId") != agent {
            continue;
        }
        let delivery_turn = delivery.get("turnId").and_then(Value::as_str);
        let status = text_of(delivery, "status");
        let turn_matches = if active_only {
            delivery_turn == Some(turn) && matches!(status, "starting" | "running")
        } else {
            let previous_match = delivery
                .get("resumeAfterUsageLimit")
                .and_then(|value| value.get("previousTurnIds"))
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(turn)));
            let continuation_match = delivery
                .get("planContinuation")
                .and_then(|value| value.get("turnIds"))
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(turn)));
            delivery_turn == Some(turn) || previous_match || continuation_match
        };
        if !turn_matches {
            continue;
        }
        let message_id = text_of(delivery, "messageId");
        let Some(message) = message_by_id(state, message_id) else {
            continue;
        };
        if message
            .get("messaging")
            .is_some_and(|value| !value.is_null())
            || message
                .get("messagingReturn")
                .is_some_and(|value| !value.is_null())
        {
            return true;
        }
        if sender_kind(message) == "agent"
            && let (Some(source_turn), Some(sender_agent)) =
                (source_turns.get(message_id), sender_agent_id(message))
            && serves_external(state, sender_agent, source_turn, false, seen, source_turns)
        {
            return true;
        }
    }
    false
}

fn op_turn_serves_external_chat(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let source_turns: HashMap<String, String> = source_turns(state)
        .into_iter()
        .filter_map(|(message_id, turn)| turn.map(|value| (message_id, value)))
        .collect();
    let mut seen = HashSet::new();
    let serves = serves_external(state, agent_id, turn_id, true, &mut seen, &source_turns);
    Ok(Value::Bool(serves))
}

fn op_answers_messaging_request(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let exists = state_deliveries(state).iter().any(|delivery| {
        delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
            && delivery.get("turnId").and_then(Value::as_str) == Some(turn_id)
            && !delivery
                .get("steeredAt")
                .is_some_and(|value| !value.is_null())
            && matches!(
                delivery.get("status").and_then(Value::as_str),
                Some("starting") | Some("running")
            )
            && delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|message_id| message_by_id(state, message_id))
                .and_then(|message| message.get("messagingReturn"))
                .is_some_and(|value| js_truthy(Some(value)))
    });
    Ok(Value::Bool(exists))
}

fn op_find_deliveries_by_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let deliveries: Vec<&Value> = open_deliveries_of(state, agent_id)
        .into_iter()
        .filter(|delivery| {
            delivery.get("turnId").and_then(Value::as_str) == Some(turn_id)
                && matches!(
                    delivery.get("status").and_then(Value::as_str),
                    Some("starting") | Some("running")
                )
        })
        .collect();
    outcome_result(contexts_for(state, deliveries))
}

fn deliveries_by_turn_status<'a>(
    state: &'a Value,
    agent_id: &str,
    turn_id: &str,
    status: &str,
) -> Vec<&'a Value> {
    state_deliveries(state)
        .iter()
        .filter(|delivery| {
            delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
                && delivery.get("turnId").and_then(Value::as_str) == Some(turn_id)
                && delivery.get("status").and_then(Value::as_str) == Some(status)
        })
        .collect()
}

fn op_failed_deliveries_of_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let deliveries = deliveries_by_turn_status(state, agent_id, turn_id, "failed");
    outcome_result(contexts_for(state, deliveries))
}

fn op_completed_deliveries_of_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let deliveries = deliveries_by_turn_status(state, agent_id, turn_id, "completed");
    outcome_result(contexts_for(state, deliveries))
}

fn starting_in(
    delivery: &Value,
    state: &Value,
    agent_id: &str,
    task_id: Option<&str>,
    lanes: Option<&Map<String, Value>>,
    check_lane: bool,
) -> bool {
    if delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id) {
        return false;
    }
    if delivery.get("status").and_then(Value::as_str) != Some("starting") {
        return false;
    }
    if delivery.get("turnId").is_some_and(|value| !value.is_null()) {
        return false;
    }
    !check_lane || delivery_lane(delivery, state, lanes).as_deref() == task_id
}

fn op_starting_delivery_for_agent(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let has_task = input.get("taskId").is_some();
    let task_id = input.get("taskId").and_then(Value::as_str);
    let lanes = lane_flags(input);
    let delivery = state_deliveries(state)
        .iter()
        .find(|delivery| starting_in(delivery, state, agent_id, task_id, lanes, has_task));
    let Some(delivery) = delivery else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(context_for_delivery(state, delivery))
}

fn op_starting_deliveries_for_agent(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let has_task = input.get("taskId").is_some();
    let task_id = input.get("taskId").and_then(Value::as_str);
    let lanes = lane_flags(input);
    let deliveries: Vec<&Value> = state_deliveries(state)
        .iter()
        .filter(|delivery| starting_in(delivery, state, agent_id, task_id, lanes, has_task))
        .collect();
    outcome_result(contexts_for(state, deliveries))
}

fn op_chain_origin_agent_id(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_id = text_field(input, "messageId")?;
    let mut visited = HashSet::new();
    let mut current = message_by_id(state, message_id);
    while let Some(message) = current {
        let id = text_of(message, "id");
        if !visited.insert(id.to_string()) {
            break;
        }
        let parent = message
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .and_then(|reply_id| message_by_id(state, reply_id));
        match parent {
            None => {
                return Ok(sender_agent_id(message)
                    .map_or(Value::Null, |value| Value::String(value.to_string())));
            }
            Some(parent) => current = Some(parent),
        }
    }
    Ok(Value::Null)
}

fn op_reply_reference_message_id(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let id = text_field(input, "id")?;
    if message_by_id(state, id).is_some() {
        return Ok(Value::String(id.to_string()));
    }
    let message_id = delivery_by_id(state, id)
        .and_then(|delivery| delivery.get("messageId"))
        .and_then(Value::as_str);
    Ok(message_id.map_or(Value::Null, |value| Value::String(value.to_string())))
}

fn op_answers_request_of(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let message_id = text_field(input, "messageId")?;
    let result = message_by_id(state, message_id).is_some_and(|reply| {
        reply.as_object().is_some_and(is_answer)
            && reply
                .get("replyToMessageId")
                .and_then(Value::as_str)
                .and_then(|reply_to| answered_request_of(state, agent_id, reply_to))
                .is_some()
    });
    Ok(Value::Bool(result))
}

fn routine_delivery_of_request_pure<'a>(
    state: &'a Value,
    agent_id: &str,
    request_message_id: &str,
) -> Option<&'a Value> {
    let request = message_by_id(state, request_message_id)?;
    if sender_kind(request) != "agent" || sender_agent_id(request) != Some(agent_id) {
        return None;
    }
    let turns = source_turns(state);
    let turn_id = turns
        .get(text_of(request, "id"))
        .and_then(|entry| entry.as_deref())
        .filter(|text| !text.is_empty())?;
    deliveries_for_agent(state, agent_id)
        .into_iter()
        .find(|candidate| {
            let turn_match = candidate.get("turnId").and_then(Value::as_str) == Some(turn_id)
                || candidate
                    .get("resumeAfterUsageLimit")
                    .and_then(|value| value.get("previousTurnIds"))
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(turn_id)));
            turn_match
                && candidate
                    .get("messageId")
                    .and_then(Value::as_str)
                    .and_then(|message_id| message_by_id(state, message_id))
                    .is_some_and(|message| sender_kind(message) == "routine")
        })
}

fn op_routine_delivery_of_request(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let request_message_id = text_field(input, "requestMessageId")?;
    let Some(delivery) = routine_delivery_of_request_pure(state, agent_id, request_message_id)
    else {
        return outcome_result(Ok(Value::Null));
    };
    outcome_result(context_for_delivery(state, delivery))
}

fn op_user_request_of_reply(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let start_message_id = text_field(input, "messageId")?;
    let turns = source_turns(state);
    let request_of = |message_id: &str| -> Option<String> {
        let message = message_by_id(state, message_id)?;
        if !message.as_object().is_some_and(is_answer) {
            return None;
        }
        let reply_to = message.get("replyToMessageId").and_then(Value::as_str)?;
        let request = answered_request_of(state, agent_id, reply_to)?;
        request
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let started_for = |turn_id: &str| -> Vec<&Value> {
        deliveries_for_agent(state, agent_id)
            .into_iter()
            .filter(|delivery| {
                delivery.get("turnId").and_then(Value::as_str) == Some(turn_id)
                    || delivery
                        .get("planContinuation")
                        .and_then(|value| value.get("turnIds"))
                        .and_then(Value::as_array)
                        .is_some_and(|items| {
                            items.iter().any(|item| item.as_str() == Some(turn_id))
                        })
                    || delivery
                        .get("resumeAfterUsageLimit")
                        .and_then(|value| value.get("previousTurnIds"))
                        .and_then(Value::as_array)
                        .is_some_and(|items| {
                            items.iter().any(|item| item.as_str() == Some(turn_id))
                        })
            })
            .collect()
    };
    let mut seen = HashSet::new();
    let mut reply_id = start_message_id.to_string();
    let mut found_turn: Option<String> = None;
    while let Some(reply) = message_by_id(state, &reply_id) {
        if !reply.as_object().is_some_and(is_answer) || seen.contains(&reply_id) {
            break;
        }
        seen.insert(reply_id.clone());
        let Some(request_id) = request_of(&reply_id) else {
            break;
        };
        let Some(turn_id) = turns.get(&request_id).and_then(|entry| entry.as_deref()) else {
            break;
        };
        let started = started_for(turn_id);
        if started.iter().any(|delivery| {
            delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|message_id| message_by_id(state, message_id))
                .is_some_and(|message| sender_kind(message) == "user")
        }) {
            found_turn = Some(turn_id.to_string());
            break;
        }
        let next = started.iter().find_map(|delivery| {
            let message_id = delivery.get("messageId").and_then(Value::as_str)?;
            let message = message_by_id(state, message_id)?;
            if message.as_object().is_some_and(is_answer) && request_of(message_id).is_some() {
                Some(message_id.to_string())
            } else {
                None
            }
        });
        let Some(next) = next else {
            break;
        };
        reply_id = next;
    }
    let Some(turn_id) = found_turn else {
        return outcome_result(Ok(Value::Null));
    };
    let started = started_for(&turn_id);
    let from_user = started.into_iter().find(|delivery| {
        delivery
            .get("messageId")
            .and_then(Value::as_str)
            .and_then(|message_id| message_by_id(state, message_id))
            .is_some_and(|message| sender_kind(message) == "user")
    });
    let Some(from_user) = from_user else {
        return outcome_result(Ok(Value::Null));
    };
    let context = match delivery_context(state, from_user, None) {
        Ok(context) => context,
        Err(error) => return outcome_result(Err(error)),
    };
    if context.get("channelId").is_some() {
        return outcome_result(Ok(Value::Null));
    }
    outcome_result(Ok(context))
}

fn op_follows_up_own_answer(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery = input.get("delivery").ok_or_else(invalid)?;
    let sender = delivery.get("sender").and_then(Value::as_object);
    let sender_kind_value = sender
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let reply_to = delivery
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    if sender_kind_value != "agent"
        || reply_to.is_none()
        || delivery.get("expectsReply") != Some(&Value::Bool(false))
    {
        return Ok(Value::Bool(false));
    }
    let Some(replied) = message_by_id(state, reply_to.unwrap_or("")) else {
        return Ok(Value::Bool(false));
    };
    let recipient = delivery
        .get("recipientAgentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let result =
        replied.as_object().is_some_and(is_answer) && sender_agent_id(replied) == Some(recipient);
    Ok(Value::Bool(result))
}

fn op_own_request_of_result(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery = input.get("delivery").ok_or_else(invalid)?;
    let sender = delivery.get("sender").and_then(Value::as_object);
    if sender
        .and_then(|value| value.get("kind"))
        .and_then(Value::as_str)
        != Some("agent")
    {
        return Ok(Value::Null);
    }
    let sender_agent = sender
        .and_then(|value| value.get("agentId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let recipient = delivery
        .get("recipientAgentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if sender_agent == recipient {
        return Ok(Value::Null);
    }
    let reply_to = delivery
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    if delivery.get("expectsReply") != Some(&Value::Bool(false)) {
        return Ok(Value::Null);
    }
    let Some(reply_to) = reply_to else {
        return Ok(Value::Null);
    };
    let Some(request) = answered_request_of(state, recipient, reply_to) else {
        return Ok(Value::Null);
    };
    if request
        .get("channelId")
        .is_some_and(|value| js_truthy(Some(value)))
    {
        return Ok(Value::Null);
    }
    let turns = source_turns(state);
    let Some(turn_id) = turns
        .get(text_of(request, "id"))
        .and_then(|entry| entry.as_deref())
        .filter(|text| !text.is_empty())
    else {
        return Ok(Value::Null);
    };
    if routine_delivery_of_request_pure(state, recipient, text_of(request, "id")).is_some() {
        return Ok(Value::Null);
    }
    Ok(json!({
        "createdAt": request.get("createdAt").cloned().unwrap_or(Value::Null),
        "turnId": turn_id,
    }))
}

fn op_expects_reply(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_id = text_field(input, "messageId")?;
    let result = message_by_id(state, message_id)
        .map(|message| message.get("expectsReply") != Some(&Value::Bool(false)))
        .unwrap_or(true);
    Ok(Value::Bool(result))
}

fn op_sender_member(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_id = text_field(input, "messageId")?;
    let member = message_by_id(state, message_id)
        .and_then(|message| message.get("senderMember"))
        .cloned();
    Ok(member.unwrap_or(Value::Null))
}

fn op_requester_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let message_id = text_field(input, "messageId")?;
    let ids = message_by_id(state, message_id)
        .and_then(|message| message.get("requesterIds"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(ids))
}

fn op_has_reply_from(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let message_id = text_field(input, "messageId")?;
    Ok(Value::Bool(has_reply_from(state, agent_id, message_id)))
}

fn direct_request(state: &Value, message: &Value, sender_id: &str, recipient_id: &str) -> bool {
    if sender_kind(message) != "agent" || sender_agent_id(message) != Some(sender_id) {
        return false;
    }
    if message.get("expectsReply") == Some(&Value::Bool(false)) {
        return false;
    }
    if message
        .get("channelId")
        .is_some_and(|value| js_truthy(Some(value)))
    {
        return false;
    }
    deliveries_of_message(state, text_of(message, "id"))
        .iter()
        .any(|delivery| {
            delivery.get("recipientAgentId").and_then(Value::as_str) == Some(recipient_id)
        })
}

fn op_is_first_request_since_asked(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let teammate_id = text_field(input, "teammateId")?;
    let message_id = text_field(input, "messageId")?;
    let messages = state_messages(state);
    let asked = messages
        .iter()
        .enumerate()
        .rev()
        .find(|(_, message)| direct_request(state, message, agent_id, teammate_id))
        .map(|(index, _)| index);
    let Some(asked) = asked else {
        return Ok(Value::Bool(false));
    };
    let first = messages.iter().skip(asked + 1).find(|message| {
        message.get("replyToMessageId") == Some(&Value::Null)
            && direct_request(state, message, teammate_id, agent_id)
    });
    Ok(Value::Bool(first.is_some_and(|message| {
        text_of(message, "id") == message_id
    })))
}

fn op_has_own_reply_from(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let auto_prefix = text_field(input, "autoPrefix")?;
    let failed_prefix = text_field(input, "failedPrefix")?;
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return Ok(Value::Bool(false));
    };
    let turn_id = delivery
        .get("turnId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let Some(turn_id) = turn_id else {
        return Ok(Value::Bool(false));
    };
    let recipient = text_of(delivery, "recipientAgentId");
    let message_id = text_of(delivery, "messageId");
    let replies: HashSet<String> = state_messages(state)
        .iter()
        .filter(|message| {
            sender_kind(message) == "agent"
                && sender_agent_id(message) == Some(recipient)
                && message.get("replyToMessageId").and_then(Value::as_str) == Some(message_id)
        })
        .map(|message| text_of(message, "id").to_string())
        .collect();
    let mut turn_ids = HashSet::new();
    turn_ids.insert(turn_id.to_string());
    if let Some(previous) = delivery
        .get("resumeAfterUsageLimit")
        .and_then(|value| value.get("previousTurnIds"))
        .and_then(Value::as_array)
    {
        for item in previous.iter().filter_map(Value::as_str) {
            turn_ids.insert(item.to_string());
        }
    }
    let mut has_reply = false;
    if let Some(idempotency) = state_idempotency(state) {
        for (key, entry) in idempotency {
            let Some(entry) = entry.as_str() else {
                continue;
            };
            if !replies.contains(entry) {
                continue;
            }
            if key.starts_with(auto_prefix) || key.starts_with(failed_prefix) {
                continue;
            }
            let parts: Vec<&str> = key.split(':').collect();
            let segment = if parts.len() >= 2 {
                parts[parts.len() - 2]
            } else {
                ""
            };
            if turn_ids.contains(segment) {
                has_reply = true;
                break;
            }
        }
    }
    Ok(Value::Bool(has_reply))
}

fn op_answers_handled_request(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let failed_prefix = text_field(input, "failedPrefix")?;
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return Ok(Value::Bool(false));
    };
    let recipient = text_of(delivery, "recipientAgentId");
    let deliveries = deliveries_for_agent(state, recipient);
    let position = deliveries
        .iter()
        .position(|candidate| candidate.get("id") == delivery.get("id"));
    let Some(position) = position else {
        return Ok(Value::Bool(false));
    };
    let messages = state_messages(state);
    let messages_by_id: HashMap<&str, &Value> = messages
        .iter()
        .filter_map(|message| {
            message
                .get("id")
                .and_then(Value::as_str)
                .map(|id| (id, message))
        })
        .collect();
    let failed: HashSet<String> = state_idempotency(state)
        .map(|idempotency| {
            idempotency
                .iter()
                .filter(|(key, _)| key.starts_with(failed_prefix))
                .filter_map(|(_, value)| value.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let reply = delivery
        .get("messageId")
        .and_then(Value::as_str)
        .and_then(|id| messages_by_id.get(id).copied());
    let reply_is_teammate = reply
        .and_then(|value| value.as_object())
        .is_some_and(is_teammate_reply);
    if reply.is_none() || !reply_is_teammate || position == 0 {
        return Ok(Value::Bool(false));
    }
    let delivery_turn = delivery.get("turnId").and_then(Value::as_str);
    for earlier in deliveries.iter().take(position) {
        let status = text_of(earlier, "status");
        if status != "completed" {
            continue;
        }
        let Some(turn_id) = earlier.get("turnId").and_then(Value::as_str) else {
            continue;
        };
        if delivery_turn == Some(turn_id) {
            continue;
        }
        let answer = earlier
            .get("messageId")
            .and_then(Value::as_str)
            .and_then(|id| messages_by_id.get(id).copied());
        let Some(answer) = answer else {
            continue;
        };
        let answer_is_answer = answer.as_object().is_some_and(is_answer);
        if !answer_is_answer {
            continue;
        }
        if failed.contains(text_of(answer, "id")) {
            continue;
        }
        let Some(first) = reply else {
            continue;
        };
        let same = first
            .get("sender")
            .and_then(|sender| sender.get("kind"))
            .and_then(Value::as_str)
            == Some("agent")
            && sender_agent_id(first).unwrap_or("") == sender_agent_id(answer).unwrap_or("")
            && answer.get("replyToMessageId") == first.get("replyToMessageId");
        if same {
            return Ok(Value::Bool(true));
        }
    }
    Ok(Value::Bool(false))
}

fn op_has_sent_result_for(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let auto_prefix = text_field(input, "autoPrefix")?;
    let Some(delivery) = delivery_by_id(state, delivery_id) else {
        return Ok(Value::Bool(false));
    };
    let Some(turn_id) = delivery
        .get("turnId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    else {
        return Ok(Value::Bool(false));
    };
    let message_id = text_of(delivery, "messageId");
    let mut turn_ids = vec![turn_id.to_string()];
    if let Some(previous) = delivery
        .get("resumeAfterUsageLimit")
        .and_then(|value| value.get("previousTurnIds"))
        .and_then(Value::as_array)
    {
        for item in previous.iter().filter_map(Value::as_str) {
            turn_ids.push(item.to_string());
        }
    }
    let idempotency = state_idempotency(state);
    let exists = turn_ids.iter().any(|turn| {
        let key = format!("{auto_prefix}{turn}:{message_id}");
        idempotency.is_some_and(|record| record.contains_key(&key))
    });
    Ok(Value::Bool(exists))
}

fn op_turn_query(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let kind = text_field(input, "kind")?;
    let agent_id = text_field(input, "agentId")?;
    let turn_id = text_field(input, "turnId")?;
    let turns = source_turns(state);
    let value = match kind {
        "hasAgentMessageFromTurnTo" | "hasAgentReplyOrRequestFromTurnTo" => {
            let recipient_agent_id = text_field(input, "recipientAgentId")?;
            let turn_request_ids: HashSet<String> =
                string_array(input, "turnRequestIds")?.into_iter().collect();
            let reply_or_request = kind == "hasAgentReplyOrRequestFromTurnTo";
            Value::Bool(agent_message_from_turn_to(
                state,
                agent_id,
                turn_id,
                recipient_agent_id,
                &turn_request_ids,
                |message| {
                    !reply_or_request
                        || message.get("replyToMessageId") != Some(&Value::Null)
                        || message.get("expectsReply") != Some(&Value::Bool(false))
                },
            ))
        }
        "hasReplyFromTurn" => {
            let request_id = text_field(input, "requestId")?;
            let recipient_agent_id = text_field(input, "recipientAgentId")?;
            let result = state_messages(state).iter().any(|message| {
                sender_kind(message) == "agent"
                    && sender_agent_id(message) == Some(agent_id)
                    && message.get("replyToMessageId").and_then(Value::as_str) == Some(request_id)
                    && source_turn_matches(&turns, text_of(message, "id"), turn_id)
                    && deliveries_of_message(state, text_of(message, "id"))
                        .iter()
                        .any(|delivery| {
                            delivery.get("recipientAgentId").and_then(Value::as_str)
                                == Some(recipient_agent_id)
                        })
            });
            Value::Bool(result)
        }
        "sentFromTurn" => {
            let rows = state_messages(state)
                .iter()
                .filter(|message| {
                    sender_kind(message) == "agent"
                        && sender_agent_id(message) == Some(agent_id)
                        && source_turn_matches(&turns, text_of(message, "id"), turn_id)
                })
                .map(|message| {
                    let recipient_ids: Vec<Value> =
                        deliveries_of_message(state, text_of(message, "id"))
                            .into_iter()
                            .map(|delivery| {
                                delivery
                                    .get("recipientAgentId")
                                    .cloned()
                                    .unwrap_or(Value::Null)
                            })
                            .collect();
                    json!({
                        "recipientAgentIds": recipient_ids,
                        "text": message.get("text").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect();
            Value::Array(rows)
        }
        "hasRequestFromTurn" => {
            let result = state_messages(state).iter().any(|message| {
                sender_kind(message) == "agent"
                    && sender_agent_id(message) == Some(agent_id)
                    && message.get("expectsReply") != Some(&Value::Bool(false))
                    && source_turn_matches(&turns, text_of(message, "id"), turn_id)
            });
            Value::Bool(result)
        }
        _ => return Err(invalid()),
    };
    Ok(value)
}

fn reaction_actors_equal(left: &Value, right: &Value) -> bool {
    let left_kind = text_of(left, "kind");
    let right_kind = text_of(right, "kind");
    left_kind == right_kind
        && (left_kind == "user"
            || (right_kind == "agent" && text_of(left, "agentId") == text_of(right, "agentId")))
}

fn compare_reaction_actors(left: &Value, right: &Value) -> i64 {
    let left_kind = left
        .get("actor")
        .map(|actor| text_of(actor, "kind"))
        .unwrap_or("");
    let right_kind = right
        .get("actor")
        .map(|actor| text_of(actor, "kind"))
        .unwrap_or("");
    if left_kind != right_kind {
        return if left_kind == "user" { -1 } else { 1 };
    }
    if left_kind == "user" || right_kind == "user" {
        return 0;
    }
    let left_agent = left
        .get("actor")
        .map(|actor| text_of(actor, "agentId"))
        .unwrap_or("");
    let right_agent = right
        .get("actor")
        .map(|actor| text_of(actor, "agentId"))
        .unwrap_or("");
    match left_agent.cmp(right_agent) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

fn op_reaction_for(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let message_id = text_field(input, "messageId")?;
    let actor = input.get("actor").ok_or_else(invalid)?;
    let emoji = state_reactions(state)
        .iter()
        .find(|reaction| {
            text_of(reaction, "agentId") == agent_id
                && text_of(reaction, "messageId") == message_id
                && reaction
                    .get("actor")
                    .is_some_and(|candidate| reaction_actors_equal(candidate, actor))
        })
        .and_then(|reaction| reaction.get("emoji"))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(emoji)
}

fn op_reactions_for(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<Value>> = HashMap::new();
    for reaction in state_reactions(state) {
        if text_of(reaction, "agentId") != agent_id {
            continue;
        }
        let message_id = text_of(reaction, "messageId").to_string();
        if !groups.contains_key(&message_id) {
            order.push(message_id.clone());
        }
        groups.entry(message_id).or_default().push(json!({
            "emoji": reaction.get("emoji").cloned().unwrap_or(Value::Null),
            "actor": reaction.get("actor").cloned().unwrap_or(Value::Null),
        }));
    }
    let mut out = Vec::new();
    for message_id in order {
        let mut reactions = groups.remove(&message_id).unwrap_or_default();
        reactions.sort_by(|left, right| match compare_reaction_actors(left, right) {
            -1 => Ordering::Less,
            1 => Ordering::Greater,
            _ => Ordering::Equal,
        });
        out.push(json!([message_id, reactions]));
    }
    Ok(Value::Array(out))
}

fn op_unanswered_recipients(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let request_id = text_field(input, "requestId")?;
    let mut out = Vec::new();
    for delivery in state_deliveries(state) {
        if delivery.get("messageId").and_then(Value::as_str) != Some(request_id) {
            continue;
        }
        let status = text_of(delivery, "status");
        if !matches!(status, "failed" | "interrupted" | "cancelled") {
            continue;
        }
        let recipient = text_of(delivery, "recipientAgentId");
        let answered = state_messages(state).iter().any(|message| {
            message.as_object().is_some_and(is_answer)
                && sender_agent_id(message) == Some(recipient)
                && message.get("replyToMessageId").and_then(Value::as_str) == Some(request_id)
        });
        if !answered {
            out.push(Value::String(recipient.to_string()));
        }
    }
    Ok(Value::Array(out))
}

fn op_agents_with_edit_holds(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let held: HashSet<String> = string_array(input, "editHeldIds")?.into_iter().collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for delivery in open_deliveries(state) {
        if delivery.get("status").and_then(Value::as_str) == Some("queued")
            && delivery
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| held.contains(id))
        {
            let agent = text_of(delivery, "recipientAgentId").to_string();
            if seen.insert(agent.clone()) {
                out.push(Value::String(agent));
            }
        }
    }
    Ok(Value::Array(out))
}

fn op_queued_positions(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let pairs: Vec<Value> = queued_position_pairs(state)
        .into_iter()
        .map(|(id, position)| json!([id, position]))
        .collect();
    Ok(Value::Array(pairs))
}

fn op_attachment_paths(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let wanted: HashSet<String> = string_array(input, "attachmentIds")?.into_iter().collect();
    let wanted_count = wanted.len();
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut present: HashSet<String> = HashSet::new();
    let take =
        |item: &Value, entries: &mut Vec<(String, String)>, present: &mut HashSet<String>| {
            let deleted = item
                .get("deletedAt")
                .is_some_and(|value| js_truthy(Some(value)));
            let id = text_of(item, "id");
            if !deleted && wanted.contains(id) && !present.contains(id) {
                present.insert(id.to_string());
                entries.push((id.to_string(), text_of(item, "path").to_string()));
            }
        };
    if let Some(staged) = input.get("stagedEntries").and_then(Value::as_array) {
        for entry in staged {
            let id = text_of(entry, "id").to_string();
            if present.insert(id.clone()) {
                entries.push((id, text_of(entry, "path").to_string()));
            }
        }
    }
    for draft in state
        .get("drafts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        take(draft, &mut entries, &mut present);
    }
    let mut complete = false;
    for message in state_messages(state) {
        if entries.len() == wanted_count {
            complete = true;
            break;
        }
        if let Some(attachments) = message.get("attachments").and_then(Value::as_array) {
            for attachment in attachments {
                take(attachment, &mut entries, &mut present);
            }
        }
        if let Some(voice) = message
            .get("voiceRecording")
            .filter(|value| js_truthy(Some(value)))
        {
            take(voice, &mut entries, &mut present);
        }
    }
    if !complete {
        for item in state_generated(state) {
            take(item, &mut entries, &mut present);
        }
    }
    Ok(Value::Array(
        entries
            .into_iter()
            .map(|(id, path)| json!([id, path]))
            .collect(),
    ))
}

fn mb_utf16_slice(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let end = limit.min(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn op_list_runtime_work(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_ids = string_array(input, "agentIds")?;
    let mut failed_turns: HashMap<String, String> = HashMap::new();
    for entry in array_field(input, "failedTurns")? {
        let pair = entry.as_array().ok_or_else(invalid)?;
        let agent = pair.first().and_then(Value::as_str).ok_or_else(invalid)?;
        let turn = pair.get(1).and_then(Value::as_str).ok_or_else(invalid)?;
        failed_turns.insert(agent.to_string(), turn.to_string());
    }
    let attention_limit = input
        .get("attentionLimit")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let working_limit = input
        .get("workingLimit")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let text_limit = input
        .get("textLimit")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let mut target_agents = Vec::new();
    let mut seen_target = HashSet::new();
    for agent in &agent_ids {
        if seen_target.insert(agent.clone()) {
            target_agents.push(agent.clone());
        }
    }
    let mut candidate_deliveries: Vec<&Value> = Vec::new();
    for agent in &target_agents {
        for delivery in open_deliveries_of(state, agent) {
            if matches!(
                delivery.get("status").and_then(Value::as_str),
                Some("starting") | Some("running")
            ) {
                candidate_deliveries.push(delivery);
            }
        }
    }
    for delivery in state_deliveries(state) {
        if delivery.get("status").and_then(Value::as_str) != Some("failed") {
            continue;
        }
        let recipient = text_of(delivery, "recipientAgentId");
        if !seen_target.contains(recipient) {
            continue;
        }
        let Some(failed_turn) = failed_turns.get(recipient) else {
            continue;
        };
        if delivery.get("turnId").and_then(Value::as_str) == Some(failed_turn.as_str()) {
            candidate_deliveries.push(delivery);
        }
    }
    let mut missing = Vec::new();
    let mut candidates = Vec::new();
    for delivery in candidate_deliveries {
        let message_id = text_of(delivery, "messageId");
        let message = message_by_id(state, message_id);
        let listed_present = message.is_some();
        if !listed_present {
            missing.push(json!([
                delivery.get("id").cloned().unwrap_or(Value::Null),
                message_id
            ]));
        }
        let status = text_of(delivery, "status");
        candidates.push(json!({
            "id": delivery.get("id").cloned().unwrap_or(Value::Null),
            "messageId": delivery.get("messageId").cloned().unwrap_or(Value::Null),
            "agentId": delivery.get("recipientAgentId").cloned().unwrap_or(Value::Null),
            "turnId": delivery.get("turnId").cloned().unwrap_or(Value::Null),
            "status": status,
            "isCurrentFailure": status == "failed",
            "listedPresent": listed_present,
            "welcome": message.and_then(|value| value.get("welcome")) == Some(&Value::Bool(true)),
            "messagePresent": listed_present,
            "messageText": message.and_then(|value| value.get("text")).cloned().unwrap_or(Value::String(String::new())),
            "error": delivery.get("error").cloned().unwrap_or(Value::Null),
        }));
    }
    let mut failed = Vec::new();
    let mut working = Vec::new();
    let mut seen_failed = HashSet::new();
    let mut seen_working = HashSet::new();
    for candidate in &candidates {
        if candidate.get("listedPresent") != Some(&Value::Bool(true))
            || candidate.get("welcome") == Some(&Value::Bool(true))
        {
            continue;
        }
        let agent = text_of(candidate, "agentId").to_string();
        let is_failure = candidate.get("isCurrentFailure") == Some(&Value::Bool(true));
        let seen = if is_failure {
            &mut seen_failed
        } else {
            &mut seen_working
        };
        if seen.contains(&agent) {
            continue;
        }
        seen.insert(agent);
        if is_failure {
            failed.push(candidate.clone());
        } else {
            working.push(candidate.clone());
        }
    }
    let mut selected: Vec<Value> = Vec::new();
    selected.extend(failed.into_iter().take(attention_limit));
    selected.extend(working.into_iter().take(working_limit));
    let mut items = Vec::new();
    let mut error: Option<String> = None;
    for candidate in &selected {
        let message_id = text_of(candidate, "messageId");
        if candidate.get("messagePresent") != Some(&Value::Bool(true)) {
            error = Some(format!("Mailbox message is missing: {message_id}"));
            break;
        }
        let status = text_of(candidate, "status");
        if !matches!(status, "starting" | "running" | "failed") {
            error = Some(format!(
                "Mailbox runtime delivery has an invalid status: {status}"
            ));
            break;
        }
        let text = mb_utf16_slice(text_of(candidate, "messageText"), text_limit);
        let error_text = candidate
            .get("error")
            .and_then(Value::as_str)
            .map(|value| mb_utf16_slice(value, text_limit));
        items.push(json!({
            "id": candidate.get("id").cloned().unwrap_or(Value::Null),
            "agentId": candidate.get("agentId").cloned().unwrap_or(Value::Null),
            "turnId": candidate.get("turnId").cloned().unwrap_or(Value::Null),
            "status": status,
            "text": text,
            "error": error_text.map_or(Value::Null, Value::String),
        }));
    }
    Ok(json!({
        "error": error.map_or(Value::Null, Value::String),
        "items": items,
        "missing": missing,
    }))
}

fn has_agent_message_from_turn_to_pure(
    state: &Value,
    agent_id: &str,
    turn_id: &str,
    recipient_agent_id: &str,
    turn_request_ids: &HashSet<String>,
    reply_or_request: bool,
) -> bool {
    agent_message_from_turn_to(
        state,
        agent_id,
        turn_id,
        recipient_agent_id,
        turn_request_ids,
        |message| {
            !reply_or_request
                || message.get("replyToMessageId") != Some(&Value::Null)
                || message.get("expectsReply") != Some(&Value::Bool(false))
        },
    )
}

fn op_answered_in_report_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    let request_id = text_field(input, "requestId")?;
    let requester = message_by_id(state, request_id)
        .filter(|message| sender_kind(message) == "agent")
        .and_then(sender_agent_id)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let mut answered = false;
    if requester.is_some() {
        for delivery in state_deliveries(state) {
            if delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id) {
                continue;
            }
            if delivery.get("status").and_then(Value::as_str) != Some("completed") {
                continue;
            }
            let Some(turn_id) = delivery.get("turnId").and_then(Value::as_str) else {
                continue;
            };
            let report = delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|message_id| message_by_id(state, message_id));
            let report_matches = report.is_some_and(|report| {
                report.get("senderTaskId").and_then(Value::as_str) == Some(task_id)
                    && report
                        .get("heldRequestIds")
                        .and_then(Value::as_array)
                        .is_some_and(|items| {
                            items.iter().any(|item| item.as_str() == Some(request_id))
                        })
            });
            if !report_matches {
                continue;
            }
            let turn_request_ids: HashSet<String> = state_deliveries(state)
                .iter()
                .filter(|candidate| {
                    candidate.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
                        && candidate.get("turnId").and_then(Value::as_str) == Some(turn_id)
                })
                .filter_map(|candidate| {
                    candidate
                        .get("messageId")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect();
            if has_agent_message_from_turn_to_pure(
                state,
                agent_id,
                turn_id,
                requester.as_deref().unwrap_or(""),
                &turn_request_ids,
                false,
            ) {
                answered = true;
                break;
            }
        }
    }
    Ok(Value::Bool(answered))
}

fn conversation_entry(message: &Value, agent_id: &str, deliveries: &[&Value]) -> Value {
    let record = match message.as_object() {
        Some(record) => record,
        None => return Value::Null,
    };
    let channel_truthy = match record.get("channelId") {
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Null) | None => false,
        _ => true,
    };
    if channel_truthy {
        return Value::Null;
    }
    if record
        .get("messaging")
        .is_some_and(|value| !value.is_null())
    {
        return Value::Null;
    }
    let own_message = sender_kind(message) == "agent" && sender_agent_id(message) == Some(agent_id);
    let has_task = record.get("taskId").is_some_and(|value| {
        !value.is_null() && value.as_str().is_none_or(|text| !text.is_empty())
    });
    if has_task
        && (!own_message
            || !deliveries.iter().any(|delivery| {
                delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id)
            }))
    {
        return Value::Null;
    }
    let has_return_or_sender_task = record
        .get("messagingReturn")
        .is_some_and(|value| !value.is_null())
        || record
            .get("senderTaskId")
            .is_some_and(|value| !value.is_null());
    if has_return_or_sender_task && own_message {
        return Value::Null;
    }
    let counted: Vec<Value> = if own_message {
        deliveries
            .iter()
            .map(|delivery| (*delivery).clone())
            .collect()
    } else {
        deliveries
            .iter()
            .filter(|delivery| {
                delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
            })
            .map(|delivery| (*delivery).clone())
            .collect()
    };
    if !own_message && counted.is_empty() {
        return Value::Null;
    }
    json!({
        "message": message,
        "ownMessage": own_message,
        "counted": counted,
    })
}

fn conversation_entries(
    state: &Value,
    agent_id: &str,
    deliveries: &HashMap<&str, Vec<&Value>>,
) -> Vec<(usize, Value)> {
    let mut out = Vec::new();
    for (index, message) in state_messages(state).iter().enumerate() {
        let rows = deliveries
            .get(text_of(message, "id"))
            .map_or(&[][..], Vec::as_slice);
        let entry = conversation_entry(message, agent_id, rows);
        if !entry.is_null() {
            out.push((index, entry));
        }
    }
    out
}

fn conversation_time(entry: &Value) -> String {
    let own = entry.get("ownMessage") == Some(&Value::Bool(true));
    let created = entry
        .get("message")
        .and_then(|message| message.get("createdAt"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if own {
        created
    } else {
        entry
            .get("counted")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|first| first.get("steeredAt"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or(created)
    }
}

fn op_conversation_select(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let limit = input.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
    let from_created_at = input.get("fromCreatedAt").and_then(Value::as_str);
    let by_message = deliveries_by_message(state);
    let entries = conversation_entries(state, agent_id, &by_message);
    let mut selected_indices: Vec<usize> = Vec::new();
    let mut completed = 0.0;
    for (position, entry) in entries.iter().enumerate().rev() {
        let value = &entry.1;
        let active = value
            .get("counted")
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().any(is_active_delivery));
        let before = from_created_at.is_some_and(|from| conversation_time(value).as_str() < from);
        if !active && before {
            continue;
        }
        if !active && completed >= limit {
            continue;
        }
        selected_indices.push(position);
        if !active {
            completed += 1.0;
        }
    }
    selected_indices.reverse();
    let mut messages = Vec::new();
    let mut rows = Vec::new();
    for index in selected_indices {
        let entry = &entries[index].1;
        let message = entry.get("message").cloned().unwrap_or(Value::Null);
        let message_id = text_of(&message, "id").to_string();
        let deliveries: Vec<Value> = by_message
            .get(message_id.as_str())
            .into_iter()
            .flatten()
            .map(|delivery| (*delivery).clone())
            .collect();
        messages.push(message);
        rows.push(json!([message_id, deliveries]));
    }
    Ok(json!({ "messages": messages, "rows": rows }))
}

fn conversation_format_value(
    agent_id: &str,
    messages: &[Value],
    deliveries: &[Value],
    positions: &HashMap<String, f64>,
    turn_ids: &HashMap<String, String>,
    statuses: &HashMap<String, String>,
) -> Value {
    let mut deliveries_by_message: HashMap<String, Vec<Value>> = HashMap::new();
    for delivery in deliveries {
        if let Some(message_id) = delivery.get("messageId").and_then(Value::as_str) {
            deliveries_by_message
                .entry(message_id.to_string())
                .or_default()
                .push(delivery.clone());
        }
    }
    let mut formatted: Vec<Value> = Vec::new();
    for message in messages {
        let message_id = text_of(message, "id");
        let rows = deliveries_by_message
            .get(message_id)
            .cloned()
            .unwrap_or_default();
        let sender = sender_kind(message);
        let sender_agent = sender_agent_id(message).unwrap_or("");
        let only_to_self = !rows.is_empty()
            && rows.iter().all(|delivery| {
                delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
            });
        let outgoing = sender == "agent" && sender_agent == agent_id && !only_to_self;
        let message_text = message.get("text").cloned().unwrap_or(Value::Null);
        let message_reply = message
            .get("replyToMessageId")
            .cloned()
            .unwrap_or(Value::Null);
        let recipient_ids: Vec<Value> = rows
            .iter()
            .map(|delivery| {
                delivery
                    .get("recipientAgentId")
                    .cloned()
                    .unwrap_or(Value::Null)
            })
            .collect();
        let expects_reply_false = message.get("expectsReply") == Some(&Value::Bool(false));
        if outgoing {
            let mut outbox = Map::new();
            outbox.insert(
                "id".to_string(),
                Value::String(format!("outbox-{message_id}")),
            );
            if let Some(turn) = turn_ids.get(message_id) {
                outbox.insert("turnId".to_string(), Value::String(turn.clone()));
            }
            outbox.insert("author".to_string(), Value::String("system".to_string()));
            outbox.insert("source".to_string(), Value::String("system".to_string()));
            outbox.insert("text".to_string(), message_text.clone());
            outbox.insert("attachments".to_string(), attachments_summary(message));
            outbox.insert("replyToMessageId".to_string(), message_reply.clone());
            let mut exchange = Map::new();
            exchange.insert(
                "direction".to_string(),
                Value::String("outgoing".to_string()),
            );
            exchange.insert(
                "messageId".to_string(),
                Value::String(message_id.to_string()),
            );
            exchange.insert(
                "senderAgentId".to_string(),
                Value::String(agent_id.to_string()),
            );
            exchange.insert(
                "recipientAgentIds".to_string(),
                Value::Array(recipient_ids.clone()),
            );
            exchange.insert("replyToMessageId".to_string(), message_reply.clone());
            if expects_reply_false {
                exchange.insert("expectsReply".to_string(), Value::Bool(false));
            }
            let mut exchange_deliveries = Vec::new();
            for item in &rows {
                let public = public_delivery(item, positions, message);
                let id = public.get("id").cloned().unwrap_or(Value::Null);
                let id_text = public.get("id").and_then(Value::as_str).unwrap_or("");
                let status = statuses
                    .get(id_text)
                    .map(|value| Value::String(value.clone()))
                    .unwrap_or_else(|| public.get("status").cloned().unwrap_or(Value::Null));
                let mut entry = Map::new();
                entry.insert("id".to_string(), id);
                entry.insert(
                    "recipientAgentId".to_string(),
                    public
                        .get("recipientAgentId")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                entry.insert("status".to_string(), status);
                entry.insert(
                    "position".to_string(),
                    public.get("position").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "error".to_string(),
                    public.get("error").cloned().unwrap_or(Value::Null),
                );
                exchange_deliveries.push(Value::Object(entry));
            }
            exchange.insert("deliveries".to_string(), Value::Array(exchange_deliveries));
            outbox.insert("exchange".to_string(), Value::Object(exchange));
            outbox.insert(
                "createdAt".to_string(),
                message.get("createdAt").cloned().unwrap_or(Value::Null),
            );
            outbox.insert("status".to_string(), Value::String("completed".to_string()));
            outbox.insert(
                "itemType".to_string(),
                Value::String("agent-exchange".to_string()),
            );
            formatted.push(Value::Object(outbox));
        }
        for stored_delivery in &rows {
            if stored_delivery
                .get("recipientAgentId")
                .and_then(Value::as_str)
                != Some(agent_id)
            {
                continue;
            }
            let delivery = public_delivery(stored_delivery, positions, message);
            let mut row = Map::new();
            row.insert(
                "id".to_string(),
                delivery.get("id").cloned().unwrap_or(Value::Null),
            );
            let turn_id = stored_delivery
                .get("planContinuation")
                .and_then(|item| item.get("turnIds"))
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    stored_delivery
                        .get("resumeAfterUsageLimit")
                        .and_then(|item| item.get("previousTurnIds"))
                        .and_then(Value::as_array)
                        .and_then(|items| items.first())
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .or_else(|| {
                    stored_delivery
                        .get("turnId")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            if let Some(turn_id) = turn_id {
                row.insert("turnId".to_string(), Value::String(turn_id));
            }
            row.insert(
                "author".to_string(),
                Value::String(if sender == "agent" { "agent" } else { "user" }.to_string()),
            );
            row.insert(
                "source".to_string(),
                Value::String(
                    if sender == "agent" {
                        "agent"
                    } else if sender == "routine" {
                        "routine"
                    } else {
                        "user"
                    }
                    .to_string(),
                ),
            );
            row.insert("text".to_string(), message_text.clone());
            if sender == "agent" {
                row.insert(
                    "senderAgentId".to_string(),
                    message
                        .get("sender")
                        .and_then(|sender| sender.get("agentId"))
                        .cloned()
                        .unwrap_or(Value::Null),
                );
            }
            if let Some(member) = message
                .get("senderMember")
                .filter(|item| js_truthy(Some(item)))
            {
                row.insert("senderMember".to_string(), member.clone());
            }
            row.insert("attachments".to_string(), attachments_summary(message));
            if let Some(voice) = message
                .get("voiceRecording")
                .filter(|item| js_truthy(Some(item)))
                && !js_truthy(voice.get("deletedAt"))
            {
                row.insert("voiceRecording".to_string(), attachment_summary(voice));
            }
            row.insert("replyToMessageId".to_string(), message_reply.clone());
            let delivery_id = delivery.get("id").cloned().unwrap_or(Value::Null);
            let delivery_status = delivery.get("status").cloned().unwrap_or(Value::Null);
            let delivery_position = delivery.get("position").cloned().unwrap_or(Value::Null);
            let mut delivery_ref = Map::new();
            delivery_ref.insert("id".to_string(), delivery_id.clone());
            delivery_ref.insert("status".to_string(), delivery_status.clone());
            delivery_ref.insert("position".to_string(), delivery_position.clone());
            row.insert("delivery".to_string(), Value::Object(delivery_ref));
            if sender == "agent" {
                let mut exchange = Map::new();
                exchange.insert(
                    "direction".to_string(),
                    Value::String("incoming".to_string()),
                );
                exchange.insert(
                    "messageId".to_string(),
                    Value::String(message_id.to_string()),
                );
                exchange.insert(
                    "senderAgentId".to_string(),
                    message
                        .get("sender")
                        .and_then(|sender| sender.get("agentId"))
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                exchange.insert(
                    "recipientAgentIds".to_string(),
                    Value::Array(recipient_ids.clone()),
                );
                exchange.insert("replyToMessageId".to_string(), message_reply.clone());
                if expects_reply_false {
                    exchange.insert("expectsReply".to_string(), Value::Bool(false));
                }
                if let Some(sender_task) = message
                    .get("senderTaskId")
                    .filter(|item| js_truthy(Some(item)))
                {
                    exchange.insert("senderTaskId".to_string(), sender_task.clone());
                }
                let mut exchange_deliveries = Vec::new();
                for item in &rows {
                    let public = public_delivery(item, positions, message);
                    let mut entry = Map::new();
                    entry.insert(
                        "id".to_string(),
                        public.get("id").cloned().unwrap_or(Value::Null),
                    );
                    entry.insert(
                        "recipientAgentId".to_string(),
                        public
                            .get("recipientAgentId")
                            .cloned()
                            .unwrap_or(Value::Null),
                    );
                    entry.insert(
                        "status".to_string(),
                        public.get("status").cloned().unwrap_or(Value::Null),
                    );
                    entry.insert(
                        "position".to_string(),
                        public.get("position").cloned().unwrap_or(Value::Null),
                    );
                    entry.insert(
                        "error".to_string(),
                        public.get("error").cloned().unwrap_or(Value::Null),
                    );
                    exchange_deliveries.push(Value::Object(entry));
                }
                exchange.insert("deliveries".to_string(), Value::Array(exchange_deliveries));
                row.insert("exchange".to_string(), Value::Object(exchange));
            }
            if sender == "routine" {
                let sender_value = message.get("sender").cloned().unwrap_or(Value::Null);
                let mut routine = Map::new();
                routine.insert(
                    "routineId".to_string(),
                    sender_value
                        .get("routineId")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                routine.insert(
                    "runId".to_string(),
                    sender_value.get("runId").cloned().unwrap_or(Value::Null),
                );
                routine.insert(
                    "name".to_string(),
                    sender_value
                        .get("routineName")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                routine.insert(
                    "scheduledFor".to_string(),
                    sender_value
                        .get("scheduledFor")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                row.insert("routine".to_string(), Value::Object(routine));
            }
            let created_at = match stored_delivery.get("steeredAt") {
                Some(Value::Null) | None => {
                    message.get("createdAt").cloned().unwrap_or(Value::Null)
                }
                Some(value) => value.clone(),
            };
            row.insert("createdAt".to_string(), created_at);
            if stored_delivery.get("steeredAt").is_some() {
                row.insert("steered".to_string(), Value::Bool(true));
            }
            let status_after = delivery.get("status").and_then(Value::as_str).unwrap_or("");
            row.insert(
                "status".to_string(),
                Value::String(
                    if status_after == "failed" {
                        "failed"
                    } else {
                        "completed"
                    }
                    .to_string(),
                ),
            );
            if sender == "agent" {
                row.insert(
                    "itemType".to_string(),
                    Value::String("agent-exchange".to_string()),
                );
            } else if sender == "routine" {
                row.insert("itemType".to_string(), Value::String("routine".to_string()));
            } else if js_truthy(message.get("welcome")) {
                row.insert(
                    "itemType".to_string(),
                    Value::String("agent_welcome".to_string()),
                );
            }
            formatted.push(Value::Object(row));
        }
    }
    Value::Array(formatted)
}

fn op_conversation_format(input: &Map<String, Value>) -> Result<Value, String> {
    let state = input.get("state").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let message_ids = string_array(input, "messageIds")?;
    let mut statuses: HashMap<String, String> = HashMap::new();
    for entry in array_field(input, "statuses")? {
        let pair = entry.as_array().ok_or_else(invalid)?;
        let id = pair.first().and_then(Value::as_str).ok_or_else(invalid)?;
        let status = pair.get(1).and_then(Value::as_str).ok_or_else(invalid)?;
        statuses.insert(id.to_string(), status.to_string());
    }
    let mut messages = Vec::new();
    let mut deliveries = Vec::new();
    let by_id = messages_by_id(state);
    let by_message = deliveries_by_message(state);
    for message_id in &message_ids {
        messages.push(by_id.get(message_id.as_str()).map_or(Value::Null, |message| (*message).clone()));
        for delivery in by_message.get(message_id.as_str()).into_iter().flatten() {
            deliveries.push((*delivery).clone());
        }
    }
    let positions = queued_positions(open_deliveries(state));
    let turns = source_turns(state);
    let turn_ids: HashMap<String, String> = turns
        .into_iter()
        .filter_map(|(message_id, turn)| turn.map(|value| (message_id, value)))
        .collect();
    Ok(conversation_format_value(
        agent_id,
        &messages,
        &deliveries,
        &positions,
        &turn_ids,
        &statuses,
    ))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let op = op.strip_prefix("mailboxLogic.").ok_or_else(invalid)?;
    let value = match op {
        "receipt" => op_receipt(input)?,
        "nextQueueOrder" => op_next_queue_order(input)?,
        "receiptForKey" => op_receipt_for_key(input)?,
        "taskIdForKey" => op_task_id_for_key(input)?,
        "deliveryForKey" => op_delivery_for_key(input)?,
        "messagingOrigin" => op_messaging_origin(input)?,
        "pendingMessagingReturns" => op_pending_messaging_returns(input)?,
        "stillWorkingRecipients" => op_still_working_recipients(input)?,
        "answeredRequest" => op_answered_request(input)?,
        "nextQueued" => op_next_queued(input)?,
        "repliesToStartWith" => op_replies_to_start_with(input)?,
        "userMessagesToStartWith" => op_user_messages_to_start_with(input)?,
        "ownTaskReportsToStartWith" => op_own_task_reports_to_start_with(input)?,
        "planContinuationsToStartWith" => op_plan_continuations_to_start_with(input)?,
        "answerReturn" => op_answer_return(input)?,
        "answerTaskId" => op_answer_task_id(input)?,
        "sideThreadWaits" => op_side_thread_waits(input)?,
        "unresolvedMessagingDeliveries" => op_unresolved_messaging_deliveries(input)?,
        "queuedExecutionDeliveryIds" => op_queued_execution_delivery_ids(input)?,
        "openWelcomeDelivery" => op_open_welcome_delivery(input)?,
        "isWelcomeDelivery" => op_is_welcome_delivery(input)?,
        "isAgentSetupDelivery" => op_is_agent_setup_delivery(input)?,
        "taskIdForDelivery" => op_task_id_for_delivery(input)?,
        "laneIdForDelivery" => op_lane_id_for_delivery(input)?,
        "channelLanes" => op_channel_lanes(input)?,
        "sideLanes" => op_side_lanes(input)?,
        "laneActive" => op_lane_active(input)?,
        "laneRunningTurnIds" => op_lane_running_turn_ids(input)?,
        "laneQueuedIds" => op_lane_queued_ids(input)?,
        "queuedTaskIds" => op_queued_task_ids(input)?,
        "queuedTaskMessages" => op_queued_task_messages(input)?,
        "taskBusy" => op_task_busy(input)?,
        "taskAwaitsAgent" => op_task_awaits_agent(input)?,
        "awaitsTeammate" => op_awaits_teammate(input)?,
        "teammateStillWorks" => op_teammate_still_works(input)?,
        "unfinishedTaskDeliveries" => op_unfinished_task_deliveries(input)?,
        "senderAgentIdsForRecipient" => op_sender_agent_ids_for_recipient(input)?,
        "routineSql" => op_routine_sql(input)?,
        "routineCreatePlan" => op_routine_create_plan(input)?,
        "routineUpdatePlan" => op_routine_update_plan(input)?,
        "routineSavePlan" => op_routine_save_plan(input)?,
        "routineSkippedRowsBefore" => op_routine_skipped_rows_before(input)?,
        "routineExtendSkippedPlan" => op_routine_extend_skipped_plan(input)?,
        "routineRecordMissedPlan" => op_routine_record_missed_plan(input)?,
        "routineImportPlan" => op_routine_import_plan(input)?,
        "routineDeletePlan" => op_routine_delete_plan(input)?,
        "routineAdvancePlan" => op_routine_advance_plan(input)?,
        "routineCompletePlan" => op_routine_complete_plan(input)?,
        "routinePausedPlan" => op_routine_paused_plan(input)?,
        "routineWebhookRunPlan" => op_routine_webhook_run_plan(input)?,
        "routineRunCreatePlan" => op_routine_run_create_plan(input)?,
        "routineRunUpdatePlan" => op_routine_run_update_plan(input)?,
        "routineSkipDecide" => op_routine_skip_decide(input)?,
        "routineSettleOnce" => op_routine_settle_once(input)?,
        "lanePairs" => op_lane_pairs(input)?,
        "providerPairs" => op_provider_pairs(input)?,
        "enqueueValidate" => op_enqueue_validate(input)?,
        "enqueueBuild" => op_enqueue_build(input)?,
        "channelAttachmentsValidate" => op_channel_attachments_validate(input)?,
        "channelAttachmentsBuild" => op_channel_attachments_build(input)?,
        "queuedEditValidate" => op_queued_edit_validate(input)?,
        "queuedEditApply" => op_queued_edit_apply(input)?,
        "retainQueueEditPlan" => op_retain_queue_edit_plan(input)?,
        "failedRequestPlan" => op_failed_request_plan(input)?,
        "returnTaskAnswersPlan" => op_return_task_answers_plan(input)?,
        "moveToTaskPlan" => op_move_to_task_plan(input)?,
        "reorderQueuePlan" => op_reorder_queue_plan(input)?,
        "markContinuationRecapsSent" => op_mark_continuation_recaps_sent(input)?,
        "settlePlanContinuations" => op_settle_plan_continuations(input)?,
        "hasUnfinishedDelivery" => op_has_unfinished_delivery(input)?,
        "hasUnfinishedDeliveryOutsideTasks" => op_has_unfinished_delivery_outside_tasks(input)?,
        "hasQueuedDelivery" => op_has_queued_delivery(input)?,
        "hasStartedDelivery" => op_has_started_delivery(input)?,
        "unresolvedAgentIds" => op_unresolved_agent_ids(input)?,
        "unresolvedDeliveries" => op_unresolved_deliveries(input)?,
        "queuedDeliveryIds" => op_queued_delivery_ids(input)?,
        "reactionApply" => op_reaction_apply(input)?,
        "listStoredFiles" => op_list_stored_files(input)?,
        "queueList" => op_queue_list(input)?,
        "queueActiveList" => op_queue_active_list(input)?,
        "queueRoutineList" => op_queue_routine_list(input)?,
        "taskWorkView" => op_task_work_view(input)?,
        "taskRequesterIds" => op_task_requester_ids(input)?,
        "openTeammateRequestIds" => op_open_teammate_request_ids(input)?,
        "requestsHeldByTask" => op_requests_held_by_task(input)?,
        "openRequestsHeldByTask" => op_open_requests_held_by_task(input)?,
        "heldRequestIdsOf" => op_held_request_ids_of(input)?,
        "requestSenderAgentId" => op_request_sender_agent_id(input)?,
        "joinsRunningTurn" => op_joins_running_turn(input)?,
        "getDelivery" => op_get_delivery(input)?,
        "deliveryForProviderMessage" => op_delivery_for_provider_message(input)?,
        "deliveryForMessage" => op_delivery_for_message(input)?,
        "steeredIntoOtherWork" => op_steered_into_other_work(input)?,
        "findDeliveryByTurn" => op_find_delivery_by_turn(input)?,
        "messagingRequestOrigin" => op_messaging_request_origin(input)?,
        "answersMessagingRequest" => op_answers_messaging_request(input)?,
        "turnServesExternalChat" => op_turn_serves_external_chat(input)?,
        "findDeliveriesByTurn" => op_find_deliveries_by_turn(input)?,
        "failedDeliveriesOfTurn" => op_failed_deliveries_of_turn(input)?,
        "completedDeliveriesOfTurn" => op_completed_deliveries_of_turn(input)?,
        "startingDeliveryForAgent" => op_starting_delivery_for_agent(input)?,
        "startingDeliveriesForAgent" => op_starting_deliveries_for_agent(input)?,
        "chainOriginAgentId" => op_chain_origin_agent_id(input)?,
        "replyReferenceMessageId" => op_reply_reference_message_id(input)?,
        "answersRequestOf" => op_answers_request_of(input)?,
        "routineDeliveryOfRequest" => op_routine_delivery_of_request(input)?,
        "userRequestOfReply" => op_user_request_of_reply(input)?,
        "followsUpOwnAnswer" => op_follows_up_own_answer(input)?,
        "ownRequestOfResult" => op_own_request_of_result(input)?,
        "expectsReply" => op_expects_reply(input)?,
        "senderMember" => op_sender_member(input)?,
        "requesterIds" => op_requester_ids(input)?,
        "hasReplyFrom" => op_has_reply_from(input)?,
        "isFirstRequestSinceAsked" => op_is_first_request_since_asked(input)?,
        "hasOwnReplyFrom" => op_has_own_reply_from(input)?,
        "answersHandledRequest" => op_answers_handled_request(input)?,
        "hasSentResultFor" => op_has_sent_result_for(input)?,
        "turnQuery" => op_turn_query(input)?,
        "routineRunTurns" => op_routine_run_turns(input)?,
        "reactionFor" => op_reaction_for(input)?,
        "reactionsFor" => op_reactions_for(input)?,
        "unansweredRecipients" => op_unanswered_recipients(input)?,
        "agentsWithEditHolds" => op_agents_with_edit_holds(input)?,
        "queuedPositions" => op_queued_positions(input)?,
        "attachmentPaths" => op_attachment_paths(input)?,
        "listRuntimeWork" => op_list_runtime_work(input)?,
        "answeredInReportTurn" => op_answered_in_report_turn(input)?,
        "awaitedCandidates" => op_awaited_candidates(input)?,
        "conversationSelect" => op_conversation_select(input)?,
        "conversationFormat" => op_conversation_format(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
