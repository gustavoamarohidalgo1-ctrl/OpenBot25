use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn is_upper_alnum(ch: char) -> bool {
    ch.is_ascii_uppercase() || ch.is_ascii_digit()
}

fn scan_upper_id(bytes: &[char], start: usize) -> Option<usize> {
    let mut end = start;
    while end < bytes.len() && is_upper_alnum(bytes[end]) {
        end += 1;
    }
    if end > start { Some(end) } else { None }
}

fn read_label(bytes: &[char], start: usize) -> Option<(String, usize)> {
    if start >= bytes.len() || bytes[start] != '|' {
        return Some((String::new(), start));
    }
    let mut end = start + 1;
    while end < bytes.len() && bytes[end] != '>' {
        end += 1;
    }
    if end >= bytes.len() {
        return None;
    }
    let label: String = bytes[start + 1..end].iter().collect();
    Some((label, end))
}

fn plain_text_value(text: &str, bot_user_id: &str) -> String {
    let bot_mention = format!("<@{bot_user_id}>");
    let without_bot = text.replace(&bot_mention, "");
    let step = replace_user_mentions(&without_bot);
    let step = replace_subteams(&step);
    let step = replace_channels(&step);
    let step = replace_broadcasts(&step);
    let step = replace_mailto(&step);
    let step = replace_links(&step);
    let step = step
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    trim_js_ascii(&step).to_string()
}

