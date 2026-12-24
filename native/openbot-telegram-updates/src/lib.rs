use fancy_regex::Regex;
use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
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

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16_range(text: &str, start: usize, end: usize) -> Result<String, String> {
    let units: Vec<u16> = text.encode_utf16().skip(start).take(end.saturating_sub(start)).collect();
    Ok(std::char::decode_utf16(units).filter_map(Result::ok).collect())
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
}

fn js_number_string(value: f64) -> Result<String, String> {
    if !value.is_finite() {
        return Err(invalid());
    }
    if value == 0.0 {
        return Ok("0".to_string());
    }
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        return Ok(format!("{}", value as i64));
    }
    Err(invalid())
}

fn js_string_value(value: Option<&Value>) -> Result<String, String> {
    match value {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(Value::Number(number)) => number
            .as_f64()
            .ok_or_else(invalid)
            .and_then(js_number_string),
        Some(Value::Bool(flag)) => Ok(flag.to_string()),
        Some(Value::Null) => Ok("null".to_string()),
        None => Ok("undefined".to_string()),
        Some(_) => Err(invalid()),
    }
}

fn record_string<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn person_name(record: &Map<String, Value>) -> String {
    let name = [record.get("first_name"), record.get("last_name")]
        .into_iter()
        .filter_map(|value| value.and_then(Value::as_str))
        .collect::<Vec<&str>>()
        .join(" ");
    let trimmed = js_trim(&name);
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    record_string(record, "username").map_or_else(String::new, str::to_string)
}

fn b64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch.is_ascii_whitespace() || ch == '=' {
            continue;
        }
        let value = match ch {
            'A'..='Z' => u32::from(ch as u8 - b'A'),
            'a'..='z' => u32::from(ch as u8 - b'a') + 26,
            '0'..='9' => u32::from(ch as u8 - b'0') + 52,
            '+' => 62,
            '/' => 63,
            _ => return Err(invalid()),
        };
        bits = (bits << 6) | value;
        bit_count += 6;
        if bit_count >= 8 {
            bit_count -= 8;
            out.push((bits >> bit_count) as u8);
        }
    }
    Ok(out)
}

fn start_command_code(text: &str) -> Option<Option<String>> {
    let pattern = Regex::new(r"^/start(?:@[A-Za-z0-9_]{1,64})?(?:\s+(\S+))?\s*$").ok()?;
    let captures = pattern.captures(text).ok()??;
    Some(captures.get(1).map(|group| group.as_str().to_string()))
}

fn inbound_files(message: &Map<String, Value>) -> Vec<Value> {
    let mut files: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut add = |value: Option<&Value>, fallback_name: &str, fallback_type: &str| {
        let Some(record) = value.and_then(Value::as_object) else {
            return;
        };
        let Some(file_id) = record.get("file_id").and_then(Value::as_str) else {
            return;
        };
        if seen.iter().any(|seen_id| seen_id == file_id) {
            return;
        }
        seen.push(file_id.to_string());
        let name = match record.get("file_name") {
            Some(Value::String(text)) if !text.is_empty() => text.clone(),
            _ => fallback_name.to_string(),
        };
        let mime_type = match record.get("mime_type") {
            Some(Value::String(text)) => text.clone(),
            _ => fallback_type.to_string(),
        };
        let size = record.get("file_size").cloned().unwrap_or(Value::from(0));
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(file_id.to_string()));
        entry.insert("name".to_string(), Value::String(name));
        entry.insert("mimeType".to_string(), Value::String(mime_type));
        entry.insert(
            "size".to_string(),
            if size.is_number() { size } else { Value::from(0) },
        );
        entry.insert("url".to_string(), Value::String(file_id.to_string()));
        files.push(Value::Object(entry));
    };
    if let Some(Value::Array(photos)) = message.get("photo") {
        let last = photos.iter().rfind(|item| item.is_object());
        add(last, "photo.jpg", "image/jpeg");
    }
    add(message.get("document"), "document", "application/octet-stream");
    add(message.get("video"), "video.mp4", "video/mp4");
    add(message.get("audio"), "audio.mp3", "audio/mpeg");
    add(message.get("voice"), "voice.ogg", "audio/ogg");
    add(message.get("animation"), "animation.mp4", "video/mp4");
    add(message.get("video_note"), "video-note.mp4", "video/mp4");
    files
}

