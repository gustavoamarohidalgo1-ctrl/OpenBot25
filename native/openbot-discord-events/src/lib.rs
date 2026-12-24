use serde_json::{Map, Value};
use std::cmp::Ordering;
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

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn route_decision(request: &Value) -> Result<Value, String> {
    let kind = string_field(request, "kind")?;
    let duplicate = bool_field(request, "duplicate")?;
    let decision = if kind == "removed" {
        "invalidToken"
    } else if duplicate {
        "skip"
    } else if kind == "interaction" {
        "parseInteraction"
    } else {
        "parseMessage"
    };
    let mut result = Map::new();
    result.insert("decision".to_string(), Value::String(decision.to_string()));
    Ok(Value::Object(result))
}

fn replace_mentions(text: &str, marker: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' && marker_match(&bytes, index, marker) {
            let mut scan = index + 1 + marker.len();
            if marker == "@" && scan < bytes.len() && bytes[scan] == '!' {
                scan += 1;
            }
            let digit_start = scan;
            while scan < bytes.len() && bytes[scan].is_ascii_digit() {
                scan += 1;
            }
            if scan > digit_start && scan < bytes.len() && bytes[scan] == '>' {
                let digits: String = bytes[digit_start..scan].iter().collect();
                out.push_str(prefix);
                out.push_str(&digits);
                index = scan + 1;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn marker_match(bytes: &[char], start: usize, marker: &str) -> bool {
    let rest: String = bytes[start + 1..].iter().collect();
    rest.starts_with(marker)
}

fn replace_emojis(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' {
            let mut scan = index + 1;
            if scan < bytes.len() && bytes[scan] == 'a' {
                scan += 1;
            }
            if scan < bytes.len() && bytes[scan] == ':' {
                let name_start = scan + 1;
                let mut name_end = name_start;
                while name_end < bytes.len()
                    && (bytes[name_end].is_ascii_alphanumeric() || bytes[name_end] == '_')
                {
                    name_end += 1;
                }
                if name_end > name_start && name_end < bytes.len() && bytes[name_end] == ':' {
                    let mut digit_end = name_end + 1;
                    let digit_start = digit_end;
                    while digit_end < bytes.len() && bytes[digit_end].is_ascii_digit() {
                        digit_end += 1;
                    }
                    if digit_end > digit_start && digit_end < bytes.len() && bytes[digit_end] == '>' {
                        let name: String = bytes[name_start..name_end].iter().collect();
                        out.push(':');
                        out.push_str(&name);
                        out.push(':');
                        index = digit_end + 1;
                        continue;
                    }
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
    let step1 = replace_mentions(&text, "@", "@");
    let step2 = replace_mentions(&step1, "@&", "@role:");
    let step3 = replace_mentions(&step2, "#", "#");
    let step4 = replace_emojis(&step3);
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(trim_js_ascii(&step4).to_string()));
    Ok(Value::Object(result))
}

fn mention_ids(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let bytes: Vec<char> = text.chars().collect();
    let mut ids: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' && index + 1 < bytes.len() && bytes[index + 1] == '@' {
            let mut scan = index + 2;
            if scan < bytes.len() && bytes[scan] == '!' {
                scan += 1;
            }
            let digit_start = scan;
            while scan < bytes.len() && bytes[scan].is_ascii_digit() {
                scan += 1;
            }
            if scan > digit_start && scan < bytes.len() && bytes[scan] == '>' {
                let id: String = bytes[digit_start..scan].iter().collect();
                if !id.is_empty() && !ids.contains(&id) {
                    ids.push(id);
                }
                index = scan + 1;
                continue;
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

fn compare_snowflakes(left: &str, right: &str) -> Result<i64, String> {
    let a = left.parse::<i128>().map_err(|_| invalid())?;
    let b = right.parse::<i128>().map_err(|_| invalid())?;
    Ok(match a.cmp(&b) {
        Ordering::Less => -1,
        Ordering::Greater => 1,
        Ordering::Equal => 0,
    })
}

fn snowflake_cmp(request: &Value) -> Result<Value, String> {
    let left = string_field(request, "left")?;
    let right = string_field(request, "right")?;
    let value = compare_snowflakes(&left, &right)?;
    let mut result = Map::new();
    result.insert("compare".to_string(), Value::from(value));
    Ok(Value::Object(result))
}

fn sorted_ids(request: &Value) -> Result<Value, String> {
    let raw = match request.get("ids") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut ids: Vec<String> = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::String(text) => ids.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    for id in &ids {
        id.parse::<i128>().map_err(|_| invalid())?;
    }
    ids.sort_by(|a, b| {
        let av: i128 = a.parse().unwrap_or(0);
        let bv: i128 = b.parse().unwrap_or(0);
        av.cmp(&bv)
    });
    let mut result = Map::new();
    result.insert(
        "ids".to_string(),
        Value::Array(ids.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn context_text(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let forwarded = bool_field(request, "forwarded")?;
    let attachments = match request.get("attachments") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let embeds = match request.get("embeds") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut filenames: Vec<String> = Vec::new();
    for item in &attachments {
        filenames.push(string_field(item, "filename")?);
    }
    let files = if filenames.is_empty() {
        String::new()
    } else {
        format!("(Attached files: {})", filenames.join(", "))
    };
    let mut embed_texts: Vec<String> = Vec::new();
    for item in &embeds {
        let embed = match item {
            Value::String(value) => value.clone(),
            _ => return Err(invalid()),
        };
        embed_texts.push(format!("(Embed)\n{}", plain_text_value(&embed)));
    }
    let forward = if !forwarded {
        String::new()
    } else if !text.is_empty() || !files.is_empty() || !embed_texts.is_empty() {
        "(Forwarded message)".to_string()
    } else {
        "(Forwarded message: Discord did not give its text or files)".to_string()
    };
    let mut parts: Vec<String> = Vec::new();
    for part in [forward, text.clone(), files]
        .into_iter()
        .chain(embed_texts)
    {
        if !part.is_empty() {
            parts.push(part);
        }
    }
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(parts.join("\n")));
    Ok(Value::Object(result))
}

fn plain_text_value(text: &str) -> String {
    let step1 = replace_mentions(text, "@", "@");
    let step2 = replace_mentions(&step1, "@&", "@role:");
    let step3 = replace_mentions(&step2, "#", "#");
    let step4 = replace_emojis(&step3);
    trim_js_ascii(&step4).to_string()
}

fn inbound_file(request: &Value) -> Result<Value, String> {
    let id = string_field(request, "id")?;
    let filename = string_field(request, "filename")?;
    let content_type = match request.get("contentType") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err(invalid()),
    };
    let size = match request.get("size") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if !size.is_finite() {
        return Err(invalid());
    }
    let url = string_field(request, "url")?;
    let mut result = Map::new();
    result.insert("id".to_string(), Value::String(id));
    result.insert("name".to_string(), Value::String(filename));
    result.insert(
        "mimeType".to_string(),
        Value::String(content_type.unwrap_or_else(|| "application/octet-stream".to_string())),
    );
    result.insert(
        "size".to_string(),
        serde_json::Number::from_f64(size)
            .map(Value::Number)
            .ok_or_else(invalid)?,
    );
    result.insert("url".to_string(), Value::String(url));
    Ok(Value::Object(result))
}

fn custom_id(request: &Value) -> Result<Value, String> {
    let prefix = string_field(request, "prefix")?;
    let action = string_field(request, "action")?;
    let token = string_field(request, "token")?;
    let mut result = Map::new();
    result.insert("id".to_string(), Value::String(format!("{prefix}{action}:{token}")));
    Ok(Value::Object(result))
}

fn inbound_action(request: &Value) -> Result<Value, String> {
    let prefix = string_field(request, "prefix")?;
    let custom_id = string_field(request, "customId")?;
    let user_id = string_field(request, "userId")?;
    let channel_id = string_field(request, "channelId")?;
    let reply_to_id = nullable_string(request, "replyToId")?;
    let message_id = string_field(request, "messageId")?;
    let interaction_id = string_field(request, "interactionId")?;
    let parse_result = (|| -> Option<Value> {
        let rest = custom_id.strip_prefix(&prefix)?;
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.len() != 2 {
            return None;
        }
        let action = parts[0];
        let token = parts[1];
        if token.is_empty() {
            return None;
        }
        if !matches!(action, "accept" | "decline" | "stop") {
            return None;
        }
        let mut common = Map::new();
        common.insert("token".to_string(), Value::String(token.to_string()));
        common.insert("actorId".to_string(), Value::String(user_id.clone()));
        let mut target = Map::new();
        target.insert("platformChannelId".to_string(), Value::String(channel_id.clone()));
        target.insert(
            "replyThreadId".to_string(),
            reply_to_id.clone().map(Value::String).unwrap_or(Value::Null),
        );
        common.insert("target".to_string(), Value::Object(target));
        common.insert("platformMessageId".to_string(), Value::String(message_id.clone()));
        common.insert("replyHandle".to_string(), Value::String(interaction_id.clone()));
        if action == "stop" {
            common.insert("type".to_string(), Value::String("stop".to_string()));
        } else {
            common.insert("type".to_string(), Value::String("approval".to_string()));
            common.insert("decision".to_string(), Value::String(action.to_string()));
        }
        Some(Value::Object(common))
    })();
    let mut result = Map::new();
    result.insert(
        "action".to_string(),
        parse_result.unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn nullable_string(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn discord_inbound_message_op(request: &Value) -> Result<Value, String> {
    let text_of = |record: &Map<String, Value>, key: &str| -> String {
        record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    };
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let reply = request.get("reply").and_then(Value::as_object).cloned();
    let quote = request.get("quote").and_then(Value::as_object).cloned();
    let channel_id = text_of(&message, "channelId");
    let message_id = text_of(&message, "id");
    let thread_key = match &reply {
        Some(record) if record.get("authorIsBot").and_then(Value::as_bool) == Some(true) => {
            record
                .get("rootId")
                .and_then(Value::as_str)
                .map(|text| text.to_string())
                .unwrap_or_else(|| text_of(record, "messageId"))
        }
        _ => message_id.clone(),
    };
    let mut entry = serde_json::json!({
        "dedupKey": format!("{channel_id}:{message_id}"),
        "platformChannelId": channel_id,
        "threadKey": thread_key.clone(),
        "target": {
            "platformChannelId": channel_id,
            "replyThreadId": thread_key,
        },
        "platformMessageId": message_id,
        "isDirect": false,
        "requiresLink": false,
        "authorId": text_of(&message, "authorId"),
        "text": field_str(request, "text").unwrap_or(""),
        "mentionedUserIds": request.get("mentionedUserIds").cloned().unwrap_or(Value::Array(Vec::new())),
        "files": request.get("files").cloned().unwrap_or(Value::Array(Vec::new())),
        "authorRoleIds": message.get("authorRoleIds").cloned().unwrap_or(Value::Array(Vec::new())),
        "replyTo": Value::Null,
    });
    if let Some(quote_record) = &quote {
        if let Some(entry_record) = entry.as_object_mut() {
            entry_record.insert(
                "replyTo".to_string(),
                serde_json::json!({
                    "authorName": text_of(quote_record, "authorName"),
                    "text": field_str(request, "quoteText").unwrap_or(""),
                    "mentionedUserIds": request.get("quoteMentions").cloned().unwrap_or(Value::Array(Vec::new())),
                    "sentAt": text_of(quote_record, "sentAt"),
                }),
            );
        }
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(entry.to_string()));
    Ok(Value::Object(out))
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "routeDecision" => route_decision(&request),
        "discordInbound" => discord_inbound_message_op(&request),
        "plainText" => plain_text(&request),
        "mentionIds" => mention_ids(&request),
        "compareSnowflakes" => snowflake_cmp(&request),
        "sortedIds" => sorted_ids(&request),
        "contextText" => context_text(&request),
        "inboundFile" => inbound_file(&request),
        "customId" => custom_id(&request),
        "inboundAction" => inbound_action(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_discord_events_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_discord_events_next(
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