fn replace_user_mentions(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<'
            && index + 1 < bytes.len()
            && bytes[index + 1] == '@'
            && let Some(end) = scan_upper_id(&bytes, index + 2)
        {
            let id: String = bytes[index + 2..end].iter().collect();
            let after = if end < bytes.len() && bytes[end] == '>' {
                Some(end)
            } else if end < bytes.len() && bytes[end] == '|' {
                read_label(&bytes, end).map(|(_, label_end)| label_end)
            } else {
                None
            };
            if let Some(close) = after
                && close < bytes.len()
                && bytes[close] == '>'
            {
                out.push('@');
                out.push_str(&id);
                index = close + 1;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn replace_subteams(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' && text_at(&bytes, index, "<!subteam^") {
            let id_start = index + "<!subteam^".chars().count();
            if let Some(end) = scan_upper_id(&bytes, id_start) {
                let id: String = bytes[id_start..end].iter().collect();
                let mut close: Option<usize> = None;
                let mut replacement = format!("@group:{id}");
                if end < bytes.len() && bytes[end] == '>' {
                    close = Some(end);
                } else if end < bytes.len()
                    && bytes[end] == '|'
                    && let Some((label, label_end)) = read_label(&bytes, end)
                    && label_end < bytes.len()
                    && bytes[label_end] == '>'
                {
                    close = Some(label_end);
                    if !label.is_empty() {
                        replacement = label;
                    }
                }
                if let Some(close_index) = close {
                    out.push_str(&replacement);
                    index = close_index + 1;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn text_at(bytes: &[char], start: usize, needle: &str) -> bool {
    let needle_chars: Vec<char> = needle.chars().collect();
    start + needle_chars.len() <= bytes.len()
        && bytes[start..start + needle_chars.len()] == needle_chars[..]
}

fn replace_channels(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<'
            && index + 1 < bytes.len()
            && bytes[index + 1] == '#'
            && let Some(end) = scan_upper_id(&bytes, index + 2)
            && end < bytes.len()
            && bytes[end] == '|'
            && let Some((label, label_end)) = read_label(&bytes, end)
            && label_end < bytes.len()
            && bytes[label_end] == '>'
        {
            out.push('#');
            out.push_str(&label);
            index = label_end + 1;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn replace_broadcasts(text: &str) -> String {
    text.replace("<!here>", "@here")
        .replace("<!channel>", "@channel")
        .replace("<!everyone>", "@everyone")
}

fn replace_mailto(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' && text_at(&bytes, index, "<mailto:") {
            let start = index + "<mailto:".len();
            let mut scan = start;
            while scan < bytes.len() && bytes[scan] != '|' && bytes[scan] != '>' {
                scan += 1;
            }
            if scan > start && scan < bytes.len() && bytes[scan] == '>' {
                let address: String = bytes[start..scan].iter().collect();
                out.push_str(&address);
                index = scan + 1;
                continue;
            }
            if scan > start
                && scan < bytes.len()
                && bytes[scan] == '|'
                && let Some((label, label_end)) = read_label(&bytes, scan)
                && label_end < bytes.len()
                && bytes[label_end] == '>'
            {
                let address: String = bytes[start..scan].iter().collect();
                if label == address {
                    out.push_str(&address);
                } else {
                    out.push_str(&format!("{label} ({address})"));
                }
                index = label_end + 1;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn replace_links(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' {
            let rest: String = bytes[index..].iter().take(9).collect();
            if rest.starts_with("<http://") || rest.starts_with("<https://") {
                let url_start = index + 1;
                let mut scan = url_start;
                while scan < bytes.len() && bytes[scan] != '|' && bytes[scan] != '>' {
                    scan += 1;
                }
                if scan > url_start && scan < bytes.len() && bytes[scan] == '>' {
                    let url: String = bytes[url_start..scan].iter().collect();
                    out.push_str(&url);
                    index = scan + 1;
                    continue;
                }
                if scan > url_start
                    && scan < bytes.len()
                    && bytes[scan] == '|'
                    && let Some((label, label_end)) = read_label(&bytes, scan)
                    && label_end < bytes.len()
                    && bytes[label_end] == '>'
                {
                    let url: String = bytes[url_start..scan].iter().collect();
                    out.push_str(&format!("{label} ({url})"));
                    index = label_end + 1;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn plain_text(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let bot_user_id = string_field(request, "botUserId")?;
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        Value::String(plain_text_value(&text, &bot_user_id)),
    );
    Ok(Value::Object(result))
}

fn mention_ids(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let bot_user_id = string_field(request, "botUserId")?;
    let bytes: Vec<char> = text.chars().collect();
    let mut ids: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<'
            && index + 1 < bytes.len()
            && bytes[index + 1] == '@'
            && let Some(end) = scan_upper_id(&bytes, index + 2)
        {
            let id: String = bytes[index + 2..end].iter().collect();
            let valid = (end < bytes.len() && bytes[end] == '>')
                || (end < bytes.len()
                    && bytes[end] == '|'
                    && read_label(&bytes, end).is_some_and(|(_, label_end)| {
                        label_end < bytes.len() && bytes[label_end] == '>'
                    }));
            if valid && !id.is_empty() && id != bot_user_id && !ids.contains(&id) {
                ids.push(id);
            }
        }
        index += 1;
    }
    let mut result = Map::new();
    result.insert(
        "ids".to_string(),
        Value::Array(ids.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn attached_files_text(request: &Value) -> Result<Value, String> {
    let raw = match request.get("files") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut names: Vec<String> = Vec::new();
    for item in &raw {
        let record = match item {
            Value::Object(record) => record,
            _ => continue,
        };
        for field in ["name", "title", "id"] {
            let candidate = match record.get(field) {
                Some(Value::String(text)) => text.clone(),
                _ => continue,
            };
            let cleaned = candidate
                .split(['\r', '\n'])
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let trimmed = trim_js_ascii(&cleaned);
            if !trimmed.is_empty() {
                names.push(trimmed.to_string());
                break;
            }
        }
    }
    let text = if names.is_empty() {
        String::new()
    } else {
        format!("(Attached files: {})", names.join(", "))
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn temporary_lookup(request: &Value) -> Result<Value, String> {
    let kind = string_field(request, "kind")?;
    let code = nullable_string_field(request, "code")?;
    let temporary = if kind == "connection" {
        false
    } else if kind != "api" || code.is_none() {
        true
    } else {
        let value = code.as_deref().unwrap_or("");
        value.starts_with("http_")
            || matches!(
                value,
                "ratelimited"
                    | "internal_error"
                    | "fatal_error"
                    | "service_unavailable"
                    | "request_timeout"
            )
    };
    let mut result = Map::new();
    result.insert("temporary".to_string(), Value::Bool(temporary));
    Ok(Value::Object(result))
}

fn author_name(request: &Value) -> Result<Value, String> {
    let user_id = string_field(request, "userId")?;
    let candidates = [
        nullable_string_field(request, "displayName")?,
        nullable_string_field(request, "realName")?,
        nullable_string_field(request, "userRealName")?,
        nullable_string_field(request, "userName")?,
    ];
    let mut name = user_id;
    for candidate in candidates.iter().flatten() {
        let trimmed = trim_js_ascii(candidate);
        if !trimmed.is_empty() {
            name = trimmed.to_string();
            break;
        }
    }
    let mut result = Map::new();
    result.insert("name".to_string(), Value::String(name));
    Ok(Value::Object(result))
}

fn place_name(request: &Value) -> Result<Value, String> {
    let channel_id = string_field(request, "channelId")?;
    let channel_name = nullable_string_field(request, "channelName")?;
    let name = match channel_name {
        Some(value) => format!("#{value}"),
        None => channel_id,
    };
    let mut result = Map::new();
    result.insert("name".to_string(), Value::String(name));
    Ok(Value::Object(result))
}

fn author_label(request: &Value) -> Result<Value, String> {
    let user = nullable_string_field(request, "user")?;
    let bot_user_id = string_field(request, "botUserId")?;
    let has_bot_id = bool_field(request, "hasBotId")?;
    let username = nullable_string_field(request, "username")?;
    let profile_name = nullable_string_field(request, "profileName")?;
    let label: Option<String> = if user.as_deref() == Some(bot_user_id.as_str()) {
        Some("OpenBot".to_string())
    } else if has_bot_id || user.is_none() {
        let name = username
            .as_deref()
            .filter(|value| !value.is_empty())
            .or(profile_name.as_deref().filter(|value| !value.is_empty()))
            .unwrap_or("a bot");
        Some(format!("{name} (bot)"))
    } else {
        None
    };
    let mut result = Map::new();
    result.insert(
        "label".to_string(),
        label.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn mention_ids_for(text: &str, bot_user_id: &str) -> Vec<String> {
    let bytes: Vec<char> = text.chars().collect();
    let mut ids: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<'
            && index + 1 < bytes.len()
            && bytes[index + 1] == '@'
            && let Some(end) = scan_upper_id(&bytes, index + 2)
        {
            let id: String = bytes[index + 2..end].iter().collect();
            let valid = (end < bytes.len() && bytes[end] == '>')
                || (end < bytes.len()
                    && bytes[end] == '|'
                    && read_label(&bytes, end).is_some_and(|(_, label_end)| {
                        label_end < bytes.len() && bytes[label_end] == '>'
                    }));
            if valid && !id.is_empty() && id != bot_user_id && !ids.contains(&id) {
                ids.push(id);
            }
        }
        index += 1;
    }
    ids
}

fn leading_mention_id(text: &str) -> Option<String> {
    let bytes: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < bytes.len() && bytes[index].is_whitespace() {
        index += 1;
    }
    if index + 1 >= bytes.len() || bytes[index] != '<' || bytes[index + 1] != '@' {
        return None;
    }
    let end = scan_upper_id(&bytes, index + 2)?;
    let id: String = bytes[index + 2..end].iter().collect();
    if end < bytes.len() && bytes[end] == '>' {
        return Some(id);
    }
    if end < bytes.len()
        && bytes[end] == '|'
        && read_label(&bytes, end)
            .is_some_and(|(_, label_end)| label_end < bytes.len() && bytes[label_end] == '>')
    {
        return Some(id);
    }
    None
}

fn inbound_files_of(value: Option<&Value>) -> Vec<Value> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut result: Vec<Value> = Vec::new();
    for file in items {
        let Some(record) = file.as_object() else {
            continue;
        };
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(url) = record.get("url_private_download").and_then(Value::as_str) else {
            continue;
        };
        let name = record.get("name").and_then(Value::as_str).unwrap_or(id);
        let mime = record
            .get("mimetype")
            .and_then(Value::as_str)
            .unwrap_or("application/octet-stream");
        let size = record.get("size").and_then(Value::as_f64).unwrap_or(0.0);
        result.push(serde_json::json!({
            "id": id,
            "name": name,
            "mimeType": mime,
            "size": size,
            "url": url,
        }));
    }
    result
}

fn inbound_message(request: &Value) -> Result<Value, String> {
    let none_result = || {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(String::new()));
        Ok(Value::Object(result))
    };
    let workspace_id = string_field(request, "workspaceId")?;
    let bot_user_id = string_field(request, "botUserId")?;
    let Some(payload) = request.get("payload").and_then(Value::as_object) else {
        return none_result();
    };
    if payload.get("team_id").and_then(Value::as_str) != Some(workspace_id.as_str()) {
        return none_result();
    }
    let Some(event) = payload.get("event").and_then(Value::as_object) else {
        return none_result();
    };
    let channel = event.get("channel").and_then(Value::as_str);
    let ts = event.get("ts").and_then(Value::as_str);
    let user = event.get("user").and_then(Value::as_str);
    let (Some(channel), Some(ts), Some(user)) = (channel, ts, user) else {
        return none_result();
    };
    if event.contains_key("bot_id") || user == bot_user_id.as_str() {
        return none_result();
    }
    if event.contains_key("subtype")
        && event.get("subtype").and_then(Value::as_str) != Some("file_share")
    {
        return none_result();
    }
    let thread_ts = event
        .get("thread_ts")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let text_raw = event
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut base = serde_json::json!({
        "dedupKey": format!("{channel}:{ts}"),
        "platformChannelId": channel,
        "platformMessageId": ts,
        "authorId": user,
        "text": plain_text_value(&text_raw, &bot_user_id),
        "mentionedUserIds": mention_ids_for(&text_raw, &bot_user_id),
        "files": inbound_files_of(event.get("files")),
    });
    let event_type = event.get("type").and_then(Value::as_str).unwrap_or("");
    let mut messages = |extra: serde_json::Map<String, Value>| {
        if let (Some(base), Some(extra)) = (base.as_object_mut(), Some(extra)) {
            for (key, value) in extra {
                base.insert(key, value);
            }
        }
    };
    if event_type == "app_mention" {
        let thread_key = thread_ts.clone().unwrap_or_else(|| ts.to_string());
        let mut extra = serde_json::Map::new();
        extra.insert("threadKey".to_string(), Value::String(thread_key.clone()));
        extra.insert(
            "target".to_string(),
            serde_json::json!({ "platformChannelId": channel, "replyThreadId": thread_key }),
        );
        extra.insert("isDirect".to_string(), Value::Bool(false));
        extra.insert("requiresLink".to_string(), Value::Bool(false));
        extra.insert("mentioned".to_string(), Value::Bool(true));
        messages(extra);
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(base.to_string()));
        return Ok(Value::Object(result));
    }
    if event_type != "message" {
        return none_result();
    }
    if event.get("channel_type").and_then(Value::as_str) == Some("im") {
        let thread_key = thread_ts.clone().unwrap_or_else(|| ts.to_string());
        let mut extra = serde_json::Map::new();
        extra.insert("threadKey".to_string(), Value::String(thread_key.clone()));
        extra.insert(
            "target".to_string(),
            serde_json::json!({ "platformChannelId": channel, "replyThreadId": thread_key }),
        );
        extra.insert("isDirect".to_string(), Value::Bool(true));
        extra.insert("requiresLink".to_string(), Value::Bool(false));
        messages(extra);
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(base.to_string()));
        return Ok(Value::Object(result));
    }
    let Some(thread_key) = thread_ts else {
        return none_result();
    };
    if thread_key == ts {
        return none_result();
    }
    if text_raw.contains(&format!("<@{bot_user_id}>")) {
        return none_result();
    }
    if let Some(leading_id) = leading_mention_id(&text_raw)
        && leading_id != bot_user_id
    {
        return none_result();
    }
    let mut extra = serde_json::Map::new();
    extra.insert("threadKey".to_string(), Value::String(thread_key.clone()));
    extra.insert(
        "target".to_string(),
        serde_json::json!({ "platformChannelId": channel, "replyThreadId": thread_key }),
    );
    extra.insert("isDirect".to_string(), Value::Bool(false));
    extra.insert("requiresLink".to_string(), Value::Bool(true));
    messages(extra);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(base.to_string()));
    Ok(Value::Object(result))
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn se_value_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn se_op_inbound_files(request: &Value) -> Result<Value, String> {
    let values = request
        .get("value")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut files: Vec<Value> = Vec::new();
    for entry in &values {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let (Some(id), Some(url)) = (
            record.get("id").and_then(Value::as_str),
            record.get("url_private_download").and_then(Value::as_str),
        ) else {
            continue;
        };
        let name = record
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string();
        let mime_type = record
            .get("mimetype")
            .and_then(Value::as_str)
            .unwrap_or("application/octet-stream")
            .to_string();
        let size = match record.get("size") {
            Some(Value::Number(number)) => number.clone(),
            _ => serde_json::Number::from(0),
        };
        let mut file = Map::new();
        file.insert("id".to_string(), Value::String(id.to_string()));
        file.insert("name".to_string(), Value::String(name));
        file.insert("mimeType".to_string(), Value::String(mime_type));
        file.insert("size".to_string(), Value::Number(size));
        file.insert("url".to_string(), Value::String(url.to_string()));
        files.push(Value::Object(file));
    }
    se_value_result(Value::Array(files).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "inboundFiles" => se_op_inbound_files(&request),
        "plainText" => plain_text(&request),
        "mentionIds" => mention_ids(&request),
        "attachedFilesText" => attached_files_text(&request),
        "temporaryLookup" => temporary_lookup(&request),
        "authorName" => author_name(&request),
        "placeName" => place_name(&request),
        "authorLabel" => author_label(&request),
        "inboundMessage" => inbound_message(&request),
        "routeRecord" => {
            let text = field_str(&request, "text").unwrap_or("").to_string();
            let rendered = match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(record)) => {
                    serde_json::json!({ "value": Value::Object(record).to_string() })
                }
                _ => serde_json::json!({ "value": null }),
            };
            Ok(rendered)
        }
        "inboundAction" => {
            let finish_null = || -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::Null);
                Ok(Value::Object(out))
            };
            let payload = request.get("payload").and_then(Value::as_object).cloned();
            let Some(payload) = payload else {
                return finish_null();
            };
            if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
                return finish_null();
            }
            let workspace_id = field_str(&request, "workspaceId").unwrap_or("").to_string();
            let team_id = payload
                .get("team")
                .and_then(Value::as_object)
                .and_then(|team| team.get("id"))
                .and_then(Value::as_str)
                .map(|text| text.to_string());
            if team_id.as_deref() != Some(workspace_id.as_str()) {
                return finish_null();
            }
            let user_id = payload
                .get("user")
                .and_then(Value::as_object)
                .and_then(|user| user.get("id"))
                .and_then(Value::as_str)
                .map(|text| text.to_string());
            let Some(user_id) = user_id else {
                return finish_null();
            };
            let channel_id = payload
                .get("channel")
                .and_then(Value::as_object)
                .and_then(|channel| channel.get("id"))
                .and_then(Value::as_str)
                .map(|text| text.to_string());
            let Some(channel_id) = channel_id else {
                return finish_null();
            };
            let message = payload.get("message").and_then(Value::as_object).cloned();
            let Some(message) = message else {
                return finish_null();
            };
            let Some(message_ts) = message
                .get("ts")
                .and_then(Value::as_str)
                .map(|text| text.to_string())
            else {
                return finish_null();
            };
            let action = payload
                .get("actions")
                .and_then(Value::as_array)
                .and_then(|actions| actions.first())
                .and_then(Value::as_object)
                .cloned();
            let Some(action) = action else {
                return finish_null();
            };
            let Some(action_value) = action
                .get("value")
                .and_then(Value::as_str)
                .map(|text| text.to_string())
            else {
                return finish_null();
            };
            let action_id = action
                .get("action_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let rendered: Value = if action_id == field_str(&request, "acceptId").unwrap_or("") {
                serde_json::json!({ "type": "approval", "decision": "accept" })
            } else if action_id == field_str(&request, "declineId").unwrap_or("") {
                serde_json::json!({ "type": "approval", "decision": "decline" })
            } else if action_id == field_str(&request, "stopId").unwrap_or("") {
                serde_json::json!({ "type": "stop" })
            } else {
                return finish_null();
            };
            let mut entry = rendered.as_object().cloned().unwrap_or_default();
            entry.insert("token".to_string(), Value::String(action_value));
            entry.insert("actorId".to_string(), Value::String(user_id));
            entry.insert(
                "target".to_string(),
                serde_json::json!({
                    "platformChannelId": channel_id,
                    "replyThreadId": message.get("thread_ts").and_then(Value::as_str).map(Value::from).unwrap_or(Value::Null),
                }),
            );
            entry.insert("platformMessageId".to_string(), Value::String(message_ts));
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                Value::String(Value::Object(entry).to_string()),
            );
            Ok(Value::Object(out))
        }
        "route" => {
            let kind = field_str(&request, "kind").unwrap_or("").to_string();
            let app_id = field_str(&request, "appId").unwrap_or("").to_string();
            let payload = request.get("payload").and_then(Value::as_object).cloned();
            let app_matches = |record: &Map<String, Value>| -> bool {
                matches!(record.get("api_app_id"), Some(Value::String(text)) if text == &app_id)
            };
            let rendered: Value = if kind == "interactivity" {
                match &payload {
                    None => serde_json::json!({ "status": 400 }),
                    Some(record) if record.contains_key("api_app_id") && !app_matches(record) => {
                        serde_json::json!({ "status": 404 })
                    }
                    Some(_) => match request.get("action").filter(|value| !value.is_null()) {
                        Some(action) => serde_json::json!({
                            "status": 200,
                            "rememberEventId": null,
                            "route": "action",
                            "action": action.clone(),
                        }),
                        None => {
                            serde_json::json!({ "status": 200, "rememberEventId": null, "route": "none" })
                        }
                    },
                }
            } else {
                match &payload {
                    None => serde_json::json!({ "status": 400 }),
                    Some(record)
                        if record.get("type").and_then(Value::as_str) != Some("event_callback") =>
                    {
                        serde_json::json!({ "status": 200, "rememberEventId": null, "route": "none" })
                    }
                    Some(record) if !app_matches(record) => serde_json::json!({ "status": 404 }),
                    Some(record) => {
                        let remember = record
                            .get("event_id")
                            .and_then(Value::as_str)
                            .map(|text| Value::String(text.to_string()))
                            .unwrap_or(Value::Null);
                        let event = record.get("event").and_then(Value::as_object);
                        let event_type = event
                            .and_then(|value| value.get("type"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if event_type == "app_uninstalled" || event_type == "tokens_revoked" {
                            serde_json::json!({
                                "status": 200,
                                "rememberEventId": remember,
                                "route": "invalidToken",
                            })
                        } else if event_type == "channel_created" {
                            let place_id = event
                                .and_then(|value| value.get("channel"))
                                .and_then(Value::as_object)
                                .and_then(|channel| channel.get("id"))
                                .and_then(Value::as_str)
                                .map(|text| Value::String(text.to_string()))
                                .unwrap_or(Value::Null);
                            serde_json::json!({
                                "status": 200,
                                "rememberEventId": remember,
                                "route": "placeCreated",
                                "placeId": place_id,
                            })
                        } else {
                            match request.get("message").filter(|value| !value.is_null()) {
                                Some(message) => serde_json::json!({
                                    "status": 200,
                                    "rememberEventId": remember,
                                    "route": "message",
                                    "message": message.clone(),
                                }),
                                None => serde_json::json!({
                                    "status": 200,
                                    "rememberEventId": remember,
                                    "route": "none",
                                }),
                            }
                        }
                    }
                }
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_slack_events_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_slack_events_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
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