fn file_names(files: &[Value]) -> String {
    files
        .iter()
        .filter_map(|file| file.as_object().and_then(|record| record.get("name")).and_then(Value::as_str))
        .collect::<Vec<&str>>()
        .join(", ")
}

fn iso_string(epoch_ms: f64) -> Result<String, String> {
    if !epoch_ms.is_finite() || epoch_ms.abs() > 8_640_000_000_000_000.0 {
        return Err(invalid());
    }
    let total_ms = epoch_ms.trunc() as i128;
    let days = total_ms.div_euclid(86_400_000);
    let day_ms = total_ms.rem_euclid(86_400_000);
    let hour = day_ms / 3_600_000;
    let minute = (day_ms % 3_600_000) / 60_000;
    let second = (day_ms % 60_000) / 1_000;
    let millis = day_ms % 1_000;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    let year_text = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year > 9999 {
        format!("+{year:06}")
    } else {
        format!("-{:06}", year.unsigned_abs())
    };
    Ok(format!(
        "{year_text}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z"
    ))
}

fn js_number(text: &str) -> f64 {
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return 0.0;
    }
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        if hex.is_empty() || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return f64::NAN;
        }
        return i64::from_str_radix(hex, 16).map_or(f64::NAN, |value| value as f64);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn is_safe_integer(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0
}

fn js_id_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(integer) => integer.to_string(),
            None => match number.as_f64() {
                Some(value) if value.fract() == 0.0 => format!("{}", value as i64),
                _ => number.to_string(),
            },
        },
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(_) => "[object Object]".to_string(),
        None => "undefined".to_string(),
    }
}

fn without_mention(text: &str, entities: &[Value], bot_id: &str, bot_username: &str) -> Result<(String, bool), String> {
    let handle = if bot_username.is_empty() {
        None
    } else {
        Some(format!("@{}", bot_username.to_lowercase()))
    };
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for entity in entities {
        let Some(record) = entity.as_object() else {
            continue;
        };
        let (Some(offset_number), Some(length_number)) =
            (record.get("offset").and_then(Value::as_f64), record.get("length").and_then(Value::as_f64))
        else {
            continue;
        };
        if offset_number < 0.0
            || length_number < 0.0
            || offset_number.fract() != 0.0
            || length_number.fract() != 0.0
        {
            return Err(invalid());
        }
        let offset = offset_number as usize;
        let length = length_number as usize;
        let part = slice_utf16_range(text, offset, offset + length)?;
        let lowered = part.to_lowercase();
        let entity_type = record_string(record, "type");
        if entity_type == Some("mention") && handle.as_deref() == Some(lowered.as_str()) {
            cuts.push((offset, length));
        } else if entity_type == Some("text_mention") {
            if let Some(user_id) = record
                .get("user")
                .and_then(Value::as_object)
                .and_then(|user| js_string_value(user.get("id")).ok())
                && user_id == bot_id
            {
                cuts.push((offset, length));
            }
        } else if entity_type == Some("bot_command")
            && let Some(handle) = &handle
            && lowered.ends_with(handle.as_str())
        {
            let handle_len = utf16_len(handle);
            cuts.push((offset + length - handle_len, handle_len));
        }
    }
    cuts.sort_by_key(|cut| std::cmp::Reverse(cut.0));
    let mut result = text.to_string();
    for (offset, length) in cuts.iter().copied() {
        let head = slice_utf16_range(&result, 0, offset)?;
        let tail = slice_utf16_range(&result, offset + length, utf16_len(&result))?;
        result = format!("{head}{tail}");
    }
    Ok((js_trim(&result).to_string(), !cuts.is_empty()))
}

fn sent_at(value: Option<&Value>) -> String {
    let seconds = value.and_then(Value::as_f64).unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs_f64())
            .unwrap_or(0.0)
    });
    iso_string(seconds * 1000.0).unwrap_or_default()
}

