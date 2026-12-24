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

fn message_text(request: &Value) -> Result<Value, String> {
    let fields = [
        nullable_string_field(request, "conversation")?,
        nullable_string_field(request, "extendedText")?,
        nullable_string_field(request, "imageCaption")?,
        nullable_string_field(request, "videoCaption")?,
        nullable_string_field(request, "documentCaption")?,
    ];
    let contacts = string_field(request, "contactsText")?;
    let selected = fields
        .into_iter()
        .flatten()
        .next()
        .unwrap_or(contacts);
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        Value::String(trim_js_ascii(&selected).to_string()),
    );
    Ok(Value::Object(result))
}

fn context_kind(request: &Value) -> Result<Value, String> {
    let checks = [
        ("extendedText", "extendedText"),
        ("image", "image"),
        ("video", "video"),
        ("document", "document"),
        ("audio", "audio"),
        ("contact", "contact"),
        ("contactsArray", "contactsArray"),
    ];
    let mut selected: Option<String> = None;
    for (field, value) in checks {
        if bool_field(request, field)? {
            selected = Some(value.to_string());
            break;
        }
    }
    let mut result = Map::new();
    result.insert(
        "kind".to_string(),
        selected.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn thread_key(request: &Value) -> Result<Value, String> {
    let reply_thread_id = nullable_string_field(request, "replyThreadId")?;
    let base = reply_thread_id.as_deref().unwrap_or("dm");
    let key = base.split(':').next().unwrap_or("dm");
    let mut result = Map::new();
    result.insert("key".to_string(), Value::String(key.to_string()));
    Ok(Value::Object(result))
}

fn quote_id(request: &Value) -> Result<Value, String> {
    let reply_thread_id = nullable_string_field(request, "replyThreadId")?;
    let selected = match reply_thread_id.as_deref() {
        None => None,
        Some(value) => {
            let mut parts = value.split(':');
            let thread_key = parts.next().unwrap_or("");
            let reply_to = parts.next().unwrap_or("");
            if !reply_to.is_empty() {
                Some(reply_to.to_string())
            } else if !thread_key.is_empty() && thread_key != "dm" {
                Some(thread_key.to_string())
            } else {
                None
            }
        }
    };
    let mut result = Map::new();
    result.insert(
        "quoteId".to_string(),
        selected.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn first_copy_id(request: &Value) -> Result<Value, String> {
    let raw = match request.get("levels") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut selected: Option<String> = None;
    for item in &raw {
        let second_upload = bool_field(item, "secondUpload")?;
        let parent_id = nullable_string_field(item, "parentId")?;
        if second_upload {
            selected = parent_id;
            break;
        }
    }
    let mut result = Map::new();
    result.insert(
        "copyId".to_string(),
        selected.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn saved_change(request: &Value) -> Result<Value, String> {
    let change_type: Option<f64> = match request.get("type") {
        None | Some(Value::Null) => None,
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if !value.is_finite() {
                return Err(invalid());
            }
            Some(value)
        }
        Some(_) => return Err(invalid()),
    };
    let revoke_type = match request.get("revokeType") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let edit_type = match request.get("editType") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let changed = change_type.is_some_and(|value| value == revoke_type || value == edit_type);
    let mut result = Map::new();
    result.insert("changed".to_string(), Value::Bool(changed));
    Ok(Value::Object(result))
}

fn extension(request: &Value) -> Result<Value, String> {
    let mime_type = nullable_string_field(request, "mimeType")?;
    let fallback = string_field(request, "fallback")?;
    let subtype = mime_type
        .as_deref()
        .and_then(|value| value.split(';').next())
        .and_then(|value| value.split('/').nth(1))
        .map(trim_js_ascii)
        .unwrap_or("");
    let valid = !subtype.is_empty()
        && subtype.len() <= 12
        && subtype
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '+' | '-'));
    let value = if valid {
        subtype.replacen("jpeg", "jpg", 1)
    } else {
        fallback
    };
    let mut result = Map::new();
    result.insert("extension".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn directions(request: &Value) -> Result<Value, String> {
    let own_chat = bool_field(request, "ownChat")?;
    let own_number = nullable_string_field(request, "ownNumber")?;
    let raw = match request.get("authorIds") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut out: Vec<Value> = Vec::with_capacity(raw.len());
    for item in &raw {
        let author_id = match item {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            _ => return Err(invalid()),
        };
        let direction = if own_chat || author_id.is_empty() {
            Value::Null
        } else if own_number.as_deref() == Some(author_id.as_str()) {
            Value::String("outgoing".to_string())
        } else {
            Value::String("incoming".to_string())
        };
        out.push(direction);
    }
    let mut result = Map::new();
    result.insert("directions".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn masked_number(request: &Value) -> Result<Value, String> {
    let number = string_field(request, "number")?;
    let len = number.chars().count();
    let masked = if len <= 4 {
        number.clone()
    } else {
        let tail: String = number.chars().skip(len - 4).collect();
        format!("+{}{tail}", "•".repeat(len - 4))
    };
    let mut result = Map::new();
    result.insert("masked".to_string(), Value::String(masked));
    Ok(Value::Object(result))
}

fn dedup_key(request: &Value) -> Result<Value, String> {
    let chat = nullable_string_field(request, "chat")?;
    let id = nullable_string_field(request, "id")?;
    let key = match (chat.as_deref(), id.as_deref()) {
        (Some(chat_value), Some(id_value)) if !chat_value.is_empty() && !id_value.is_empty() => {
            Some(format!("{chat_value}:{id_value}"))
        }
        _ => None,
    };
    let mut result = Map::new();
    result.insert(
        "key".to_string(),
        key.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn saved_name_part(request: &Value) -> Result<Value, String> {
    let name = string_field(request, "name")?;
    let mut cleaned = String::with_capacity(name.len());
    let mut in_run = false;
    for ch in name.chars() {
        if ch.is_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            cleaned.push(ch);
            in_run = false;
        } else if !in_run {
            cleaned.push('_');
            in_run = true;
        }
    }
    let stripped: String = cleaned
        .trim_start_matches(['.', '_'])
        .to_string();
    let chars: Vec<char> = stripped.chars().collect();
    let tail = if chars.len() > 100 {
        chars[chars.len() - 100..].iter().collect::<String>()
    } else {
        stripped
    };
    let mut result = Map::new();
    result.insert("part".to_string(), Value::String(tail));
    Ok(Value::Object(result))
}

fn replace_captures_wa<F: FnMut(&fancy_regex::Captures<'_>) -> String>(
    text: &str,
    pattern: &str,
    mut replacer: F,
) -> String {
    let Ok(re) = fancy_regex::Regex::new(pattern) else {
        return text.to_string();
    };
    let mut out = String::new();
    let mut last = 0usize;
    for captures in re.captures_iter(text) {
        let Ok(found) = captures else {
            continue;
        };
        let Some(whole) = found.get(0) else {
            continue;
        };
        out.push_str(&text[last..whole.start()]);
        out.push_str(&replacer(&found));
        last = whole.end();
    }
    out.push_str(&text[last..]);
    out
}

fn with_mentions(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let mut result = text;
    if let Some(items) = request.get("mentions").and_then(Value::as_array) {
        for item in items {
            let Some(record) = item.as_object() else {
                continue;
            };
            let Some(user) = record.get("user").and_then(Value::as_str) else {
                continue;
            };
            if user.is_empty() {
                continue;
            }
            let is_me = record.get("isMe").and_then(Value::as_bool) == Some(true);
            let replacement = if is_me { String::new() } else { format!("@{user}") };
            result = result.replace(&format!("@{user}"), &replacement);
        }
    }
    let mut collapsed = String::new();
    let mut run_length = 0usize;
    for ch in result.chars() {
        if ch.is_whitespace() {
            run_length += 1;
            if run_length == 1 {
                collapsed.push(ch);
            }
        } else {
            if run_length >= 2 {
                collapsed.pop();
                collapsed.push(' ');
            }
            run_length = 0;
            collapsed.push(ch);
        }
    }
    if run_length >= 2 {
        collapsed.pop();
        collapsed.push(' ');
    }
    let mut map = Map::new();
    map.insert("value".to_string(), Value::String(collapsed.trim().to_string()));
    Ok(Value::Object(map))
}

fn contact_value_wa(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut stage: Vec<char> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '\\' && index + 1 < chars.len() && (chars[index + 1] == 'n' || chars[index + 1] == 'N') {
            stage.push(' ');
            index += 2;
        } else {
            stage.push(chars[index]);
            index += 1;
        }
    }
    let mut unescaped: Vec<char> = Vec::new();
    let mut index = 0usize;
    while index < stage.len() {
        if stage[index] == '\\'
            && index + 1 < stage.len()
            && (stage[index + 1] == ',' || stage[index + 1] == ';' || stage[index + 1] == '\\')
        {
            unescaped.push(stage[index + 1]);
            index += 2;
        } else {
            unescaped.push(stage[index]);
            index += 1;
        }
    }
    let mut joined = String::new();
    let mut in_space = false;
    for ch in unescaped {
        if ch.is_whitespace() {
            if !in_space {
                joined.push(' ');
            }
            in_space = true;
        } else {
            in_space = false;
            joined.push(ch);
        }
    }
    let trimmed = joined.trim();
    let units: Vec<u16> = trimmed.encode_utf16().take(128).collect();
    String::from_utf16_lossy(&units).to_string()
}

fn vcard_fields_wa(vcard: Option<&str>) -> (String, Vec<String>) {
    let raw = vcard.unwrap_or("");
    let chars: Vec<char> = raw.chars().collect();
    let mut unfolded: Vec<char> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '\r'
            && index + 2 < chars.len()
            && chars[index + 1] == '\n'
            && (chars[index + 2] == ' ' || chars[index + 2] == '\t')
        {
            index += 3;
            continue;
        }
        if chars[index] == '\n' && index + 1 < chars.len() && (chars[index + 1] == ' ' || chars[index + 1] == '\t') {
            index += 2;
            continue;
        }
        unfolded.push(chars[index]);
        index += 1;
    }
    let unfolded_text: String = unfolded.into_iter().collect();
    let normalized = unfolded_text.replace("\r\n", "\n");
    let mut full_name = String::new();
    let mut structured_name = String::new();
    let mut phones: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        let Some(colon) = line.find(':') else {
            continue;
        };
        let key_part = line[..colon].split(';').next().unwrap_or("");
        let key_last = key_part.split('.').next_back().unwrap_or("");
        let key = key_last.trim().to_uppercase();
        let value = contact_value_wa(&line[colon + 1..]);
        if value.is_empty() {
            continue;
        }
        if key == "FN" {
            if full_name.is_empty() {
                full_name = value;
            }
        } else if key == "N" {
            if structured_name.is_empty() {
                structured_name = contact_value_wa(&value.replace(';', " "));
            }
        } else if key == "TEL" && phones.len() < 5 {
            let stripped = if value.len() >= 4 && value[..4].eq_ignore_ascii_case("tel:") {
                value[4..].trim().to_string()
            } else {
                value.trim().to_string()
            };
            phones.push(stripped);
        }
    }
    let kept: Vec<String> = phones.into_iter().filter(|phone| !phone.is_empty()).collect();
    (if full_name.is_empty() { structured_name } else { full_name }, kept)
}

fn contacts_text(request: &Value) -> Result<Value, String> {
    let mut lines: Vec<String> = Vec::new();
    if let Some(items) = request.get("contacts").and_then(Value::as_array) {
        for item in items.iter().take(20) {
            let Some(record) = item.as_object() else {
                continue;
            };
            let display_name = record.get("displayName").and_then(Value::as_str).unwrap_or("");
            let vcard = record.get("vcard").and_then(Value::as_str);
            let (card_name, phones) = vcard_fields_wa(vcard);
            let contact_name = contact_value_wa(display_name);
            let name = if contact_name.is_empty() { card_name } else { contact_name };
            let mut parts: Vec<String> = Vec::new();
            if !name.is_empty() {
                parts.push(name);
            }
            let joined_phones = phones.join(", ");
            if !joined_phones.is_empty() {
                parts.push(joined_phones);
            }
            let details = parts.join(" ");
            lines.push(if details.is_empty() {
                "[Contact]".to_string()
            } else {
                format!("[Contact: {details}]")
            });
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(lines.join("\n")));
    Ok(Value::Object(result))
}

fn split_code_spans_wa(line: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = line.chars().collect();
    let mut parts: Vec<(String, bool)> = Vec::new();
    let mut index = 0usize;
    let mut plain_start = 0usize;
    while index < chars.len() {
        if chars[index] == '`' {
            let mut cursor = index + 1;
            let mut found: Option<usize> = None;
            while cursor < chars.len() {
                if chars[cursor] == '`' {
                    found = Some(cursor);
                    break;
                }
                cursor += 1;
            }
            if let Some(end) = found {
                if end > index + 1 {
                    if plain_start < index {
                        parts.push((chars[plain_start..index].iter().collect(), false));
                    }
                    parts.push((chars[index..=end].iter().collect(), true));
                    index = end + 1;
                    plain_start = index;
                    continue;
                }
            }
        }
        index += 1;
    }
    if plain_start < chars.len() {
        parts.push((chars[plain_start..].iter().collect(), false));
    }
    if parts.is_empty() {
        parts.push((String::new(), false));
    }
    parts
}

fn inline_text_wa(text: &str) -> String {
    let linked = replace_captures_wa(text, r"!?\[([^\]]+)\]\((\S+?)\)", |found| {
        let label = found.get(1).map(|group| group.as_str()).unwrap_or("");
        let url = found.get(2).map(|group| group.as_str()).unwrap_or("");
        if label == url {
            url.to_string()
        } else {
            format!("{label} ({url})")
        }
    });
    let bolded = replace_captures_wa(&linked, r"\*\*(.+?)\*\*|__(.+?)__", |found| {
        let inner = found
            .get(1)
            .map(|group| group.as_str().to_string())
            .or_else(|| found.get(2).map(|group| group.as_str().to_string()))
            .unwrap_or_default();
        format!("\u{e00f}{inner}\u{e00f}")
    });
    let italic = replace_captures_wa(&bolded, r"(^|[^\w*])\*(?!\s)([^*\n]+?)\*(?!\w)", |found| {
        let first = found.get(1).map(|group| group.as_str()).unwrap_or("");
        let inner = found.get(2).map(|group| group.as_str()).unwrap_or("");
        format!("{first}_{inner}_")
    });
    let struck = replace_captures_wa(&italic, r"~~(.+?)~~", |found| {
        let inner = found.get(1).map(|group| group.as_str()).unwrap_or("");
        format!("~{inner}~")
    });
    struck.replace('\u{e00f}', "*")
}

fn inline_line_wa(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut cursor = 0usize;
    let mut leading = 0usize;
    while cursor < chars.len() && chars[cursor].is_whitespace() && leading < 3 {
        cursor += 1;
        leading += 1;
    }
    let mut hashes = 0usize;
    while cursor + hashes < chars.len() && chars[cursor + hashes] == '#' {
        hashes += 1;
    }
    let is_heading = (1..=6).contains(&hashes)
        && cursor + hashes < chars.len()
        && chars[cursor + hashes].is_whitespace();
    let body: String = if is_heading {
        let mut start = cursor + hashes;
        while start < chars.len() && chars[start].is_whitespace() {
            start += 1;
        }
        chars[start..].iter().collect()
    } else {
        line.to_string()
    };
    let mut converted = String::new();
    for (part, is_code) in split_code_spans_wa(&body) {
        if is_code && part.chars().count() > 1 {
            converted.push_str(&part);
        } else {
            converted.push_str(&inline_text_wa(&part));
        }
    }
    let converted_chars: Vec<char> = converted.chars().collect();
    let mut lead = 0usize;
    while lead < converted_chars.len() && converted_chars[lead].is_whitespace() {
        lead += 1;
    }
    let bulleted = if lead < converted_chars.len()
        && (converted_chars[lead] == '*' || converted_chars[lead] == '+')
        && lead + 1 < converted_chars.len()
        && converted_chars[lead + 1].is_whitespace()
    {
        let mut rest = lead + 1;
        while rest < converted_chars.len() && converted_chars[rest].is_whitespace() {
            rest += 1;
        }
        let prefix: String = converted_chars[..lead].iter().collect();
        let tail: String = converted_chars[rest..].iter().collect();
        format!("{prefix}• {tail}")
    } else {
        converted.clone()
    };
    if is_heading {
        format!("*{}*", bulleted.trim())
    } else {
        bulleted
    }
}

fn whats_app_text(request: &Value) -> Result<Value, String> {
    let markdown = string_field(request, "markdown")?;
    let mut out: Vec<String> = Vec::new();
    let mut in_fence = false;
    for line in markdown.split('\n') {
        let trimmed_start = line.trim_start();
        if trimmed_start.starts_with("```") {
            in_fence = !in_fence;
            out.push(trimmed_start.chars().take(3).collect());
            continue;
        }
        out.push(if in_fence { line.to_string() } else { inline_line_wa(line) });
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(out.join("\n")));
    Ok(Value::Object(result))
}

fn wr_op_contact_value(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let raw = record.get("value").and_then(Value::as_str).unwrap_or("");
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let step1 = raw.replace("\\n", " ");
    let mut step2 = String::new();
    let mut chars = step1.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\\' {
            match chars.peek() {
                Some(&next) if next == ',' || next == ';' || next == '\\' => {
                    step2.push(chars.next().unwrap_or(character));
                }
                _ => step2.push(character),
            }
        } else {
            step2.push(character);
        }
    }
    let mut collapsed = String::new();
    let mut in_run = false;
    for character in step2.chars() {
        if character.is_whitespace() {
            if !in_run {
                collapsed.push(' ');
                in_run = true;
            }
        } else {
            collapsed.push(character);
            in_run = false;
        }
    }
    let trimmed = collapsed.trim();
    let units: Vec<u16> = trimmed.encode_utf16().collect();
    let cleaned = String::from_utf16_lossy(&units[..limit.min(units.len())]).to_string();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(cleaned));
    Ok(Value::Object(result))
}

fn wr_clean_contact(raw: &str, limit: usize) -> String {
    let step1 = raw.replace("\\n", " ");
    let mut step2 = String::new();
    let mut chars = step1.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\\' {
            match chars.peek() {
                Some(&next) if next == ',' || next == ';' || next == '\\' => {
                    step2.push(chars.next().unwrap_or(character));
                }
                _ => step2.push(character),
            }
        } else {
            step2.push(character);
        }
    }
    let mut collapsed = String::new();
    let mut in_run = false;
    for character in step2.chars() {
        if character.is_whitespace() {
            if !in_run {
                collapsed.push(' ');
                in_run = true;
            }
        } else {
            collapsed.push(character);
            in_run = false;
        }
    }
    let trimmed = collapsed.trim();
    let units: Vec<u16> = trimmed.encode_utf16().collect();
    String::from_utf16_lossy(&units[..limit.min(units.len())]).to_string()
}

fn wr_op_vcard_fields(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let raw = record.get("vcard").and_then(Value::as_str).unwrap_or("");
    let phone_limit = record.get("phoneLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let contact_limit = record.get("contactLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let raw_chars: Vec<char> = raw.chars().collect();
    let mut folded = String::new();
    let mut index = 0usize;
    while index < raw_chars.len() {
        if raw_chars[index] == '\r'
            && raw_chars.get(index + 1) == Some(&'\n')
            && matches!(raw_chars.get(index + 2), Some(' ') | Some('\t'))
        {
            index += 3;
        } else if raw_chars[index] == '\n' && matches!(raw_chars.get(index + 1), Some(' ') | Some('\t')) {
            index += 2;
        } else {
            folded.push(raw_chars[index]);
            index += 1;
        }
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut folded_chars = folded.chars().peekable();
    while let Some(character) = folded_chars.next() {
        if character == '\r' && folded_chars.peek() == Some(&'\n') {
            folded_chars.next();
            lines.push(std::mem::take(&mut current));
        } else if character == '\n' {
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(character);
        }
    }
    lines.push(current);
    let mut full_name = String::new();
    let mut structured_name = String::new();
    let mut phones: Vec<String> = Vec::new();
    for line in &lines {
        let Some(colon) = line.find(':') else {
            continue;
        };
        let key_part = &line[..colon];
        let first_segment = key_part.split(';').next().unwrap_or("");
        let last_segment = first_segment.rsplit('.').next().unwrap_or("");
        let key = last_segment.trim().to_uppercase();
        let value = wr_clean_contact(&line[colon + 1..], contact_limit);
        if value.is_empty() {
            continue;
        }
        if key == "FN" {
            if full_name.is_empty() {
                full_name = value;
            }
        } else if key == "N" {
            if structured_name.is_empty() {
                structured_name = wr_clean_contact(&value.replace(';', " "), contact_limit);
            }
        } else if key == "TEL" && phones.len() < phone_limit {
            let stripped = match value.get(..4) {
                Some(head) if head.eq_ignore_ascii_case("tel:") => &value[4..],
                _ => value.as_str(),
            };
            phones.push(stripped.trim().to_string());
        }
    }
    let name = if !full_name.is_empty() {
        full_name
    } else {
        structured_name
    };
    let kept_phones: Vec<Value> = phones
        .into_iter()
        .filter(|phone| !phone.is_empty())
        .map(Value::String)
        .collect();
    let mut out = Map::new();
    out.insert("name".to_string(), Value::String(name));
    out.insert("phones".to_string(), Value::Array(kept_phones));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn wr_op_contact_line(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let cleaned = text_of("cleanedName");
    let name = if cleaned.is_empty() {
        text_of("cardName")
    } else {
        cleaned
    };
    let mut parts: Vec<String> = Vec::new();
    if !name.is_empty() {
        parts.push(name);
    }
    let phones = text_of("phonesJoin");
    if !phones.is_empty() {
        parts.push(phones);
    }
    let details = parts.join(" ");
    let line = if details.is_empty() {
        "[Contact]".to_string()
    } else {
        format!("[Contact: {details}]")
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(line));
    Ok(Value::Object(result))
}

fn wr_replace_links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        let mut matched: Option<(usize, String, String)> = None;
        let mut p = i;
        if chars[p] == '!' {
            if p + 1 < chars.len() && chars[p + 1] == '[' {
                p += 1;
            } else {
                out.push(chars[i]);
                i += 1;
                continue;
            }
        }
        if chars[p] == '[' {
            let label_start = p + 1;
            let mut close = None;
            let mut scan = label_start;
            while scan < chars.len() {
                if chars[scan] == ']' {
                    close = Some(scan);
                    break;
                }
                scan += 1;
            }
            if let Some(close_at) = close {
                if close_at > label_start && chars.get(close_at + 1) == Some(&'(') {
                    let url_start = close_at + 2;
                    let mut scan_url = url_start;
                    let mut url_end = None;
                    while scan_url < chars.len() {
                        if chars[scan_url].is_whitespace() {
                            break;
                        }
                        if chars[scan_url] == ')' {
                            url_end = Some(scan_url);
                            break;
                        }
                        scan_url += 1;
                    }
                    if let Some(end_at) = url_end {
                        if end_at > url_start {
                            let label: String = chars[label_start..close_at].iter().collect();
                            let url: String = chars[url_start..end_at].iter().collect();
                            matched = Some((end_at + 1, label, url));
                        }
                    }
                }
            }
        }
        match matched {
            Some((next, label, url)) => {
                if label == url {
                    out.push_str(&url);
                } else {
                    out.push_str(&label);
                    out.push_str(" (");
                    out.push_str(&url);
                    out.push(')');
                }
                i = next;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

fn wr_replace_marked(text: &str, marker: &[char], wrap: &dyn Fn(&str) -> String) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        let mut found: Option<(usize, usize)> = None;
        if i + 1 < chars.len() && chars[i] == marker[0] && chars[i + 1] == marker[1] {
            let mut scan = i + 2;
            while scan + 1 < chars.len() {
                if chars[scan] == '\n' {
                    break;
                }
                if scan > i + 2 && chars[scan] == marker[0] && chars[scan + 1] == marker[1] {
                    found = Some((scan, scan + 2));
                    break;
                }
                scan += 1;
            }
        }
        match found {
            Some((close_at, next)) => {
                let inner: String = chars[i + 2..close_at].iter().collect();
                out.push_str(&wrap(&inner));
                i = next;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

fn wr_replace_bold(text: &str) -> String {
    let star = wr_replace_marked(text, &['*', '*'], &|inner: &str| format!("\u{e00f}{inner}\u{e00f}"));
    let underscore = wr_replace_marked(&star, &['_', '_'], &|inner: &str| format!("\u{e00f}{inner}\u{e00f}"));
    underscore
}

fn wr_replace_italic(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let is_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        let mut matched: Option<(usize, String)> = None;
        let prefix_ok = i == 0 || !(is_word(chars[i - 1]) || chars[i - 1] == '*');
        if prefix_ok && chars[i] == '*' && i + 1 < chars.len() && !chars[i + 1].is_whitespace() {
            let mut scan = i + 2;
            while scan < chars.len() {
                if chars[scan] == '\n' {
                    break;
                }
                if chars[scan] == '*' {
                    let boundary_ok = match chars.get(scan + 1) {
                        None => true,
                        Some(character) => !is_word(*character),
                    };
                    if boundary_ok {
                        let inner: String = chars[i + 1..scan].iter().collect();
                        matched = Some((scan + 1, inner));
                    }
                    break;
                }
                scan += 1;
            }
        }
        match matched {
            Some((next, inner)) => {
                out.push('_');
                out.push_str(&inner);
                out.push('_');
                i = next;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

fn wr_inline_text(text: &str) -> String {
    let linked = wr_replace_links(text);
    let bolded = wr_replace_bold(&linked);
    let italic = wr_replace_italic(&bolded);
    let struck = wr_replace_marked(&italic, &['~', '~'], &|inner: &str| format!("~{inner}~"));
    struck.replace('\u{e00f}', "*")
}

fn wr_convert_code_spans(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut segment_start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '`' {
            let mut scan = i + 1;
            let mut close = None;
            while scan < chars.len() {
                if chars[scan] == '`' {
                    close = Some(scan);
                    break;
                }
                scan += 1;
            }
            if let Some(close_at) = close {
                if close_at > i + 1 {
                    let before: String = chars[segment_start..i].iter().collect();
                    out.push_str(&wr_inline_text(&before));
                    let code: String = chars[i..close_at + 1].iter().collect();
                    out.push_str(&code);
                    i = close_at + 1;
                    segment_start = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    let tail: String = chars[segment_start..].iter().collect();
    out.push_str(&wr_inline_text(&tail));
    out
}

fn wr_inline_line(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut idx = 0usize;
    let mut skipped = 0usize;
    while idx < chars.len() && chars[idx].is_whitespace() && skipped < 3 {
        idx += 1;
        skipped += 1;
    }
    let hash_start = idx;
    while idx < chars.len() && chars[idx] == '#' {
        idx += 1;
    }
    let hash_count = idx - hash_start;
    let heading_rest: Option<String> = if hash_count >= 1 && hash_count <= 6 && idx < chars.len() && chars[idx].is_whitespace() {
        let mut rest = idx;
        while rest < chars.len() && chars[rest].is_whitespace() {
            rest += 1;
        }
        Some(chars[rest..].iter().collect())
    } else {
        None
    };
    let body = heading_rest.clone().unwrap_or_else(|| line.to_string());
    let converted = wr_convert_code_spans(&body);
    let bullet = {
        let bullet_chars: Vec<char> = converted.chars().collect();
        let mut pos = 0usize;
        while pos < bullet_chars.len() && bullet_chars[pos].is_whitespace() {
            pos += 1;
        }
        if pos < bullet_chars.len() && (bullet_chars[pos] == '*' || bullet_chars[pos] == '+') {
            let mut after = pos + 1;
            if after < bullet_chars.len() && bullet_chars[after].is_whitespace() {
                while after < bullet_chars.len() && bullet_chars[after].is_whitespace() {
                    after += 1;
                }
                let leading: String = bullet_chars[..pos].iter().collect();
                let rest: String = bullet_chars[after..].iter().collect();
                format!("{leading}• {rest}")
            } else {
                converted.clone()
            }
        } else {
            converted.clone()
        }
    };
    match heading_rest {
        Some(_) => format!("*{}*", bullet.trim()),
        None => bullet,
    }
}

fn wr_op_inline_line(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let line = record.get("line").and_then(Value::as_str).unwrap_or("");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(wr_inline_line(line)));
    Ok(Value::Object(result))
}

fn wr_op_inline_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(wr_inline_text(text)));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "whatsAppInlineText" => wr_op_inline_text(&request),
        "whatsAppInlineLine" => wr_op_inline_line(&request),
        "whatsAppContactLine" => wr_op_contact_line(&request),
        "whatsAppVcardFields" => wr_op_vcard_fields(&request),
        "whatsAppContactValue" => wr_op_contact_value(&request),
        "messageText" => message_text(&request),
        "contextKind" => context_kind(&request),
        "threadKey" => thread_key(&request),
        "quoteId" => quote_id(&request),
        "firstCopyId" => first_copy_id(&request),
        "savedChange" => saved_change(&request),
        "extension" => extension(&request),
        "directions" => directions(&request),
        "maskedNumber" => masked_number(&request),
        "dedupKey" => dedup_key(&request),
        "savedNamePart" => saved_name_part(&request),
        "withMentions" => with_mentions(&request),
        "contactsText" => contacts_text(&request),
        "whatsAppText" => whats_app_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_render_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_render_next(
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