fn message_build_op(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).ok_or_else(invalid)?.clone();
    let bot_id = field_str(request, "botId").unwrap_or("").to_string();
    let chat_id = field_str(request, "chatId").unwrap_or("").to_string();
    let bot_username = field_str(request, "botUsername").unwrap_or("").to_string();
    let from = message.get("from").and_then(Value::as_object).cloned();
    let person_name_from = from.as_ref().map(|record| person_name(record)).unwrap_or_default();
    let raw_text = message
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| message.get("caption").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let reply = message.get("reply_to_message").and_then(Value::as_object).cloned();
    let reply_from = reply
        .as_ref()
        .and_then(|record| record.get("from"))
        .and_then(Value::as_object)
        .cloned();
    let person_name_reply = reply_from.as_ref().map(|record| person_name(record)).unwrap_or_default();
    let reply_files = reply.as_ref().map(inbound_files).unwrap_or_default();
    let reply_raw = reply
        .as_ref()
        .and_then(|record| {
            record
                .get("text")
                .and_then(Value::as_str)
                .or_else(|| record.get("caption").and_then(Value::as_str))
        })
        .unwrap_or("");
    let reply_text = if reply_raw.is_empty() { file_names(&reply_files) } else { reply_raw.to_string() };
    let quoted_text = message
        .get("quote")
        .and_then(Value::as_object)
        .and_then(|record| record.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let reply_to_author_name = match (&reply, &reply_from) {
        (Some(_), Some(reply_from_record)) => {
            match request.get("replyToAuthorName").and_then(Value::as_str) {
                Some(name) => name.to_string(),
                None => {
                    let person = person_name(reply_from_record);
                    if person.is_empty() {
                        js_id_string(reply_from_record.get("id"))
                    } else {
                        person
                    }
                }
            }
        }
        _ => String::new(),
    };
    let entities: Vec<Value> = match message.get("entities").and_then(Value::as_array) {
        Some(items) => items.clone(),
        None => message
            .get("caption_entities")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    };
    let (final_text, mentioned) = without_mention(&raw_text, &entities, &bot_id, &bot_username)?;
    let files = inbound_files(&message);
    let sent_at_message = sent_at(message.get("date"));
    let sent_at_reply = reply.as_ref().map_or_else(String::new, |record| sent_at(record.get("date")));
    let files_names = file_names(&files);
    let mut synthesized = Map::new();
    synthesized.insert("message".to_string(), Value::Object(message));
    synthesized.insert("botId".to_string(), Value::String(bot_id));
    synthesized.insert("chatId".to_string(), Value::String(chat_id));
    synthesized.insert("personNameFrom".to_string(), Value::String(person_name_from));
    synthesized.insert(
        "authorName".to_string(),
        Value::String(field_str(request, "authorName").unwrap_or("").to_string()),
    );
    synthesized.insert(
        "threadKey".to_string(),
        Value::String(field_str(request, "threadKey").unwrap_or("").to_string()),
    );
    synthesized.insert("rawText".to_string(), Value::String(raw_text));
    synthesized.insert("replyText".to_string(), Value::String(reply_text));
    synthesized.insert(
        "replyAuthorName".to_string(),
        Value::String(field_str(request, "replyAuthorName").unwrap_or("").to_string()),
    );
    synthesized.insert("personNameReply".to_string(), Value::String(person_name_reply));
    synthesized.insert("replyToAuthorName".to_string(), Value::String(reply_to_author_name));
    synthesized.insert("quotedText".to_string(), Value::String(quoted_text));
    synthesized.insert("finalText".to_string(), Value::String(final_text));
    synthesized.insert("mentioned".to_string(), Value::Bool(mentioned));
    synthesized.insert("files".to_string(), Value::Array(files));
    synthesized.insert("replyFiles".to_string(), Value::Array(reply_files));
    synthesized.insert("filesNames".to_string(), Value::String(files_names));
    synthesized.insert("sentAtMessage".to_string(), Value::String(sent_at_message));
    synthesized.insert("sentAtReply".to_string(), Value::String(sent_at_reply));
    message_event_op(&Value::Object(synthesized))
}

fn message_event_op(request: &Value) -> Result<Value, String> {
    let empty = Map::new();
    let message = request.get("message").and_then(Value::as_object).unwrap_or(&empty);
    let bot_id = request.get("botId").and_then(Value::as_str).unwrap_or("").to_string();
    let chat_id = request.get("chatId").and_then(Value::as_str).unwrap_or("").to_string();
    let finish = |event: Option<Value>, actions: Vec<Value>| -> Result<Value, String> {
        let mut result = Map::new();
        result.insert(
            "value".to_string(),
            Value::String(
                serde_json::json!({
                    "event": event,
                    "actions": actions,
                })
                .to_string(),
            ),
        );
        Ok(Value::Object(result))
    };
    let finish_null = |actions: Vec<Value>| finish(None, actions);
    let Some(from) = message.get("from").and_then(Value::as_object) else {
        return finish_null(Vec::new());
    };
    let Some(message_id) = message.get("message_id").and_then(Value::as_f64) else {
        return finish_null(Vec::new());
    };
    if from.get("is_bot").and_then(Value::as_bool) == Some(true) {
        return finish_null(Vec::new());
    }
    let author_id = js_id_string(from.get("id"));
    let person_name_from = request.get("personNameFrom").and_then(Value::as_str).unwrap_or("").to_string();
    let mut actions: Vec<Value> = vec![serde_json::json!({ "kind": "name", "id": author_id, "name": person_name_from })];
    let raw_text = request.get("rawText").and_then(Value::as_str).unwrap_or("").to_string();
    let trimmed = raw_text.trim();
    let start_re = fancy_regex::Regex::new(r"^/start(?:@[A-Za-z0-9_]{1,64})?(?:\s+(\S+))?\s*$").ok();
    if start_re.is_some_and(|re| re.is_match(trimmed).unwrap_or(false)) {
        return finish_null(actions);
    }
    let thread_key = request.get("threadKey").and_then(Value::as_str).unwrap_or("").to_string();
    actions.push(serde_json::json!({ "kind": "thread", "messageId": message_id, "threadKey": thread_key }));
    let chat = message.get("chat").and_then(Value::as_object);
    let is_direct = chat.is_some_and(|record| record.get("type").and_then(Value::as_str) == Some("private"));
    let reply = message.get("reply_to_message").and_then(Value::as_object).cloned();
    let reply_from = reply
        .as_ref()
        .and_then(|record| record.get("from"))
        .and_then(Value::as_object)
        .cloned();
    let reply_to_bot = reply_from
        .as_ref()
        .is_some_and(|record| js_id_string(record.get("id")) == bot_id);
    let reply_text = request.get("replyText").and_then(Value::as_str).unwrap_or("").to_string();
    let reply_files = request.get("replyFiles").cloned().unwrap_or(Value::Array(Vec::new()));
    if let (Some(reply_record), Some(reply_from_record)) = (&reply, &reply_from) {
        if !reply_to_bot && reply_record.get("message_id").is_some_and(Value::is_number) {
            let reply_author = js_id_string(reply_from_record.get("id"));
            let reply_person = request.get("personNameReply").and_then(Value::as_str).unwrap_or("").to_string();
            actions.push(serde_json::json!({ "kind": "name", "id": reply_author, "name": reply_person }));
            let mut remembered = serde_json::json!({
                "id": js_id_string(reply_record.get("message_id")),
                "threadKey": thread_key,
                "authorId": reply_author,
                "authorName": request.get("replyAuthorName").and_then(Value::as_str).unwrap_or(""),
                "text": reply_text,
                "sentAt": request.get("sentAtReply").and_then(Value::as_str).unwrap_or(""),
            });
            if reply_files.as_array().is_some_and(|items| !items.is_empty()) {
                if let Some(record) = remembered.as_object_mut() {
                    record.insert("files".to_string(), reply_files.clone());
                }
            }
            actions.push(serde_json::json!({ "kind": "message", "message": remembered }));
        }
    }
    let quoted_text = request.get("quotedText").and_then(Value::as_str).unwrap_or("").to_string();
    let reply_to = if reply.is_some() && reply_from.is_some() && (!quoted_text.is_empty() || !reply_text.is_empty()) {
        Some(serde_json::json!({
            "authorName": request.get("replyToAuthorName").and_then(Value::as_str).unwrap_or(""),
            "text": if quoted_text.is_empty() { reply_text.clone() } else { quoted_text.clone() },
            "mentionedUserIds": [],
            "sentAt": request.get("sentAtReply").and_then(Value::as_str).unwrap_or(""),
        }))
    } else {
        None
    };
    let final_text = request.get("finalText").and_then(Value::as_str).unwrap_or("").to_string();
    let mentioned = request.get("mentioned").and_then(Value::as_bool) == Some(true);
    let files = request.get("files").cloned().unwrap_or(Value::Array(Vec::new()));
    let files_names = request.get("filesNames").and_then(Value::as_str).unwrap_or("").to_string();
    let author_name = request.get("authorName").and_then(Value::as_str).unwrap_or("").to_string();
    let mut remembered_main = serde_json::json!({
        "id": js_id_string(Some(&Value::from(message_id))),
        "threadKey": thread_key,
        "authorId": author_id,
        "authorName": author_name,
        "text": if final_text.is_empty() { files_names.clone() } else { final_text.clone() },
        "sentAt": request.get("sentAtMessage").and_then(Value::as_str).unwrap_or(""),
    });
    if files.as_array().is_some_and(|items| !items.is_empty()) {
        if let Some(record) = remembered_main.as_object_mut() {
            record.insert("files".to_string(), files.clone());
        }
    }
    actions.push(serde_json::json!({ "kind": "message", "message": remembered_main }));
    let in_chain = reply.is_some() || message.contains_key("message_thread_id");
    if !is_direct && !mentioned && !reply_to_bot && !in_chain {
        return finish_null(actions);
    }
    let message_id_string = js_id_string(Some(&Value::from(message_id)));
    let event = serde_json::json!({
        "dedupKey": format!("{chat_id}:{message_id_string}"),
        "platformChannelId": chat_id,
        "threadKey": thread_key,
        "target": { "platformChannelId": chat_id, "replyThreadId": format!("{thread_key}:{message_id_string}") },
        "platformMessageId": message_id_string,
        "isDirect": is_direct,
        "requiresLink": !is_direct && !mentioned && !reply_to_bot,
        "authorId": author_id,
        "text": final_text,
        "mentionedUserIds": [],
        "files": files,
        "replyTo": reply_to,
    });
    finish(Some(event), actions)
}

fn callback_event_op(request: &Value) -> Result<Value, String> {
    let callback_query_id = request.get("callbackQueryId").and_then(Value::as_str).unwrap_or("").to_string();
    let finish = |event: Value| -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(event.to_string()));
        Ok(Value::Object(result))
    };
    if callback_query_id.is_empty() {
        return finish(Value::Null);
    }
    let plain_action = serde_json::json!({ "type": "action", "callbackQueryId": callback_query_id, "action": Value::Null });
    if request.get("guardsOk").and_then(Value::as_bool) != Some(true) {
        return finish(plain_action);
    }
    let actor_id = request.get("actorId").and_then(Value::as_str).unwrap_or("").to_string();
    let target = serde_json::json!({
        "platformChannelId": request.get("chatId").and_then(Value::as_str).unwrap_or(""),
        "replyThreadId": format!(
            "{}:{}",
            request.get("threadKey").and_then(Value::as_str).unwrap_or(""),
            request.get("platformMessageId").and_then(Value::as_str).unwrap_or("")
        ),
    });
    let common = |extra: Map<String, Value>| {
        let mut action = extra;
        action.insert("actorId".to_string(), Value::String(actor_id.clone()));
        action.insert("target".to_string(), target.clone());
        action.insert(
            "platformMessageId".to_string(),
            Value::String(request.get("platformMessageId").and_then(Value::as_str).unwrap_or("").to_string()),
        );
        action
    };
    let data = request.get("data").and_then(Value::as_str).unwrap_or("");
    let prefixes = ["accept", "decline", "stop"];
    for prefix_name in prefixes {
        let prefix = request
            .get(prefix_name)
            .and_then(Value::as_str)
            .unwrap_or("");
        if prefix.is_empty() {
            continue;
        }
        if let Some(token) = data.strip_prefix(prefix) {
            if token.is_empty() {
                continue;
            }
            let mut extra = Map::new();
            if prefix_name == "stop" {
                extra.insert("type".to_string(), Value::String("stop".to_string()));
                extra.insert("token".to_string(), Value::String(token.to_string()));
            } else {
                extra.insert("type".to_string(), Value::String("approval".to_string()));
                extra.insert(
                    "decision".to_string(),
                    Value::String(prefix_name.to_string()),
                );
                extra.insert("token".to_string(), Value::String(token.to_string()));
            }
            return finish(serde_json::json!({
                "type": "action",
                "callbackQueryId": callback_query_id,
                "action": common(extra),
            }));
        }
    }
    finish(plain_action)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "updateEventBranch" => {
            let removal = request.get("removal").and_then(Value::as_bool).unwrap_or(false);
            let has_my_chat_member = request.get("hasMyChatMember").and_then(Value::as_bool).unwrap_or(false);
            let has_callback_query = request.get("hasCallbackQuery").and_then(Value::as_bool).unwrap_or(false);
            let chat_matches = request.get("chatMatches").and_then(Value::as_bool).unwrap_or(false);
            let has_new_title = request.get("hasNewTitle").and_then(Value::as_bool).unwrap_or(false);
            let branch = if removal {
                "removed"
            } else if has_my_chat_member {
                "ignore"
            } else if has_callback_query {
                "callback"
            } else if !chat_matches {
                "ignore"
            } else if has_new_title {
                "renamed"
            } else {
                "message"
            };
            let mut result = Map::new();
            result.insert("branch".to_string(), Value::String(branch.to_string()));
            Ok(Value::Object(result))
        }
        "routeFromEvent" => {
            let Some(event) = request.get("event").and_then(Value::as_object) else {
                let mut out = Map::new();
                out.insert("route".to_string(), Value::String("none".to_string()));
                return Ok(Value::Object(out));
            };
            let event_type = record_string(event, "type").unwrap_or("");
            let mut out = Map::new();
            match event_type {
                "removed" => {
                    out.insert("route".to_string(), Value::String("removed".to_string()));
                    out.insert(
                        "migratedTo".to_string(),
                        event.get("migratedTo").cloned().unwrap_or(Value::Null),
                    );
                }
                "renamed" => {
                    out.insert("route".to_string(), Value::String("renamed".to_string()));
                    out.insert("title".to_string(), event.get("title").cloned().unwrap_or(Value::Null));
                }
                "message" => {
                    out.insert("route".to_string(), Value::String("message".to_string()));
                    out.insert("message".to_string(), event.get("message").cloned().unwrap_or(Value::Null));
                }
                _ => {
                    out.insert("route".to_string(), Value::String("answerCallback".to_string()));
                    out.insert(
                        "callbackQueryId".to_string(),
                        event.get("callbackQueryId").cloned().unwrap_or(Value::Null),
                    );
                    out.insert("action".to_string(), event.get("action").cloned().unwrap_or(Value::Null));
                }
            }
            Ok(Value::Object(out))
        }
        "parseUpdate" => {
            let encoded = field_str(&request, "bodyBase64").ok_or_else(invalid)?;
            let bytes = b64_decode(encoded)?;
            let text = String::from_utf8_lossy(&bytes);
            let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
            match serde_json::from_str::<Value>(text) {
                Ok(value @ Value::Object(_)) => object_or_null_result(Some(
                    value.as_object().cloned().ok_or_else(invalid)?,
                )),
                Ok(_) => object_or_null_result(None),
                Err(_) => object_or_null_result(None),
            }
        }
        "telegramLink" => {
            let Some(update) = request.get("update").and_then(Value::as_object) else {
                return object_or_null_result(None);
            };
            let Some(message) = update.get("message").and_then(Value::as_object) else {
                return object_or_null_result(None);
            };
            let Some(chat) = message.get("chat").and_then(Value::as_object) else {
                return object_or_null_result(None);
            };
            let Some(text) = message.get("text").and_then(Value::as_str) else {
                return object_or_null_result(None);
            };
            let code_option = start_command_code(js_trim(text)).ok_or_else(invalid)?;
            let Some(code) = code_option.filter(|candidate| !candidate.is_empty()) else {
                return object_or_null_result(None);
            };
            let pattern_source = field_str(&request, "linkPattern").ok_or_else(invalid)?;
            let pattern = Regex::new(pattern_source).map_err(|_| invalid())?;
            if !pattern.is_match(&code).unwrap_or(false) {
                return object_or_null_result(None);
            }
            let is_direct = record_string(chat, "type") == Some("private");
            let title_field = record_string(chat, "title").filter(|title| !js_trim(title).is_empty());
            let title = match title_field {
                Some(title) => js_trim(title).to_string(),
                None if is_direct => person_name(chat),
                None => String::new(),
            };
            let title = if title.is_empty() {
                js_string_value(chat.get("id"))?
            } else {
                title
            };
            let mut out = Map::new();
            out.insert("title".to_string(), Value::String(title));
            out.insert("isDirect".to_string(), Value::Bool(is_direct));
            object_or_null_result(Some(out))
        }
        "removal" => {
            let update = request
                .get("update")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let bot_id = field_str(&request, "botId").ok_or_else(invalid)?;
            let chat_id = field_str(&request, "chatId").ok_or_else(invalid)?;
            let member_record = update.get("my_chat_member").and_then(Value::as_object);
            let result = if let Some(member) = member_record {
                let new_member = member
                    .get("new_chat_member")
                    .and_then(Value::as_object);
                let user = new_member.and_then(|record| record.get("user")).and_then(Value::as_object);
                let status = new_member.and_then(|record| record.get("status")).and_then(Value::as_str);
                match user {
                    Some(user_record) => {
                        js_string_value(user_record.get("id"))? == bot_id
                            && matches!(status, Some("left") | Some("kicked"))
                    }
                    None => false,
                }
            } else {
                match (update.get("message").and_then(Value::as_object), update) {
                    (Some(message), _) => {
                        let chat_matches = message
                            .get("chat")
                            .and_then(Value::as_object)
                            .and_then(|chat| js_string_value(chat.get("id")).ok())
                            .is_some_and(|id| id == chat_id);
                        chat_matches
                            && (message.get("migrate_to_chat_id").is_some()
                                || message
                                    .get("left_chat_member")
                                    .and_then(Value::as_object)
                                    .and_then(|member| js_string_value(member.get("id")).ok())
                                    .is_some_and(|id| id == bot_id))
                    }
                    _ => false,
                }
            };
            bool_result(result)
        }
        "migration" => {
            let update = request
                .get("update")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let chat_id = field_str(&request, "chatId").ok_or_else(invalid)?;
            let result = (|| -> Option<String> {
                let message = update.get("message")?.as_object()?;
                let chat = message.get("chat")?.as_object()?;
                if js_string_value(chat.get("id")).ok()? != chat_id {
                    return None;
                }
                match message.get("migrate_to_chat_id") {
                    Some(Value::Number(number)) => number
                        .as_f64()
                        .and_then(|candidate| js_number_string(candidate).ok()),
                    Some(Value::String(text)) => Some(text.clone()),
                    _ => None,
                }
            })();
            nullable_string_result(result)
        }
        "threadKeyOf" => {
            let chat_type = field_str(&request, "chatType");
            let thread_id = field_num(&request, "messageThreadId");
            let value = if chat_type == Some("private") {
                "dm".to_string()
            } else if field_bool(&request, "isForum").unwrap_or(false) {
                let topic = if field_bool(&request, "isTopicMessage").unwrap_or(false)
                    && thread_id.is_some_and(|candidate| candidate != 0.0)
                {
                    js_number_string(thread_id.unwrap_or(0.0))?
                } else {
                    "0".to_string()
                };
                format!("t{topic}")
            } else if thread_id.is_some_and(|candidate| candidate != 0.0) {
                js_number_string(thread_id.unwrap_or(0.0))?
            } else if field_bool(&request, "hasReply").unwrap_or(false) {
                match field_str(&request, "threadOfReply") {
                    Some(existing) => existing.to_string(),
                    None => js_number_string(field_num(&request, "replyMessageId").ok_or_else(invalid)?)?,
                }
            } else {
                js_number_string(field_num(&request, "ownMessageId").ok_or_else(invalid)?)?
            };
            string_result(value)
        }
        "placement" => {
            let reply_thread_id = field_str(&request, "replyThreadId").unwrap_or("");
            let mut parts = reply_thread_id.split(':');
            let thread_key = parts.next().unwrap_or("");
            let reply_to = parts.next().unwrap_or("");
            let topic = if let Some(rest) = thread_key.strip_prefix('t') {
                js_number(rest)
            } else {
                0.0
            };
            let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
            let reply_id = if digits(reply_to) {
                js_number(reply_to)
            } else if digits(thread_key) {
                js_number(thread_key)
            } else {
                0.0
            };
            let mut out = Map::new();
            if is_safe_integer(topic) && topic > 0.0 {
                out.insert(
                    "message_thread_id".to_string(),
                    Number::from_f64(topic).map_or(Value::Null, Value::Number),
                );
            }
            if is_safe_integer(reply_id) && reply_id > 0.0 {
                let mut parameters = Map::new();
                parameters.insert(
                    "message_id".to_string(),
                    Number::from_f64(reply_id).map_or(Value::Null, Value::Number),
                );
                parameters.insert(
                    "allow_sending_without_reply".to_string(),
                    Value::Bool(true),
                );
                out.insert("reply_parameters".to_string(), Value::Object(parameters));
            }
            Ok(Value::Object(out))
        }
        "threadKey" => {
            let reply_thread_id = field_str(&request, "replyThreadId");
            let value = match reply_thread_id {
                None => "dm".to_string(),
                Some(text) => text.split(':').next().unwrap_or("").to_string(),
            };
            string_result(value)
        }
        "replyThreadKeyFromSnapshot" => {
            let thread_key = field_str(&request, "threadKey").ok_or_else(invalid)?;
            let answered = request.get("answeredId").and_then(Value::as_f64);
            let value = if answered.is_some() {
                field_str(&request, "rememberedThreadKey")
                    .map(str::to_string)
                    .unwrap_or_else(|| thread_key.to_string())
            } else {
                thread_key.to_string()
            };
            string_result(value)
        }
        "withoutMention" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let entities = request
                .get("entities")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let bot_id = field_str(&request, "botId").ok_or_else(invalid)?;
            let bot_username = field_str(&request, "botUsername").unwrap_or("");
            let (cleaned, mentioned) = without_mention(text, entities, bot_id, bot_username)?;
            let mut out = Map::new();
            out.insert("text".to_string(), Value::String(cleaned));
            out.insert("mentioned".to_string(), Value::Bool(mentioned));
            Ok(Value::Object(out))
        }
        "inboundFiles" => {
            let message = request
                .get("message")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(inbound_files(message)));
            Ok(Value::Object(result))
        }
        "fileNames" => {
            let files = request
                .get("files")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            string_result(file_names(files))
        }
        "personName" => {
            let record = request
                .get("value")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            string_result(person_name(record))
        }
        "sentAt" => {
            let seconds = field_num(&request, "date").unwrap_or_else(|| {
                field_num(&request, "nowSeconds").unwrap_or(f64::NAN)
            });
            string_result(iso_string(seconds * 1000.0)?)
        }
        "messageEvent" => message_event_op(&request),
        "messageBuild" => message_build_op(&request),
        "callbackEvent" => callback_event_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_telegram_updates_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_telegram_updates_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
