use serde_json::{Map, Value, json};
use std::path::Path;

const DEFAULT_PROVIDER_ACCOUNT_ID: &str = "default";
const AVATAR_HUES: [f64; 10] = [
    0.0, 30.0, 55.0, 100.0, 150.0, 185.0, 215.0, 245.0, 280.0, 320.0,
];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn string_field(input: &Map<String, Value>, key: &str) -> Result<String, String> {
    Ok(text_field(input, key)?.to_string())
}

fn opt_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn optional_string_list(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number
            .as_f64()
            .is_some_and(|value| value != 0.0 && !value.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn js_same(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => match (left, right) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
            _ => false,
        },
        _ => false,
    }
}

fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')
}

fn is_hex_byte(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn is_uuid_v4_text(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        let ok = match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            14 => *byte == b'4',
            19 => matches!(*byte, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => is_hex_byte(*byte),
        };
        if !ok {
            return false;
        }
    }
    true
}

fn is_generated_agent_id(id: &str) -> bool {
    if let Some(rest) = id.strip_prefix("agent-") {
        is_uuid_v4_text(rest)
    } else if let Some(rest) = id.strip_prefix("bot-") {
        is_uuid_v4_text(rest)
    } else {
        false
    }
}

fn legacy_agent_id(id: &str) -> String {
    if let Some(rest) = id.strip_prefix("agent-")
        && is_uuid_v4_text(rest)
    {
        return format!("bot-{rest}");
    }
    id.to_string()
}

fn is_agent_provider(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text))
            if matches!(
                text.as_str(),
                "codex"
                    | "claude"
                    | "grok"
                    | "opencode"
                    | "antigravity"
                    | "cursor"
                    | "cline"
                    | "pi"
                    | "muse"
                    | "inception"
                    | "deepseek"
                    | "openrouter"
                    | "hermes"
                    | "acp"
                    | "kimi"
                    | "devin"
                    | "copilot"
                    | "mistral"
            )
    )
}

fn is_reasoning_effort(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text))
            if matches!(
                text.as_str(),
                "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
            )
    )
}

fn is_agent_model(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let length = utf16_len(text);
    if length == 0 || length > 160 {
        return false;
    }
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes.iter().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                *byte,
                b'.' | b'_' | b':' | b'/' | b'[' | b']' | b',' | b'=' | b'-'
            )
    })
}

fn is_agent_access(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text)) if matches!(text.as_str(), "full" | "workspace")
    )
}

fn is_boolean_value(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(_)))
}

fn is_agent_additional_folders(value: Option<&Value>) -> bool {
    let Some(Value::Array(items)) = value else {
        return false;
    };
    items.len() <= 32
        && items.iter().all(|item| match item {
            Value::String(text) => {
                let length = utf16_len(text);
                length > 0 && length <= 4096
            }
            _ => false,
        })
}

fn is_browser_profile_id(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let bytes = text.as_bytes();
    bytes.len() == 32 && bytes.iter().all(|byte| is_lower_hex(*byte))
}

fn is_busy_message_mode(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text)) if matches!(text.as_str(), "queue" | "steer")
    )
}

fn is_agent_task_limit(value: Option<&Value>) -> bool {
    let Some(Value::Number(number)) = value else {
        return false;
    };
    let Some(value) = number.as_f64() else {
        return false;
    };
    value.fract() == 0.0 && (1.0..=4.0).contains(&value)
}

fn is_provider_account_id(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    if text == "default" {
        return true;
    }
    let bytes = text.as_bytes();
    bytes.len() == 17 && bytes[0] == b'a' && bytes[1..].iter().all(|byte| is_lower_hex(*byte))
}

fn is_avatar_color(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let bytes = text.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|byte| is_lower_hex(*byte))
}

fn is_avatar_hue(value: Option<&Value>) -> bool {
    let Some(Value::Number(number)) = value else {
        return false;
    };
    let Some(value) = number.as_f64() else {
        return false;
    };
    AVATAR_HUES.contains(&value)
}

fn is_avatar_seed(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    bytes
        .iter()
        .all(|byte| matches!(*byte, b'a'..=b'z' | b'0'..=b'9' | b':' | b'-'))
}

fn is_speech_voice(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text))
            if matches!(
                text.as_str(),
                "F1" | "F2" | "F3" | "F4" | "F5" | "M1" | "M2" | "M3" | "M4" | "M5"
            )
    )
}

fn is_codex_live_voice(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text))
            if matches!(
                text.as_str(),
                "juniper"
                    | "maple"
                    | "spruce"
                    | "ember"
                    | "vale"
                    | "breeze"
                    | "arbor"
                    | "sol"
                    | "cove"
                    | "aube"
                    | "bubbie"
                    | "haetsal"
                    | "hanul"
                    | "himari"
                    | "leher"
                    | "miko"
                    | "neer"
                    | "porto"
                    | "rindo"
                    | "rio"
                    | "rivage"
                    | "selva"
                    | "sonna"
                    | "tinta"
                    | "viola"
            )
    )
}

fn is_model_choice(value: Option<&Value>) -> bool {
    let Some(Value::Object(record)) = value else {
        return false;
    };
    if !is_agent_provider(record.get("provider")) || !is_agent_model(record.get("model")) {
        return false;
    }
    match record.get("providerAccountId") {
        None => true,
        Some(field) => is_provider_account_id(Some(field)),
    }
}

fn is_agent_backup_model_choice(value: Option<&Value>) -> bool {
    let Some(Value::Object(record)) = value else {
        return false;
    };
    if !is_model_choice(value) {
        return false;
    }
    match record.get("reasoningEffort") {
        None => true,
        Some(field) => is_reasoning_effort(Some(field)),
    }
}

fn is_agent_backup_models(value: Option<&Value>) -> bool {
    let Some(Value::Object(record)) = value else {
        return false;
    };
    if !is_boolean_value(record.get("automatic")) {
        return false;
    }
    let Some(Value::Array(items)) = record.get("order") else {
        return false;
    };
    items.len() <= 8
        && items
            .iter()
            .all(|item| is_agent_backup_model_choice(Some(item)))
}

fn is_agent_usage_limit_return(value: Option<&Value>) -> bool {
    let Some(Value::Object(record)) = value else {
        return false;
    };
    if !is_model_choice(value) || !is_reasoning_effort(record.get("reasoningEffort")) {
        return false;
    }
    if let Some(cause) = record.get("cause")
        && !matches!(cause, Value::String(_))
    {
        return false;
    }
    for key in ["fastMode", "ultrafast"] {
        if let Some(flag) = record.get(key)
            && !is_boolean_value(Some(flag))
        {
            return false;
        }
    }
    true
}

fn is_agent_pending_runtime(value: Option<&Value>) -> bool {
    let Some(Value::Object(record)) = value else {
        return false;
    };
    is_model_choice(value) && is_reasoning_effort(record.get("reasoningEffort"))
}

fn nonempty(text: &str, maximum: usize) -> bool {
    let length = utf16_len(text);
    length > 0 && length <= maximum
}

fn is_agent_session_setting_overrides(value: Option<&Value>) -> bool {
    let Some(Value::Object(map)) = value else {
        return false;
    };
    if map.len() > 32 {
        return false;
    }
    for (identity, values) in map {
        if !nonempty(identity, 160) {
            return false;
        }
        let Value::Object(inner) = values else {
            return false;
        };
        if inner.len() > 64 {
            return false;
        }
        for (key, entry) in inner {
            let entry_ok = match entry {
                Value::Bool(_) => true,
                Value::String(text) => utf16_len(text) <= 4096,
                _ => false,
            };
            if !nonempty(key, 256) || !entry_ok {
                return false;
            }
        }
    }
    true
}

fn nearest_avatar_hue(color: &str) -> Option<i64> {
    let bytes = color.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let parse = |start: usize| -> Option<u8> {
        u8::from_str_radix(std::str::from_utf8(&bytes[start..start + 2]).ok()?, 16).ok()
    };
    let red = f64::from(parse(1)?) / 255.0;
    let green = f64::from(parse(3)?) / 255.0;
    let blue = f64::from(parse(5)?) / 255.0;
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let delta = max - min;
    let lightness = (max + min) / 2.0;
    let saturation = if delta == 0.0 {
        0.0
    } else {
        delta / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    if saturation < 0.15 {
        return None;
    }
    let sector = if max == red {
        ((green - blue) / delta + 6.0) % 6.0
    } else if max == green {
        (blue - red) / delta + 2.0
    } else {
        (red - green) / delta + 4.0
    };
    let angle = sector * 60.0;
    let mut nearest = AVATAR_HUES[0];
    let mut nearest_distance = f64::INFINITY;
    for hue in AVATAR_HUES {
        let distance = (angle - hue).abs().min(360.0 - (angle - hue).abs());
        if distance < nearest_distance {
            nearest = hue;
            nearest_distance = distance;
        }
    }
    Some(nearest as i64)
}

fn avatar_hue_value(hue: f64) -> Value {
    Value::from(hue as i64)
}

fn apply_avatar_color(
    agent: &mut Map<String, Value>,
    hue: Value,
    color: Option<&Value>,
    hue_changed: bool,
) {
    let truthy_color = matches!(color, Some(Value::String(text)) if !text.is_empty());
    if truthy_color {
        if let Some(Value::String(text)) = color {
            agent.insert("avatarColor".to_string(), Value::String(text.clone()));
            agent.insert(
                "avatarHue".to_string(),
                nearest_avatar_hue(text)
                    .map(|value| avatar_hue_value(value as f64))
                    .unwrap_or(Value::Null),
            );
        }
        return;
    }
    agent.insert("avatarHue".to_string(), hue);
    if matches!(color, Some(Value::Null)) || hue_changed {
        agent.shift_remove("avatarColor");
    }
}

fn text_op(input: &Map<String, Value>) -> Result<Value, String> {
    let value = opt_text(input, "v").ok_or_else(invalid)?;
    let label = opt_text(input, "l").ok_or_else(invalid)?;
    let max_length = input.get("m").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let required = flag(input, "r");
    let trimmed = js_trim(value);
    if required && trimmed.is_empty() {
        return Ok(json!({ "ok": false, "e": format!("{label} is required.") }));
    }
    if utf16_len(trimmed) > max_length {
        return Ok(json!({ "ok": false, "e": format!("{label} is too long.") }));
    }
    Ok(json!({ "ok": true, "t": trimmed }))
}

fn valid_agent_id_str(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

fn valid_agent_id_op(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "i")?;
    Ok(Value::Bool(valid_agent_id_str(id)))
}

fn title_from_id_text(id: &str) -> String {
    id.split('-')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let upper: String = first.to_uppercase().collect();
                    format!("{}{}", upper, chars.as_str())
                }
                None => String::new(),
            }
        })
        .collect::<Vec<String>>()
        .join(" ")
}

fn title_from_id_op(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::String(title_from_id_text(text_field(input, "i")?)))
}

fn percent_encode_component(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        let ch = byte as char;
        if ch.is_ascii_alphanumeric()
            || matches!(ch, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn form_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        let ch = byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '*' | '-' | '.' | '_') {
            out.push(ch);
        } else if byte == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn avatar_url_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "a")?;
    let version = text_field(input, "v")?;
    let mime_type = text_field(input, "m")?;
    Ok(Value::String(format!(
        "openbot-avatar://agent/{}?v={}&type={}",
        percent_encode_component(agent_id),
        form_encode(version),
        form_encode(mime_type)
    )))
}

fn percent_decode(text: &str, plus_as_space: bool) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%' {
            if index + 3 > bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok()?;
            if !hex.bytes().all(is_hex_byte) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else if plus_as_space && byte == b'+' {
            out.push(32);
            index += 1;
        } else {
            out.push(byte);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn first_index(text: &str, chars: &str) -> Option<usize> {
    text.char_indices()
        .find(|(_, character)| chars.contains(*character))
        .map(|(index, _)| index)
}

fn parse_avatar_url_for(
    value: &str,
    expected_agent_id: Option<&str>,
) -> Result<Option<(String, String)>, String> {
    for character in value.chars() {
        if (character as u32) <= 0x20 {
            return Err(invalid());
        }
    }
    if let Some(authority_start) = value.find("://") {
        let authority_rest = &value[authority_start + 3..];
        let authority = match authority_rest.find('/') {
            Some(offset) => &authority_rest[..offset],
            None => authority_rest,
        };
        if authority.contains('@') {
            return Err(invalid());
        }
    }
    let Some(separator) = value.find("://") else {
        return Ok(None);
    };
    if !value[..separator].eq_ignore_ascii_case("openbot-avatar") {
        return Ok(None);
    }
    let rest = &value[separator + 3..];
    let host_end = first_index(rest, "/?#").unwrap_or(rest.len());
    if !rest[..host_end].eq_ignore_ascii_case("agent") {
        return Ok(None);
    }
    let after_host = &rest[host_end..];
    let path_end = first_index(after_host, "?#").unwrap_or(after_host.len());
    let path = &after_host[..path_end];
    let first_segment = path
        .split('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or("");
    let Some(agent_id) = percent_decode(first_segment, false) else {
        return Ok(None);
    };
    let mut query = "";
    if path_end < after_host.len() && after_host.as_bytes()[path_end] == b'?' {
        let query_start = path_end + 1;
        let query_end = after_host[query_start..]
            .find('#')
            .map(|offset| query_start + offset)
            .unwrap_or(after_host.len());
        query = &after_host[query_start..query_end];
    }
    let mut version = String::new();
    let mut mime_type = String::new();
    let mut seen_version = false;
    let mut seen_type = false;
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        let Some(key) = percent_decode(raw_key, true) else {
            continue;
        };
        let Some(decoded) = percent_decode(raw_value, true) else {
            continue;
        };
        if key == "v" && !seen_version {
            version = decoded;
            seen_version = true;
        } else if key == "type" && !seen_type {
            mime_type = decoded;
            seen_type = true;
        }
    }
    if expected_agent_id != Some(agent_id.as_str()) {
        return Ok(None);
    }
    if !is_uuid_v4_text(&version) {
        return Ok(None);
    }
    if !matches!(
        mime_type.as_str(),
        "image/png" | "image/jpeg" | "image/webp"
    ) {
        return Ok(None);
    }
    Ok(Some((version, mime_type)))
}

fn parse_avatar_url_op(input: &Map<String, Value>) -> Result<Value, String> {
    let value = text_field(input, "v")?;
    let expected = text_field(input, "e")?;
    match parse_avatar_url_for(value, Some(expected))? {
        Some((version, mime_type)) => Ok(json!({ "version": version, "mimeType": mime_type })),
        None => Ok(Value::Null),
    }
}

fn duplication_signature_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut copied = agent.clone();
    for key in ["preview", "updatedAt", "threadId"] {
        copied.shift_remove(key);
    }
    let text = serde_json::to_string(&Value::Object(copied)).map_err(|_| invalid())?;
    Ok(Value::String(text))
}

fn duplication_command_id_op(input: &Map<String, Value>) -> Result<Value, String> {
    let operation_id = text_field(input, "i")?;
    Ok(Value::String(format!("agent-duplication:{operation_id}")))
}

fn create_record_value(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let name = text_field(input, "n")?;
    let title = text_field(input, "t")?;
    let description = input.get("d").and_then(Value::as_str).unwrap_or("");
    let agents_root = text_field(input, "a")?;
    let mut record = Map::new();
    record.insert("id".to_string(), Value::String(id.to_string()));
    record.insert("name".to_string(), Value::String(name.to_string()));
    record.insert("title".to_string(), Value::String(title.to_string()));
    record.insert(
        "description".to_string(),
        Value::String(description.to_string()),
    );
    record.insert("notifications".to_string(), Value::Bool(true));
    record.insert("provider".to_string(), Value::String("codex".to_string()));
    record.insert("model".to_string(), Value::String("gpt-6-luna".to_string()));
    record.insert(
        "reasoningEffort".to_string(),
        Value::String("low".to_string()),
    );
    record.insert("access".to_string(), Value::String("full".to_string()));
    record.insert("computerUse".to_string(), Value::Bool(true));
    record.insert("threadId".to_string(), Value::Null);
    record.insert(
        "workspacePath".to_string(),
        Value::String(format!("{agents_root}/{id}")),
    );
    record.insert(
        "preview".to_string(),
        Value::String("No messages yet".to_string()),
    );
    record.insert("updatedAt".to_string(), Value::Null);
    record.insert("avatarSeed".to_string(), Value::String(id.to_string()));
    record.insert("avatarHue".to_string(), Value::Null);
    record.insert("avatarUrl".to_string(), Value::Null);
    Ok(Value::Object(record))
}

fn create_agent_input_op(input: &Map<String, Value>) -> Result<Value, String> {
    let values = input
        .get("i")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let limits = input
        .get("l")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let name_limit = limits.first().and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let description_limit = limits.get(1).and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let raw_name = values.get("name").and_then(Value::as_str).unwrap_or("");
    let trimmed_name = js_trim(raw_name);
    if trimmed_name.is_empty() {
        return Ok(json!({ "ok": false, "e": "Agent name is required." }));
    }
    if utf16_len(trimmed_name) > name_limit {
        return Ok(json!({ "ok": false, "e": "Agent name is too long." }));
    }
    let raw_description = values
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let description = js_trim(raw_description);
    if utf16_len(description) > description_limit {
        return Ok(json!({ "ok": false, "e": "Agent description is too long." }));
    }
    let Some(avatar_seed) = values.get("avatarSeed").and_then(Value::as_str) else {
        return Ok(json!({ "ok": false, "e": "Invalid avatar seed." }));
    };
    if !is_avatar_seed(values.get("avatarSeed")) {
        return Ok(json!({ "ok": false, "e": "Invalid avatar seed." }));
    }
    let avatar_hue = values.get("avatarHue");
    if !matches!(avatar_hue, Some(Value::Null)) && !is_avatar_hue(avatar_hue) {
        return Ok(json!({ "ok": false, "e": "Invalid avatar hue." }));
    }
    let avatar_color = values.get("avatarColor");
    if let Some(color) = avatar_color
        && !color.is_null()
        && !is_avatar_color(Some(color))
    {
        return Ok(json!({ "ok": false, "e": "Invalid avatar color." }));
    }
    if let Some(Value::String(color)) = avatar_color
        && !color.is_empty()
    {
        let hue = nearest_avatar_hue(color).map(|value| avatar_hue_value(value as f64));
        return Ok(json!({
            "ok": true,
            "n": trimmed_name,
            "d": description,
            "s": avatar_seed,
            "h": hue.unwrap_or(Value::Null),
            "c": color,
        }));
    }
    Ok(json!({
        "ok": true,
        "n": trimmed_name,
        "d": description,
        "s": avatar_seed,
        "h": avatar_hue.cloned().unwrap_or(Value::Null),
        "c": Value::Null,
    }))
}

fn update_error(message: &str) -> Value {
    json!({ "ok": false, "e": message })
}

fn update_agent_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let values = input
        .get("i")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let now = text_field(input, "t")?;
    let limits = input
        .get("l")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let name_limit = limits.first().and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let title_limit = limits.get(1).and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let description_limit = limits.get(2).and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let default_account = opt_text(input, "d").unwrap_or(DEFAULT_PROVIDER_ACCOUNT_ID);
    let mut next = agent.clone();

    if let Some(value) = values.get("name") {
        let Some(text) = value.as_str() else {
            return Ok(update_error("Agent name is required."));
        };
        let trimmed = js_trim(text);
        if trimmed.is_empty() {
            return Ok(update_error("Agent name is required."));
        }
        if utf16_len(trimmed) > name_limit {
            return Ok(update_error("Agent name is too long."));
        }
        next.insert("name".to_string(), Value::String(trimmed.to_string()));
    }
    if let Some(value) = values.get("title") {
        let text = value.as_str().unwrap_or("");
        let trimmed = js_trim(text);
        if utf16_len(trimmed) > title_limit {
            return Ok(update_error("Agent title is too long."));
        }
        next.insert("title".to_string(), Value::String(trimmed.to_string()));
    }
    if let Some(value) = values.get("description") {
        let text = value.as_str().unwrap_or("");
        let trimmed = js_trim(text);
        if utf16_len(trimmed) > description_limit {
            return Ok(update_error("Agent description is too long."));
        }
        next.insert(
            "description".to_string(),
            Value::String(trimmed.to_string()),
        );
    }
    if let Some(value) = values.get("notifications") {
        next.insert("notifications".to_string(), value.clone());
    }
    if let Some(value) = values.get("provider") {
        if !is_agent_provider(Some(value)) {
            return Ok(update_error("Invalid agent provider."));
        }
        next.insert("provider".to_string(), value.clone());
    }
    if let Some(value) = values.get("model") {
        if !is_agent_model(Some(value)) {
            return Ok(update_error("Invalid agent model."));
        }
        next.insert("model".to_string(), value.clone());
    }
    if let Some(value) = values.get("reasoningEffort") {
        if !is_reasoning_effort(Some(value)) {
            return Ok(update_error("Invalid reasoning effort."));
        }
        next.insert("reasoningEffort".to_string(), value.clone());
    }
    if let Some(value) = values.get("access") {
        if !is_agent_access(Some(value)) {
            return Ok(update_error("Invalid agent access."));
        }
        next.insert("access".to_string(), value.clone());
    }
    for (key, error) in [
        ("additionalFolders", "Invalid agent folders."),
        ("excludedFolders", "Invalid agent folders."),
    ] {
        if let Some(value) = values.get(key) {
            if !is_agent_additional_folders(Some(value)) {
                return Ok(update_error(error));
            }
            let empty = value.as_array().is_some_and(Vec::is_empty);
            if empty {
                next.shift_remove(key);
            } else {
                next.insert(key.to_string(), value.clone());
            }
        }
    }
    if let Some(value) = values.get("computerUse") {
        if !is_boolean_value(Some(value)) {
            return Ok(update_error("Invalid Computer Use value."));
        }
        next.insert("computerUse".to_string(), value.clone());
    }
    if let Some(value) = values.get("allowAutomation") {
        if value.is_null() {
            next.shift_remove("allowAutomation");
        } else {
            if !is_boolean_value(Some(value)) {
                return Ok(update_error("Invalid automation value."));
            }
            next.insert("allowAutomation".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("allowNewChat") {
        if value.is_null() {
            next.shift_remove("allowNewChat");
        } else {
            if !is_boolean_value(Some(value)) {
                return Ok(update_error("Invalid new chat value."));
            }
            next.insert("allowNewChat".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("memory") {
        if !is_boolean_value(Some(value)) {
            return Ok(update_error("Invalid memory value."));
        }
        if js_truthy(Some(value)) {
            next.shift_remove("memory");
        } else {
            next.insert("memory".to_string(), Value::Bool(false));
        }
    }
    if let Some(value) = values.get("quickAcknowledgement") {
        if value.is_null() {
            next.shift_remove("quickAcknowledgement");
        } else {
            if !is_boolean_value(Some(value)) {
                return Ok(update_error("Invalid quick acknowledgement value."));
            }
            next.insert("quickAcknowledgement".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("ownBrowserSession") {
        if !is_boolean_value(Some(value)) {
            return Ok(update_error("Invalid browser session value."));
        }
        next.insert("ownBrowserSession".to_string(), value.clone());
        next.shift_remove("browserProfileId");
    }
    if let Some(value) = values.get("browserProfileId") {
        if value.is_null() {
            next.shift_remove("browserProfileId");
        } else {
            if !is_browser_profile_id(Some(value)) {
                return Ok(update_error("Invalid browser profile."));
            }
            next.insert("browserProfileId".to_string(), value.clone());
            next.insert("ownBrowserSession".to_string(), Value::Bool(true));
        }
    }
    if let Some(value) = values.get("fastMode") {
        if !is_boolean_value(Some(value)) {
            return Ok(update_error("Invalid fast mode value."));
        }
        next.insert("fastMode".to_string(), value.clone());
    } else if let Some(provider) = values.get("provider")
        && !js_same(Some(provider), agent.get("provider"))
        && js_truthy(next.get("fastMode"))
    {
        next.insert("fastMode".to_string(), Value::Bool(false));
    }
    if let Some(ultrafast) = values.get("ultrafast")
        && (!is_boolean_value(Some(ultrafast)) || !values.contains_key("fastMode"))
    {
        return Ok(update_error("Invalid fast mode value."));
    }
    if let Some(fast_mode) = values.get("fastMode") {
        if js_truthy(Some(fast_mode)) && js_truthy(values.get("ultrafast")) {
            next.insert("ultrafast".to_string(), Value::Bool(true));
        } else {
            next.shift_remove("ultrafast");
        }
    }
    if !js_truthy(next.get("fastMode")) {
        next.shift_remove("ultrafast");
    }
    let provider_changed = values
        .get("provider")
        .is_some_and(|provider| !js_same(Some(provider), agent.get("provider")));
    match values.get("providerAccountId") {
        Some(Value::Null) => {
            next.shift_remove("providerAccountId");
        }
        Some(value) if value.as_str() == Some(default_account) => {
            next.shift_remove("providerAccountId");
        }
        Some(value) => {
            if !is_provider_account_id(Some(value)) {
                return Ok(update_error("Invalid provider account."));
            }
            next.insert("providerAccountId".to_string(), value.clone());
        }
        None => {
            if provider_changed {
                next.shift_remove("providerAccountId");
            }
        }
    }
    if let Some(value) = values.get("busyMessageMode") {
        if value.is_null() {
            next.shift_remove("busyMessageMode");
        } else {
            if !is_busy_message_mode(Some(value)) {
                return Ok(update_error("Invalid busy message mode."));
            }
            next.insert("busyMessageMode".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("taskLimit") {
        if value.is_null() {
            next.shift_remove("taskLimit");
        } else {
            if !is_agent_task_limit(Some(value)) {
                return Ok(update_error("Invalid task limit."));
            }
            next.insert("taskLimit".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("backupModels") {
        if value.is_null() {
            next.shift_remove("backupModels");
        } else {
            if !is_agent_backup_models(Some(value)) {
                return Ok(update_error("Invalid backup models."));
            }
            next.insert("backupModels".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("avatarSeed") {
        if !is_avatar_seed(Some(value)) {
            return Ok(update_error("Invalid avatar seed."));
        }
        next.insert("avatarSeed".to_string(), value.clone());
    }
    if let Some(value) = values.get("avatarHue")
        && !value.is_null()
        && !is_avatar_hue(Some(value))
    {
        return Ok(update_error("Invalid avatar hue."));
    }
    if let Some(value) = values.get("avatarColor")
        && !value.is_null()
        && !is_avatar_color(Some(value))
    {
        return Ok(update_error("Invalid avatar color."));
    }
    if values.contains_key("avatarHue") || values.contains_key("avatarColor") {
        let hue = match values.get("avatarHue") {
            Some(value) => value.clone(),
            None => next.get("avatarHue").cloned().unwrap_or(Value::Null),
        };
        let hue_changed = !js_same(Some(&hue), next.get("avatarHue"));
        apply_avatar_color(&mut next, hue, values.get("avatarColor"), hue_changed);
    }
    if let Some(value) = values.get("chatColor") {
        if value.is_null() {
            next.shift_remove("chatColor");
        } else {
            if !is_avatar_color(Some(value)) {
                return Ok(update_error("Invalid chat color."));
            }
            next.insert("chatColor".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("liveVoice") {
        if value.is_null() {
            next.shift_remove("liveVoice");
        } else {
            if !is_codex_live_voice(Some(value)) {
                return Ok(update_error("Invalid live voice."));
            }
            next.insert("liveVoice".to_string(), value.clone());
        }
    }
    if let Some(value) = values.get("spokenVoice") {
        if value.is_null() {
            next.shift_remove("spokenVoice");
        } else {
            if !is_speech_voice(Some(value)) {
                return Ok(update_error("Invalid spoken voice."));
            }
            next.insert("spokenVoice".to_string(), value.clone());
        }
    }
    let model_or_provider_changed = !js_same(next.get("provider"), agent.get("provider"))
        || !js_same(next.get("model"), agent.get("model"))
        || !js_same(
            next.get("providerAccountId"),
            agent.get("providerAccountId"),
        );
    if let Some(value) = values.get("usageLimitReturn") {
        if value.is_null() || (!values.contains_key("usageLimitReturn")) {
            next.shift_remove("usageLimitReturn");
        } else {
            if !is_agent_usage_limit_return(Some(value)) {
                return Ok(update_error("Invalid usage limit model."));
            }
            next.insert("usageLimitReturn".to_string(), value.clone());
        }
    } else if model_or_provider_changed {
        next.shift_remove("usageLimitReturn");
    }
    if let Some(value) = values.get("pendingRuntime") {
        if value.is_null() {
            next.shift_remove("pendingRuntime");
        } else {
            if !is_agent_pending_runtime(Some(value)) {
                return Ok(update_error("Invalid pending runtime."));
            }
            next.insert("pendingRuntime".to_string(), value.clone());
        }
    } else {
        let account_changed = !js_same(next.get("provider"), agent.get("provider"))
            || !js_same(
                next.get("providerAccountId"),
                agent.get("providerAccountId"),
            );
        if account_changed {
            next.shift_remove("pendingRuntime");
        }
    }
    if let Some(value) = values.get("pinnedAccountId") {
        if value.is_null() {
            next.shift_remove("pinnedAccountId");
        } else {
            if !is_provider_account_id(Some(value)) {
                return Ok(update_error("Invalid pinned account."));
            }
            next.insert("pinnedAccountId".to_string(), value.clone());
        }
    } else {
        let account_changed = !js_same(next.get("provider"), agent.get("provider"))
            || !js_same(
                next.get("providerAccountId"),
                agent.get("providerAccountId"),
            );
        let effective_account = match next.get("providerAccountId") {
            None | Some(Value::Null) => default_account.to_string(),
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
        };
        let pinned_matches = matches!(next.get("pinnedAccountId"), Some(Value::String(text)) if text == &effective_account);
        if account_changed && !pinned_matches {
            next.shift_remove("pinnedAccountId");
        }
    }
    next.insert("updatedAt".to_string(), Value::String(now.to_string()));

    let model_changed = !js_same(next.get("provider"), agent.get("provider"))
        || !js_same(next.get("model"), agent.get("model"))
        || !js_same(next.get("reasoningEffort"), agent.get("reasoningEffort"));
    let initiating = opt_text(input, "n");
    let model_change = if initiating.is_some() && model_changed {
        let initiating = initiating.unwrap_or("");
        let target = agent.get("id").cloned().unwrap_or(Value::Null);
        let pick = |source: &Map<String, Value>, key: &str| {
            source.get(key).cloned().unwrap_or(Value::Null)
        };
        let mut change = Map::new();
        change.insert(
            "initiatingAgentId".to_string(),
            Value::String(initiating.to_string()),
        );
        change.insert("targetAgentId".to_string(), target);
        let mut previous = Map::new();
        previous.insert("provider".to_string(), pick(agent, "provider"));
        previous.insert("model".to_string(), pick(agent, "model"));
        previous.insert(
            "reasoningEffort".to_string(),
            pick(agent, "reasoningEffort"),
        );
        change.insert("previous".to_string(), Value::Object(previous));
        let mut following = Map::new();
        following.insert("provider".to_string(), pick(&next, "provider"));
        following.insert("model".to_string(), pick(&next, "model"));
        following.insert(
            "reasoningEffort".to_string(),
            pick(&next, "reasoningEffort"),
        );
        change.insert("next".to_string(), Value::Object(following));
        Some(Value::Object(change))
    } else {
        None
    };
    let removed: Vec<Value> = agent
        .keys()
        .filter(|key| !next.contains_key(*key))
        .map(|key| Value::String(key.clone()))
        .collect();
    let added: Vec<Value> = next
        .keys()
        .filter(|key| !agent.contains_key(*key))
        .map(|key| Value::String(key.clone()))
        .collect();
    let event_type = if model_change.is_some() {
        "agent.model-changed"
    } else {
        "agent.updated"
    };
    let mut out = Map::new();
    out.insert("ok".to_string(), Value::Bool(true));
    out.insert("a".to_string(), Value::Object(next));
    out.insert("rm".to_string(), Value::Array(removed));
    out.insert("rs".to_string(), Value::Array(added));
    out.insert("ev".to_string(), Value::String(event_type.to_string()));
    out.insert("mc".to_string(), model_change.unwrap_or(Value::Null));
    Ok(Value::Object(out))
}

fn duplicate_fields_op(input: &Map<String, Value>) -> Result<Value, String> {
    let record = input
        .get("r")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let source = input
        .get("s")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut out = record.clone();
    for key in ["notifications", "provider", "model", "reasoningEffort"] {
        if let Some(value) = source.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if js_truthy(source.get("sessionSettingOverrides"))
        && let Some(value) = source.get("sessionSettingOverrides")
    {
        out.insert("sessionSettingOverrides".to_string(), value.clone());
    }
    if let Some(value) = source.get("access") {
        out.insert("access".to_string(), value.clone());
    }
    if js_truthy(source.get("additionalFolders"))
        && let Some(value) = source.get("additionalFolders")
    {
        out.insert("additionalFolders".to_string(), value.clone());
    }
    if js_truthy(source.get("excludedFolders"))
        && let Some(value) = input.get("e")
        && !value.is_null()
    {
        out.insert("excludedFolders".to_string(), value.clone());
    }
    if let Some(value) = source.get("computerUse") {
        out.insert("computerUse".to_string(), value.clone());
    }
    if source.get("memory") == Some(&Value::Bool(false)) {
        out.insert("memory".to_string(), Value::Bool(false));
    }
    if js_truthy(source.get("busyMessageMode"))
        && let Some(value) = source.get("busyMessageMode")
    {
        out.insert("busyMessageMode".to_string(), value.clone());
    }
    if let Some(value) = source.get("taskLimit") {
        out.insert("taskLimit".to_string(), value.clone());
    }
    if js_truthy(source.get("backupModels"))
        && let Some(value) = source.get("backupModels")
    {
        out.insert("backupModels".to_string(), value.clone());
    }
    if let Some(value) = source.get("browserProfileId") {
        out.insert("browserProfileId".to_string(), value.clone());
        out.insert("ownBrowserSession".to_string(), Value::Bool(true));
    }
    for key in [
        "avatarSeed",
        "avatarHue",
        "avatarColor",
        "chatColor",
        "liveVoice",
        "spokenVoice",
    ] {
        let should_copy = match key {
            "avatarColor" | "chatColor" | "liveVoice" | "spokenVoice" => js_truthy(source.get(key)),
            _ => true,
        };
        if should_copy && let Some(value) = source.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    Ok(Value::Object(out))
}

fn duplication_receipt_op(input: &Map<String, Value>) -> Result<Value, String> {
    let has_value = flag(input, "h");
    if !has_value {
        return Ok(json!({ "s": "nf" }));
    }
    let source_agent_id = text_field(input, "src")?;
    let windows = flag(input, "w");
    let hidden_at_ok = flag(input, "hid");
    let layout_valid = flag(input, "l");
    let value = input.get("v");
    let Some(Value::Object(receipt)) = value else {
        return Ok(json!({ "s": "bad" }));
    };
    let result = receipt.get("result");
    let Some(Value::Object(result_map)) = result else {
        return Ok(json!({ "s": "bad" }));
    };
    let receipt_source = match receipt.get("sourceAgentId") {
        Some(Value::Null) | None => receipt.get("sourceBotId"),
        Some(other) => Some(other),
    };
    let source_matches =
        matches!(receipt_source, Some(Value::String(text)) if text == source_agent_id);
    let result_agent = match result_map.get("agent") {
        Some(Value::Null) | None => result_map.get("bot"),
        Some(other) => Some(other),
    };
    let result_agent_valid = result_agent
        .and_then(Value::as_object)
        .is_some_and(|agent| stored_agent_from_record(agent, windows, hidden_at_ok));
    if !source_matches || !result_agent_valid || !layout_valid {
        return Ok(json!({ "s": "bad" }));
    }
    let agent_id = result_agent
        .and_then(Value::as_object)
        .and_then(|agent| agent.get("id"))
        .and_then(Value::as_str);
    let Some(agent_id) = agent_id else {
        return Ok(json!({ "s": "bad" }));
    };
    let layout = result_map.get("layout").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "s": "ok",
        "id": agent_id,
        "lay": layout,
    }))
}

fn save_reviewed_profile_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let draft = input
        .get("d")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let now = text_field(input, "t")?;
    let mut next = agent.clone();
    for key in ["name", "title", "description", "avatarSeed"] {
        if let Some(value) = draft.get(key) {
            next.insert(key.to_string(), value.clone());
        }
    }
    let draft_hue = draft.get("avatarHue").cloned().unwrap_or(Value::Null);
    let previous_hue = agent.get("avatarHue").cloned().unwrap_or(Value::Null);
    next.insert("avatarHue".to_string(), draft_hue.clone());
    next.insert("avatarUrl".to_string(), Value::Null);
    next.insert("updatedAt".to_string(), Value::String(now.to_string()));
    let normalized_draft_hue = if draft_hue.is_null() {
        None
    } else {
        Some(&draft_hue)
    };
    let normalized_previous_hue = if previous_hue.is_null() {
        None
    } else {
        Some(&previous_hue)
    };
    if !js_same(normalized_draft_hue, normalized_previous_hue) {
        next.shift_remove("avatarColor");
    }
    let removed: Vec<Value> = agent
        .keys()
        .filter(|key| !next.contains_key(*key))
        .map(|key| Value::String(key.clone()))
        .collect();
    Ok(json!({ "a": Value::Object(next), "rm": removed }))
}

fn session_setting_overrides_op(input: &Map<String, Value>) -> Result<Value, String> {
    let overrides = input.get("o");
    if !is_agent_session_setting_overrides(overrides) {
        return Ok(json!({ "ok": false }));
    }
    let overrides_value = overrides.cloned().unwrap_or(Value::Null);
    let mut resets: Option<Vec<Value>> = None;
    if let Some(reset_identity) = opt_text(input, "i")
        && !reset_identity.is_empty()
    {
        let previous = optional_string_list(input, "r");
        let mut out: Vec<Value> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for value in previous {
            if !seen.contains(&value) {
                seen.push(value.clone());
                out.push(Value::String(value));
            }
        }
        if !seen.contains(&reset_identity.to_string()) {
            out.push(Value::String(reset_identity.to_string()));
        }
        resets = Some(out);
    }
    Ok(json!({
        "ok": true,
        "o": overrides_value,
        "r": resets.map(Value::Array).unwrap_or(Value::Null),
    }))
}

fn clear_session_setting_reset_op(input: &Map<String, Value>) -> Result<Value, String> {
    let identity = text_field(input, "i")?;
    let previous = match input.get("r") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<String>>(),
        _ => return Ok(json!({ "c": false, "r": Value::Null })),
    };
    if !previous.iter().any(|value| value == identity) {
        return Ok(json!({ "c": false, "r": Value::Null }));
    }
    let remaining: Vec<Value> = previous
        .into_iter()
        .filter(|value| value != identity)
        .map(Value::String)
        .collect();
    Ok(json!({ "c": true, "r": remaining }))
}

fn read_duplication_marker_op(input: &Map<String, Value>) -> Result<Value, String> {
    let value = input.get("v");
    let Some(Value::Object(record)) = value else {
        return Ok(Value::Null);
    };
    let operation_id = match record.get("operationId") {
        Some(Value::String(text)) if is_uuid_v4_text(text) => text.clone(),
        _ => return Ok(Value::Null),
    };
    let stored_source = match record.get("sourceAgentId") {
        Some(Value::Null) | None => record.get("sourceBotId"),
        Some(other) => Some(other),
    };
    let Some(Value::String(stored_source)) = stored_source else {
        return Ok(Value::Null);
    };
    if stored_source.is_empty() {
        return Ok(Value::Null);
    }
    let agent_ids = optional_string_list(input, "ids");
    let resolved = agent_ids
        .iter()
        .find(|id| id.as_str() == stored_source.as_str())
        .cloned()
        .or_else(|| {
            agent_ids
                .iter()
                .find(|id| legacy_agent_id(id.as_str()) == stored_source.as_str())
                .cloned()
        })
        .unwrap_or_else(|| stored_source.clone());
    Ok(json!({ "operationId": operation_id, "sourceAgentId": resolved }))
}

fn restore_roster_op(input: &Map<String, Value>) -> Result<Value, String> {
    let replayed = input.get("r").and_then(Value::as_f64).unwrap_or(0.0);
    let readable = input.get("rd").and_then(Value::as_f64).unwrap_or(0.0);
    let restored = input.get("rs").and_then(Value::as_f64).unwrap_or(0.0);
    Ok(json!({
        "p": replayed > 0.0 && readable > 0.0 && restored > 0.0,
        "d": (replayed - readable).max(0.0).round() as i64,
    }))
}

fn reset_fast_mode_op(input: &Map<String, Value>) -> Result<Value, String> {
    let already_done = flag(input, "done");
    let agents = input
        .get("a")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut ids: Vec<String> = Vec::new();
    let mut agent_ids: Vec<Value> = Vec::new();
    for agent in &agents {
        let Some(record) = agent.as_object() else {
            continue;
        };
        if record.get("provider").and_then(Value::as_str) == Some("claude")
            && js_truthy(record.get("fastMode"))
        {
            let id = record
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            ids.push(id.clone());
            agent_ids.push(Value::String(id));
        }
    }
    let next_agents: Vec<Value> = agents
        .iter()
        .map(|agent| {
            let Some(record) = agent.as_object() else {
                return agent.clone();
            };
            let id = record.get("id").and_then(Value::as_str).unwrap_or("");
            if !ids.iter().any(|candidate| candidate == id) {
                return agent.clone();
            }
            let mut next = record.clone();
            next.insert("fastMode".to_string(), Value::Bool(false));
            Value::Object(next)
        })
        .collect();
    Ok(json!({
        "c": if already_done { "alreadyDone" } else { "proceed" },
        "ids": agent_ids,
        "na": next_agents,
    }))
}

fn quote_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    if !name.contains('"') {
        return name.to_string();
    }
    name.replace('"', "\"\"")
}

fn hidden_tables(metadata_table: &str) -> String {
    format!("name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> '{metadata_table}'")
}

fn statement_for(key: &str, metadata_table: &str, name: &str, names: &[String]) -> Option<String> {
    let hidden = hidden_tables(metadata_table);
    match key {
        "schemaList" => Some(format!(
            "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND {hidden} ORDER BY name"
        )),
        "tableNames" => Some(format!(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND {hidden}"
        )),
        "owners" => Some(format!(
            "SELECT table_name, owner_agent_id FROM {metadata_table}"
        )),
        "metadataCreate" => Some(format!(
            "CREATE TABLE IF NOT EXISTS {metadata_table} (table_name TEXT PRIMARY KEY, owner_agent_id TEXT NOT NULL, created_at TEXT NOT NULL)"
        )),
        "forgetRemoved" => Some(format!(
            "DELETE FROM {metadata_table} WHERE table_name NOT IN (SELECT name FROM sqlite_master WHERE type = 'table')"
        )),
        "claimNew" => Some(format!(
            "INSERT OR IGNORE INTO {metadata_table} (table_name, owner_agent_id, created_at) SELECT name, ?, ? FROM sqlite_master WHERE type = 'table' AND {hidden} AND name NOT IN (SELECT value FROM json_each(?))"
        )),
        "dropTable" => Some(format!("DROP TABLE \"{}\"", quote_name(name))),
        "rowCounts" => {
            let parts: Vec<String> = names
                .iter()
                .map(|table_name| {
                    format!(
                        "SELECT ? AS name, COUNT(*) AS row_count FROM \"{}\"",
                        quote_name(table_name)
                    )
                })
                .collect();
            Some(parts.join(" UNION ALL "))
        }
        _ => None,
    }
}

fn table_statement_op(input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "k")?;
    let name = opt_text(input, "n").unwrap_or("");
    let names = optional_string_list(input, "ns");
    Ok(Value::String(
        statement_for(key, "openbot_metadata", name, &names).unwrap_or_default(),
    ))
}

fn js_scalar_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        _ => String::new(),
    }
}

fn table_row_map_op(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = input
        .get("r")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let want_number = flag(input, "w");
    let mut out = Map::new();
    for row in rows {
        let pair = row.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let Some(name) = pair[0].as_str() else {
            continue;
        };
        if want_number {
            if let Some(number) = pair[1].as_i64() {
                out.insert(name.to_string(), Value::from(number));
            }
        } else if let Some(owner) = pair[1].as_str()
            && !owner.is_empty()
        {
            out.insert(name.to_string(), Value::String(owner.to_string()));
        }
    }
    Ok(Value::Object(out))
}

fn table_failure_message(key: &str, name: &str, limit: Option<i64>) -> Result<String, String> {
    match key {
        "noTable" => Ok(format!("There is no table called {name}.")),
        "tooManyTables" => {
            let limit = limit.ok_or_else(invalid)?;
            Ok(format!(
                "There are already {limit} tables. Add columns or rows to a table that exists, or remove one you created."
            ))
        }
        "ownedByOther" => Ok(format!(
            "{name} was created by another agent. Ask that agent to remove it, or the user can remove it in agent settings."
        )),
        _ => Err(invalid()),
    }
}

fn table_failure_op(input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "k")?;
    let name = opt_text(input, "n").unwrap_or("");
    let limit = input.get("l").and_then(Value::as_i64);
    Ok(Value::String(table_failure_message(key, name, limit)?))
}

fn table_provision_op(input: &Map<String, Value>) -> Result<Value, String> {
    let shared_root = text_field(input, "r")?;
    let directory_path = Path::new(shared_root).join("Data");
    let file_path = directory_path.join("agent-data.db");
    Ok(json!({
        "d": directory_path.to_string_lossy().to_string(),
        "f": file_path.to_string_lossy().to_string(),
    }))
}

fn agent_database_limits() -> Value {
    let mut limits = Map::new();
    limits.insert("maxSqlLength".to_string(), Value::from(20_000));
    limits.insert("maxParameters".to_string(), Value::from(100));
    limits.insert("maxParameterBytes".to_string(), Value::from(1_000_000));
    limits.insert("maxRows".to_string(), Value::from(500));
    limits.insert("maxResultBytes".to_string(), Value::from(256_000));
    limits.insert("maxCellChars".to_string(), Value::from(2_000));
    limits.insert("maxPageCount".to_string(), Value::from(65_536));
    limits.insert("statementDeadlineMs".to_string(), Value::from(5_000));
    limits.insert("hostStartDeadlineMs".to_string(), Value::from(15_000));
    limits.insert("hostStartRetryDelayMs".to_string(), Value::from(30_000));
    limits.insert("maxHostStartRetryDelayMs".to_string(), Value::from(300_000));
    limits.insert("queueWaitMs".to_string(), Value::from(20_000));
    limits.insert("busyTimeoutMs".to_string(), Value::from(2_000));
    Value::Object(limits)
}

fn table_send_statement_op(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("statement".to_string()));
    out.insert(
        "databasePath".to_string(),
        Value::String(string_field(input, "db")?),
    );
    out.insert("mode".to_string(), Value::String(string_field(input, "m")?));
    out.insert("provision".to_string(), Value::Bool(flag(input, "p")));
    out.insert(
        "protectedTables".to_string(),
        input.get("t").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert("sql".to_string(), Value::String(string_field(input, "q")?));
    out.insert(
        "parameters".to_string(),
        input.get("r").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert("limits".to_string(), agent_database_limits());
    Ok(Value::Object(out))
}

fn table_summaries(
    rows: &[Value],
    owners: &Map<String, Value>,
    counts: &Map<String, Value>,
) -> Option<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for row in rows {
        let pair = row.as_array()?;
        if pair.len() < 2 {
            return None;
        }
        let name = js_scalar_string(&pair[0]);
        let sql = if pair[1].is_null() {
            String::new()
        } else {
            js_scalar_string(&pair[1])
        };
        let owner = owners
            .get(&name)
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null);
        let count = counts.get(&name).cloned().unwrap_or(Value::Null);
        let mut summary = Map::new();
        summary.insert("name".to_string(), Value::String(name));
        summary.insert("ownerAgentId".to_string(), owner);
        summary.insert("rowCount".to_string(), count);
        summary.insert("sql".to_string(), Value::String(sql));
        out.push(Value::Object(summary));
    }
    Some(out)
}

fn shared_tables(summaries: &[Value]) -> Option<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for summary in summaries {
        let record = summary.as_object()?;
        let name = record.get("name").and_then(Value::as_str)?;
        let mut shared = Map::new();
        shared.insert("name".to_string(), Value::String(name.to_string()));
        shared.insert(
            "ownerAgentId".to_string(),
            record.get("ownerAgentId").cloned().unwrap_or(Value::Null),
        );
        shared.insert(
            "rowCount".to_string(),
            record.get("rowCount").cloned().unwrap_or(Value::Null),
        );
        out.push(Value::Object(shared));
    }
    Some(out)
}

fn row_map(rows: &[Value], want_number: bool) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for row in rows {
        let pair = row.as_array()?;
        if pair.len() < 2 {
            return None;
        }
        let Some(name) = pair[0].as_str() else {
            continue;
        };
        if want_number {
            if let Some(number) = pair[1].as_i64() {
                out.insert(name.to_string(), Value::from(number));
            }
        } else if let Some(owner) = pair[1].as_str()
            && !owner.is_empty()
        {
            out.insert(name.to_string(), Value::String(owner.to_string()));
        }
    }
    Some(out)
}

fn column_strings(rows: &[Value], column: usize) -> Option<Vec<Value>> {
    let mut out = Vec::new();
    for row in rows {
        let cells = row.as_array()?;
        let text = match cells.get(column) {
            Some(value) => js_scalar_string(value),
            None => "undefined".to_string(),
        };
        out.push(Value::String(text));
    }
    Some(out)
}

fn state_string<'a>(state: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    state.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn encode_state(state: &Map<String, Value>) -> Result<String, String> {
    let value = Value::Object(state.clone());
    let text = serde_json::to_string(&value).map_err(|_| invalid())?;
    let mut out = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        if unit < 0x80 {
            if let Some(character) = char::from_u32(u32::from(unit)) {
                out.push(character);
            }
        } else {
            out.push_str(&format!("\\u{unit:04x}"));
        }
    }
    Ok(out)
}

fn step_value(
    state: Map<String, Value>,
    request: Option<Value>,
    result: Option<Value>,
) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("state".to_string(), Value::String(encode_state(&state)?));
    out.insert("request".to_string(), request.unwrap_or(Value::Null));
    out.insert("result".to_string(), result.unwrap_or(Value::Null));
    Ok(Value::Object(out))
}

fn request_step(state: Map<String, Value>, request: Value) -> Result<Value, String> {
    step_value(state, Some(request), None)
}

fn done_step(state: Map<String, Value>, result: Value) -> Result<Value, String> {
    step_value(state, None, Some(result))
}

fn ok_result(value: Value) -> Value {
    let mut out = Map::new();
    out.insert("ok".to_string(), Value::Bool(true));
    out.insert("value".to_string(), value);
    Value::Object(out)
}

fn failure_result(message: &str) -> Value {
    let mut out = Map::new();
    out.insert("ok".to_string(), Value::Bool(false));
    out.insert("message".to_string(), Value::String(message.to_string()));
    Value::Object(out)
}

fn flow_request(
    state: &Map<String, Value>,
    mode: &str,
    provision: bool,
    protected_tables: Vec<Value>,
    sql: String,
    parameters: Vec<Value>,
) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("statement".to_string()));
    out.insert(
        "databasePath".to_string(),
        Value::String(state_string(state, "databasePath")?.to_string()),
    );
    out.insert("mode".to_string(), Value::String(mode.to_string()));
    out.insert("provision".to_string(), Value::Bool(provision));
    out.insert(
        "protectedTables".to_string(),
        Value::Array(protected_tables),
    );
    out.insert("sql".to_string(), Value::String(sql));
    out.insert("parameters".to_string(), Value::Array(parameters));
    out.insert(
        "limits".to_string(),
        state
            .get("limits")
            .cloned()
            .unwrap_or_else(agent_database_limits),
    );
    Ok(Value::Object(out))
}

fn read_request(
    state: &Map<String, Value>,
    sql: String,
    parameters: Vec<Value>,
) -> Result<Value, String> {
    flow_request(state, "read", false, Vec::new(), sql, parameters)
}

fn write_request(
    state: &Map<String, Value>,
    provision: bool,
    protected_tables: Vec<Value>,
    sql: String,
    parameters: Vec<Value>,
) -> Result<Value, String> {
    flow_request(state, "write", provision, protected_tables, sql, parameters)
}

fn metadata_sql(
    state: &Map<String, Value>,
    key: &str,
    name: &str,
    names: &[String],
) -> Result<String, String> {
    let metadata = state_string(state, "metadataTable")?;
    statement_for(key, metadata, name, names).ok_or_else(invalid)
}

struct FlowOutcome {
    ok: bool,
    value: Value,
    message: String,
}

fn flow_outcome(input: &Map<String, Value>) -> Result<FlowOutcome, String> {
    let outcome = input
        .get("o")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let ok = outcome
        .get("ok")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let value = outcome.get("value").cloned().unwrap_or(Value::Null);
    let message = outcome
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(FlowOutcome { ok, value, message })
}

fn rows_from_value(value: &Value) -> Result<Vec<Value>, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    record
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)
}

fn write_result(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "changes".to_string(),
        record.get("changes").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "lastInsertRowid".to_string(),
        record
            .get("lastInsertRowid")
            .cloned()
            .unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn finish_list(mut state: Map<String, Value>, summaries: Vec<Value>) -> Result<Value, String> {
    let flow = state_string(&state, "flow")?.to_string();
    if flow == "list" {
        return done_step(state, ok_result(Value::Array(summaries)));
    }
    if flow == "listShared" {
        let shared = shared_tables(&summaries).ok_or_else(invalid)?;
        return done_step(state, ok_result(Value::Array(shared)));
    }
    if flow != "remove" {
        return Err(invalid());
    }
    let wanted = state_string(&state, "wanted")?.to_string();
    let found = summaries.iter().find(|summary| {
        summary
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.to_lowercase() == wanted)
    });
    let Some(summary) = found.cloned() else {
        let name = state_string(&state, "name")?.to_string();
        let message = table_failure_message("noTable", &name, None)?;
        return done_step(state, failure_result(&message));
    };
    let table_name = summary
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let owner = summary.get("ownerAgentId").cloned().unwrap_or(Value::Null);
    if let Some(agent_id) = state.get("agentId").and_then(Value::as_str)
        && let Some(owner_id) = owner.as_str()
        && owner_id != agent_id
    {
        let message = table_failure_message("ownedByOther", &table_name, None)?;
        return done_step(state, failure_result(&message));
    }
    state.insert("tableName".to_string(), Value::String(table_name.clone()));
    state.insert(
        "stage".to_string(),
        Value::String("remove_drop".to_string()),
    );
    let sql = metadata_sql(&state, "dropTable", &table_name, &[])?;
    let request = write_request(&state, true, Vec::new(), sql, Vec::new())?;
    request_step(state, request)
}

fn advance_list_schema(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    let rows = rows_from_value(&outcome.value)?;
    if rows.is_empty() {
        return finish_list(state, Vec::new());
    }
    state.insert("schemaRows".to_string(), Value::Array(rows));
    state.insert(
        "stage".to_string(),
        Value::String("list_owners".to_string()),
    );
    let sql = metadata_sql(&state, "owners", "", &[])?;
    let request = read_request(&state, sql, Vec::new())?;
    request_step(state, request)
}

fn advance_list_owners(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    let owner_rows = if outcome.ok {
        rows_from_value(&outcome.value)?
    } else {
        Vec::new()
    };
    let schema_rows = state
        .get("schemaRows")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let names = column_strings(&schema_rows, 0).ok_or_else(invalid)?;
    let mut string_names = Vec::new();
    let mut parameter_values = Vec::new();
    for name in names {
        let Some(text) = name.as_str() else {
            return Err(invalid());
        };
        string_names.push(text.to_string());
        parameter_values.push(Value::String(text.to_string()));
    }
    let sql = metadata_sql(&state, "rowCounts", "", &string_names)?;
    state.insert("ownerRows".to_string(), Value::Array(owner_rows));
    state.insert(
        "stage".to_string(),
        Value::String("list_counts".to_string()),
    );
    let request = read_request(&state, sql, parameter_values)?;
    request_step(state, request)
}

fn advance_list_counts(state: Map<String, Value>, outcome: FlowOutcome) -> Result<Value, String> {
    let count_rows = if outcome.ok {
        rows_from_value(&outcome.value)?
    } else {
        Vec::new()
    };
    let schema_rows = state
        .get("schemaRows")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let owner_rows = state
        .get("ownerRows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let owners = row_map(&owner_rows, false).ok_or_else(invalid)?;
    let counts = row_map(&count_rows, true).ok_or_else(invalid)?;
    let summaries = table_summaries(&schema_rows, &owners, &counts).ok_or_else(invalid)?;
    finish_list(state, summaries)
}

fn execute_start(
    mut state: Map<String, Value>,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let sql = opt_text(input, "q").ok_or_else(invalid)?.to_string();
    let parameters = match input.get("p") {
        Some(Value::Array(items)) => items.clone(),
        None | Some(Value::Null) => Vec::new(),
        _ => return Err(invalid()),
    };
    let change = opt_text(input, "change").unwrap_or("").to_string();
    let agent_id = opt_text(input, "a").ok_or_else(invalid)?.to_string();
    state.insert("agentId".to_string(), Value::String(agent_id));
    state.insert("sql".to_string(), Value::String(sql.clone()));
    state.insert("parameters".to_string(), Value::Array(parameters.clone()));
    state.insert(
        "now".to_string(),
        Value::String(opt_text(input, "now").unwrap_or("").to_string()),
    );
    state.insert(
        "tableLimit".to_string(),
        input.get("t").cloned().unwrap_or(Value::from(64)),
    );
    if change.is_empty() || change == "none" {
        state.insert(
            "stage".to_string(),
            Value::String("execute_write_simple".to_string()),
        );
        let request = write_request(&state, false, Vec::new(), sql, parameters)?;
        request_step(state, request)
    } else if change == "create" || change == "drop" || change == "alter" {
        state.insert("change".to_string(), Value::String(change));
        state.insert(
            "stage".to_string(),
            Value::String("execute_table_names".to_string()),
        );
        let table_sql = metadata_sql(&state, "tableNames", "", &[])?;
        let request = read_request(&state, table_sql, Vec::new())?;
        request_step(state, request)
    } else {
        Err(invalid())
    }
}

fn advance_execute_write_simple(
    state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    done_step(state, ok_result(write_result(&outcome.value)?))
}

fn advance_query_read(state: Map<String, Value>, outcome: FlowOutcome) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    let record = outcome.value.as_object().ok_or_else(invalid)?;
    let mut value = Map::new();
    value.insert(
        "columns".to_string(),
        record.get("columns").cloned().ok_or_else(invalid)?,
    );
    value.insert(
        "rows".to_string(),
        record.get("rows").cloned().ok_or_else(invalid)?,
    );
    value.insert(
        "truncated".to_string(),
        record.get("truncated").cloned().ok_or_else(invalid)?,
    );
    done_step(state, ok_result(Value::Object(value)))
}

fn advance_execute_table_names(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    let rows = rows_from_value(&outcome.value)?;
    let existing = column_strings(&rows, 0).ok_or_else(invalid)?;
    let change = state_string(&state, "change")?.to_string();
    if change == "create" {
        let limit = state
            .get("tableLimit")
            .and_then(Value::as_u64)
            .unwrap_or(64);
        if existing.len() as u64 >= limit {
            let message = table_failure_message("tooManyTables", "", Some(limit as i64))?;
            return done_step(state, failure_result(&message));
        }
    }
    state.insert("existing".to_string(), Value::Array(existing));
    state.insert(
        "stage".to_string(),
        Value::String("execute_owners".to_string()),
    );
    let sql = metadata_sql(&state, "owners", "", &[])?;
    let request = read_request(&state, sql, Vec::new())?;
    request_step(state, request)
}

fn advance_execute_owners(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    let owner_rows = if outcome.ok {
        rows_from_value(&outcome.value)?
    } else {
        Vec::new()
    };
    let owners = row_map(&owner_rows, false).ok_or_else(invalid)?;
    let agent_id = state_string(&state, "agentId")?.to_string();
    let mut protected = Vec::new();
    for (table, owner) in &owners {
        if owner.as_str() != Some(agent_id.as_str()) {
            protected.push(Value::String(table.clone()));
        }
    }
    let sql = state_string(&state, "sql")?.to_string();
    let parameters = state
        .get("parameters")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    state.insert(
        "stage".to_string(),
        Value::String("execute_write".to_string()),
    );
    let request = write_request(&state, false, protected, sql, parameters)?;
    request_step(state, request)
}

fn advance_execute_write(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    state.insert("writeResult".to_string(), write_result(&outcome.value)?);
    state.insert(
        "stage".to_string(),
        Value::String("execute_forget".to_string()),
    );
    let sql = metadata_sql(&state, "forgetRemoved", "", &[])?;
    let request = write_request(&state, true, Vec::new(), sql, Vec::new())?;
    request_step(state, request)
}

fn advance_execute_forget(
    mut state: Map<String, Value>,
    _outcome: FlowOutcome,
) -> Result<Value, String> {
    let agent_id = state_string(&state, "agentId")?.to_string();
    let now = state_string(&state, "now")?.to_string();
    let existing = state
        .get("existing")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let serialized = serde_json::to_string(&Value::Array(existing)).map_err(|_| invalid())?;
    let sql = metadata_sql(&state, "claimNew", "", &[])?;
    state.insert(
        "stage".to_string(),
        Value::String("execute_claim".to_string()),
    );
    let parameters = vec![
        Value::String(agent_id),
        Value::String(now),
        Value::String(serialized),
    ];
    let request = write_request(&state, true, Vec::new(), sql, parameters)?;
    request_step(state, request)
}

fn advance_execute_claim(
    state: Map<String, Value>,
    _outcome: FlowOutcome,
) -> Result<Value, String> {
    let result = state.get("writeResult").cloned().ok_or_else(invalid)?;
    done_step(state, ok_result(result))
}

fn advance_remove_drop(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    state.insert(
        "stage".to_string(),
        Value::String("remove_forget".to_string()),
    );
    let sql = metadata_sql(&state, "forgetRemoved", "", &[])?;
    let request = write_request(&state, true, Vec::new(), sql, Vec::new())?;
    request_step(state, request)
}

fn advance_remove_forget(
    state: Map<String, Value>,
    _outcome: FlowOutcome,
) -> Result<Value, String> {
    let table_name = state_string(&state, "tableName")?.to_string();
    done_step(state, ok_result(Value::String(table_name)))
}

fn base_state(input: &Map<String, Value>, flow: &str) -> Result<Map<String, Value>, String> {
    let mut state = Map::new();
    state.insert("flow".to_string(), Value::String(flow.to_string()));
    state.insert(
        "databasePath".to_string(),
        Value::String(text_field(input, "db")?.to_string()),
    );
    state.insert(
        "metadataTable".to_string(),
        Value::String("openbot_metadata".to_string()),
    );
    state.insert("limits".to_string(), agent_database_limits());
    Ok(state)
}

fn table_flow_start_op(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = text_field(input, "f")?.to_string();
    let state = base_state(input, &flow)?;
    match flow.as_str() {
        "list" | "listShared" => {
            let mut state = state;
            state.insert(
                "stage".to_string(),
                Value::String("list_schema".to_string()),
            );
            let sql = metadata_sql(&state, "schemaList", "", &[])?;
            let request = read_request(&state, sql, Vec::new())?;
            request_step(state, request)
        }
        "execute" => execute_start(state, input),
        "query" => {
            let mut state = state;
            let sql = text_field(input, "q")?.to_string();
            let parameters = match input.get("p") {
                Some(Value::Array(items)) => items.clone(),
                None | Some(Value::Null) => Vec::new(),
                _ => return Err(invalid()),
            };
            state.insert("stage".to_string(), Value::String("query_read".to_string()));
            let request = read_request(&state, sql, parameters)?;
            request_step(state, request)
        }
        "remove" => {
            let mut state = state;
            let name = text_field(input, "n")?.to_string();
            state.insert("name".to_string(), Value::String(name.clone()));
            let wanted = {
                let trimmed = name.trim();
                let mut lower = String::new();
                for character in trimmed.chars() {
                    lower.extend(character.to_lowercase());
                }
                Value::String(lower)
            };
            state.insert("wanted".to_string(), wanted);
            match opt_text(input, "a") {
                Some(agent_id) => {
                    state.insert("agentId".to_string(), Value::String(agent_id.to_string()));
                }
                None => {
                    state.insert("agentId".to_string(), Value::Null);
                }
            }
            state.insert(
                "stage".to_string(),
                Value::String("list_schema".to_string()),
            );
            let sql = metadata_sql(&state, "schemaList", "", &[])?;
            let request = read_request(&state, sql, Vec::new())?;
            request_step(state, request)
        }
        _ => Err(invalid()),
    }
}

fn table_flow_next_op(input: &Map<String, Value>) -> Result<Value, String> {
    let state_text = text_field(input, "s")?;
    let parsed: Value = serde_json::from_str(state_text).map_err(|_| invalid())?;
    let state = parsed.as_object().cloned().ok_or_else(invalid)?;
    let outcome = flow_outcome(input)?;
    let flow = state_string(&state, "flow")?.to_string();
    let stage = state_string(&state, "stage")?.to_string();
    match (flow.as_str(), stage.as_str()) {
        ("list" | "listShared" | "remove", "list_schema") => advance_list_schema(state, outcome),
        ("list" | "listShared" | "remove", "list_owners") => advance_list_owners(state, outcome),
        ("list" | "listShared" | "remove", "list_counts") => advance_list_counts(state, outcome),
        ("execute", "execute_write_simple") => advance_execute_write_simple(state, outcome),
        ("execute", "execute_table_names") => advance_execute_table_names(state, outcome),
        ("execute", "execute_owners") => advance_execute_owners(state, outcome),
        ("execute", "execute_write") => advance_execute_write(state, outcome),
        ("execute", "execute_forget") => advance_execute_forget(state, outcome),
        ("execute", "execute_claim") => advance_execute_claim(state, outcome),
        ("query", "query_read") => advance_query_read(state, outcome),
        ("remove", "remove_drop") => advance_remove_drop(state, outcome),
        ("remove", "remove_forget") => advance_remove_forget(state, outcome),
        _ => Err(invalid()),
    }
}

fn sqlite_constant(constants: Option<&Map<String, Value>>, key: &str) -> i64 {
    let full = match key {
        "attach" => "SQLITE_ATTACH",
        "detach" => "SQLITE_DETACH",
        "pragma" => "SQLITE_PRAGMA",
        "createVtable" => "SQLITE_CREATE_VTABLE",
        "function" => "SQLITE_FUNCTION",
        "insert" => "SQLITE_INSERT",
        "update" => "SQLITE_UPDATE",
        "delete" => "SQLITE_DELETE",
        "dropTable" => "SQLITE_DROP_TABLE",
        "dropVtable" => "SQLITE_DROP_VTABLE",
        "alterTable" => "SQLITE_ALTER_TABLE",
        "createTrigger" => "SQLITE_CREATE_TRIGGER",
        "dropTrigger" => "SQLITE_DROP_TRIGGER",
        "dropTempTrigger" => "SQLITE_DROP_TEMP_TRIGGER",
        "createTempTrigger" => "SQLITE_CREATE_TEMP_TRIGGER",
        "deny" => "SQLITE_DENY",
        "ok" => "SQLITE_OK",
        _ => "",
    };
    let value = constants.and_then(|map| map.get(full).or_else(|| map.get(key)));
    value
        .and_then(|entry| {
            entry
                .as_i64()
                .or_else(|| entry.as_f64().map(|number| number as i64))
        })
        .unwrap_or(0)
}

fn authorize_op(input: &Map<String, Value>) -> Result<Value, String> {
    let codes = input.get("k").and_then(Value::as_object);
    let code_of = |key: &str| sqlite_constant(codes, key);
    let action = input
        .get("a")
        .and_then(Value::as_i64)
        .or_else(|| {
            input
                .get("a")
                .and_then(Value::as_f64)
                .map(|value| value as i64)
        })
        .unwrap_or(-1);
    let first = opt_text(input, "b");
    let second = opt_text(input, "c");
    let trigger_or_view = opt_text(input, "d");
    let provisioning = flag(input, "p");
    let metadata_table = opt_text(input, "m").unwrap_or("");
    let module_pragmas = optional_string_list(input, "mp");
    let allowed_vtables = optional_string_list(input, "av");
    let denied_functions = optional_string_list(input, "df");
    let protected_tables = optional_string_list(input, "pt");
    let owned_by_another = |table: Option<&str>| -> i64 {
        if provisioning {
            return code_of("ok");
        }
        let Some(table_name) = table else {
            return code_of("ok");
        };
        let lowered = table_name.to_lowercase();
        if lowered.eq_ignore_ascii_case(metadata_table) || protected_tables.contains(&lowered) {
            code_of("deny")
        } else {
            code_of("ok")
        }
    };
    let result_code = if action == code_of("attach")
        || action == code_of("detach")
        || action == code_of("createTempTrigger")
    {
        code_of("deny")
    } else if action == code_of("pragma") {
        match (second, first) {
            (None, Some(first_text)) if module_pragmas.contains(&first_text.to_lowercase()) => {
                code_of("ok")
            }
            _ => code_of("deny"),
        }
    } else if action == code_of("createVtable") {
        match second {
            Some(second_text) if allowed_vtables.contains(&second_text.to_lowercase()) => {
                code_of("ok")
            }
            _ => code_of("deny"),
        }
    } else if action == code_of("function") {
        match second {
            Some(second_text) if denied_functions.contains(&second_text.to_lowercase()) => {
                code_of("deny")
            }
            _ => code_of("ok"),
        }
    } else if action == code_of("insert")
        || action == code_of("update")
        || action == code_of("delete")
    {
        if first.is_some_and(|name| name.eq_ignore_ascii_case(metadata_table))
            && !(provisioning && trigger_or_view.is_none())
        {
            code_of("deny")
        } else {
            code_of("ok")
        }
    } else if action == code_of("dropTable") || action == code_of("dropVtable") {
        owned_by_another(first)
    } else if action == code_of("alterTable")
        || action == code_of("createTrigger")
        || action == code_of("dropTrigger")
        || action == code_of("dropTempTrigger")
    {
        owned_by_another(second)
    } else {
        code_of("ok")
    };
    Ok(Value::from(result_code))
}

fn schema_version_decision_op(input: &Map<String, Value>) -> Result<Value, String> {
    let version = input.get("v").and_then(Value::as_i64).unwrap_or(0);
    let schema_version = input.get("s").and_then(Value::as_i64).unwrap_or(0);
    let mode = opt_text(input, "m").unwrap_or("");
    let decision = if version > schema_version {
        "newer"
    } else if mode == "write" && version < schema_version {
        "set"
    } else {
        "none"
    };
    Ok(Value::String(decision.to_string()))
}

fn evict_oldest_op(input: &Map<String, Value>) -> Result<Value, String> {
    let max_open = input.get("n").and_then(Value::as_i64).unwrap_or(0);
    let entries = input
        .get("e")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut entries: Vec<(String, f64)> = entries
        .iter()
        .filter_map(|item| {
            let pair = item.as_array()?;
            Some((
                pair.first()?.as_str()?.to_string(),
                pair.get(1)?.as_f64().unwrap_or(f64::INFINITY),
            ))
        })
        .collect();
    let mut closed: Vec<Value> = Vec::new();
    while (entries.len() as i64) >= max_open && !entries.is_empty() {
        let mut oldest: Option<usize> = None;
        let mut oldest_at = f64::INFINITY;
        for (index, (_, at)) in entries.iter().enumerate() {
            if *at < oldest_at {
                oldest_at = *at;
                oldest = Some(index);
            }
        }
        let Some(index) = oldest else {
            break;
        };
        let (key, _) = entries.remove(index);
        closed.push(Value::String(key));
    }
    Ok(Value::Array(closed))
}

fn close_path_keys_op(input: &Map<String, Value>) -> Result<Value, String> {
    let path = opt_text(input, "p").unwrap_or("");
    Ok(json!([format!("read:{path}"), format!("write:{path}")]))
}

fn cell_value_op(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = opt_text(input, "k").unwrap_or("");
    let max_chars = input.get("x").and_then(Value::as_i64).unwrap_or(0);
    let result = match kind {
        "null" => Value::Null,
        "bytes" => json!({
            "blobBytes": input.get("bl").and_then(Value::as_i64).unwrap_or(0)
        }),
        "bigint" => {
            let text = opt_text(input, "bi").unwrap_or("");
            match text.parse::<i64>() {
                Ok(number) if number.abs() <= 9_007_199_254_740_991 => Value::from(number),
                _ => Value::String(text.to_string()),
            }
        }
        "number" => input.get("nv").cloned().unwrap_or(Value::Null),
        _ => {
            let text = opt_text(input, "tx").unwrap_or("");
            let chars: Vec<char> = text.chars().collect();
            if (chars.len() as i64) > max_chars {
                let head: String = chars.iter().take(max_chars.max(0) as usize).collect();
                Value::String(format!("{head}\u{2026}"))
            } else {
                Value::String(text.to_string())
            }
        }
    };
    Ok(result)
}

fn write_result_op(input: &Map<String, Value>) -> Result<Value, String> {
    let changes = input.get("c").and_then(Value::as_f64).unwrap_or(0.0);
    let rowid = if let Some(Value::String(text)) = input.get("rb") {
        match text.parse::<i64>() {
            Ok(number) if number.abs() <= 9_007_199_254_740_991 => Value::from(number),
            _ => Value::Null,
        }
    } else {
        input.get("rn").cloned().unwrap_or(Value::Null)
    };
    Ok(json!({
        "columns": [],
        "rows": [],
        "truncated": false,
        "changes": changes,
        "lastInsertRowid": rowid,
    }))
}

fn path_basename(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn replace_all_text(text: &str, search: &str, replacement: &str) -> String {
    if search.is_empty() {
        return text.to_string();
    }
    text.replace(search, replacement)
}

fn redact_failure_op(input: &Map<String, Value>) -> Result<Value, String> {
    let failure = input
        .get("f")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let database_path = opt_text(input, "p").unwrap_or("");
    let mut out = failure.clone();
    if let Some(Value::String(message)) = failure.get("message") {
        out.insert(
            "message".to_string(),
            Value::String(replace_all_text(
                message,
                database_path,
                &path_basename(database_path),
            )),
        );
    }
    Ok(Value::Object(out))
}

fn database_failure_op(input: &Map<String, Value>) -> Result<Value, String> {
    let code = input.get("c").and_then(Value::as_i64).or_else(|| {
        input
            .get("c")
            .and_then(Value::as_f64)
            .map(|value| value as i64)
    });
    let message = opt_text(input, "m").unwrap_or("");
    let mode = opt_text(input, "o").unwrap_or("");
    let database_path = opt_text(input, "p").unwrap_or("");
    let redacted = replace_all_text(message, database_path, &path_basename(database_path));
    let full = 13i64;
    let busy = 5i64;
    let readonly = 8i64;
    let (kind, text) = if code == Some(full) {
        (
            "size-limit",
            "The shared database reached its 256 MB limit. Delete rows or tables that are no longer needed.",
        )
    } else if mode == "write" && code.is_some_and(|value| (value & 0xff) == readonly) {
        (
            "sqlite",
            "Nothing was saved, because OpenBot does not have permission to change the shared tables file or its Data folder. The user account that runs OpenBot needs permission to change that folder and the files in it.",
        )
    } else if code == Some(busy) {
        (
            "busy",
            "The shared database was busy with another statement. Try the call again.",
        )
    } else if message.to_lowercase().contains("not authorized") {
        (
            "not-authorized",
            "SQLite refused part of this statement. ATTACH, DETACH, PRAGMA, VACUUM, extensions, and TEMP triggers are not available, and a table another agent created cannot be dropped, altered, or given a trigger.",
        )
    } else {
        ("sqlite", redacted.as_str())
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert("message".to_string(), Value::String(text.to_string()));
    if let Some(code_value) = code {
        out.insert("sqliteCode".to_string(), Value::from(code_value));
    }
    Ok(Value::Object(out))
}

fn reopen_chmod_list_op(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("e")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut targets: Vec<Value> = Vec::new();
    for entry in entries {
        let record = entry.as_object().ok_or_else(invalid)?;
        if flag(record, "o") {
            continue;
        }
        let Some(mode) = record.get("m").and_then(Value::as_i64) else {
            continue;
        };
        let bits = record.get("b").and_then(Value::as_i64).unwrap_or(0);
        let path = record.get("p").and_then(Value::as_str).unwrap_or("");
        targets.push(json!([path, mode | bits]));
    }
    Ok(Value::Array(targets))
}

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_row_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err(invalid()),
    }
}

fn thread_row_op(input: &Map<String, Value>) -> Result<Value, String> {
    let row = input
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let origin = required_string(row, "origin")?;
    let title_source = required_string(row, "title_source")?;
    let outcome = optional_row_string(row, "outcome")?;
    let source_thread = optional_row_string(row, "branch_source_thread_id")?;
    let source_message = optional_row_string(row, "branch_source_message_id")?;
    let through_message = optional_row_string(row, "branch_through_message_id")?;
    let branch_columns = [&source_thread, &source_message, &through_message]
        .iter()
        .filter(|value| !value.is_null())
        .count();
    if branch_columns != 0 && branch_columns != 3 {
        return Err(invalid());
    }
    if !matches!(origin.as_str(), "user" | "agent") {
        return Err(invalid());
    }
    if !matches!(title_source.as_str(), "auto" | "agent" | "user") {
        return Err(invalid());
    }
    if let Value::String(text) = &outcome
        && !matches!(text.as_str(), "completed" | "failed" | "interrupted")
    {
        return Err(invalid());
    }
    let branch = if branch_columns == 3 {
        let mut inner = Map::new();
        inner.insert("sourceThreadId".to_string(), source_thread.clone());
        inner.insert("sourceMessageId".to_string(), source_message.clone());
        inner.insert("throughMessageId".to_string(), through_message.clone());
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
    thread.insert("error".to_string(), optional_row_string(row, "error")?);
    thread.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    thread.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    thread.insert(
        "closedAt".to_string(),
        optional_row_string(row, "archived_at")?,
    );
    thread.insert("branch".to_string(), branch);
    thread.insert(
        "routineId".to_string(),
        optional_row_string(row, "routine_id")?,
    );
    Ok(Value::Object(thread))
}

fn thread_delete_proceed_op(input: &Map<String, Value>) -> Result<Value, String> {
    let count = input.get("count").and_then(Value::as_f64).unwrap_or(0.0);
    let proceed = if opt_text(input, "mode") == Some("count") {
        count > 0.0
    } else {
        flag(input, "found")
    };
    Ok(Value::Bool(proceed))
}

fn marketplace_source_allows(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    let string_ok = |key: &str| map.get(key).is_some_and(Value::is_string);
    let version = map.get("version").and_then(Value::as_f64);
    let version_ok = version.is_some_and(|number| number.fract() == 0.0 && number > 0.0);
    let strings_ok = |key: &str| {
        map.get(key)
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().all(Value::is_string))
    };
    (string_ok("listingId") || string_ok("agentId"))
        && string_ok("versionId")
        && version_ok
        && strings_ok("skillIds")
        && strings_ok("routineIds")
}

fn normalize_marketplace_value(value: Option<&Value>) -> Result<Value, String> {
    let record = value.and_then(Value::as_object);
    let is_record = record.is_some();
    let listing_id = record
        .and_then(|map| map.get("listingId"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            record
                .and_then(|map| map.get("agentId"))
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    let version_id = record
        .and_then(|map| map.get("versionId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let version = record
        .and_then(|map| map.get("version"))
        .filter(|entry| entry.is_number())
        .cloned();
    let valid_list = |key: &str| {
        record
            .and_then(|map| map.get(key))
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().all(Value::is_string))
    };
    let skill_ids_valid = is_record && valid_list("skillIds");
    let routine_ids_valid = is_record && valid_list("routineIds");
    if !is_record {
        return Ok(Value::String(
            "error:The stored marketplace source is invalid.".to_string(),
        ));
    }
    if listing_id.is_none() || version_id.is_none() || version.is_none() {
        return Ok(Value::String(
            "error:The stored marketplace source has no listing id.".to_string(),
        ));
    }
    if !skill_ids_valid || !routine_ids_valid {
        return Ok(Value::String(
            "error:The stored marketplace source is invalid.".to_string(),
        ));
    }
    let mut out = Map::new();
    out.insert(
        "listingId".to_string(),
        Value::String(listing_id.unwrap_or_default()),
    );
    out.insert(
        "versionId".to_string(),
        Value::String(version_id.unwrap_or_default()),
    );
    out.insert(
        "version".to_string(),
        Value::from(version.unwrap_or(Value::Null).as_f64().unwrap_or(0.0)),
    );
    out.insert(
        "skillIds".to_string(),
        record
            .and_then(|map| map.get("skillIds"))
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    out.insert(
        "routineIds".to_string(),
        record
            .and_then(|map| map.get("routineIds"))
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    Ok(Value::Object(out))
}

fn valid_agent_id_for_windows(id: &str, windows: bool) -> bool {
    if !valid_agent_id_str(id) {
        return false;
    }
    if !windows {
        return true;
    }
    let trimmed = id.trim_end_matches(|ch| ch == '/' || ch == '\\');
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or("");
    base == id
}

fn stored_agent_base_from_record(record: &Map<String, Value>, windows: bool) -> bool {
    let id_string = matches!(record.get("id"), Some(Value::String(_)));
    let valid_id = record
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| valid_agent_id_for_windows(id, windows));
    let name_string = matches!(record.get("name"), Some(Value::String(_)));
    let title_string = matches!(record.get("title"), Some(Value::String(_)));
    let description_string = matches!(record.get("description"), Some(Value::String(_)));
    let notifications_bool = is_boolean_value(record.get("notifications"));
    let model_valid = is_agent_model(record.get("model"));
    let effort_valid = is_reasoning_effort(record.get("reasoningEffort"));
    let thread_id_ok = matches!(
        record.get("threadId"),
        Some(Value::String(_)) | Some(Value::Null)
    );
    let workspace_path_string = matches!(record.get("workspacePath"), Some(Value::String(_)));
    let preview_string = matches!(record.get("preview"), Some(Value::String(_)));
    let updated_at_ok = matches!(
        record.get("updatedAt"),
        Some(Value::String(_)) | Some(Value::Null)
    );
    id_string
        && valid_id
        && name_string
        && title_string
        && description_string
        && notifications_bool
        && model_valid
        && effort_valid
        && thread_id_ok
        && workspace_path_string
        && preview_string
        && updated_at_ok
}

fn optional_matches(
    record: &Map<String, Value>,
    key: &str,
    check: fn(Option<&Value>) -> bool,
) -> bool {
    match record.get(key) {
        None => true,
        Some(value) => check(Some(value)),
    }
}

fn is_agent_session_setting_resets(value: Option<&Value>) -> bool {
    let Some(Value::Array(items)) = value else {
        return false;
    };
    items.len() <= 32
        && items.iter().all(|item| match item {
            Value::String(text) => nonempty(text, 160),
            _ => false,
        })
}

fn stored_agent_from_record(
    record: &Map<String, Value>,
    windows: bool,
    hidden_at_ok: bool,
) -> bool {
    if !stored_agent_base_from_record(record, windows) {
        return false;
    }
    if !optional_matches(record, "provider", is_agent_provider)
        || !optional_matches(
            record,
            "sessionSettingOverrides",
            is_agent_session_setting_overrides,
        )
        || !optional_matches(
            record,
            "sessionSettingResets",
            is_agent_session_setting_resets,
        )
        || !optional_matches(record, "access", is_agent_access)
        || !optional_matches(record, "additionalFolders", is_agent_additional_folders)
        || !optional_matches(record, "excludedFolders", is_agent_additional_folders)
        || !optional_matches(record, "browserProfileId", is_browser_profile_id)
        || !optional_matches(record, "busyMessageMode", is_busy_message_mode)
        || !optional_matches(record, "taskLimit", is_agent_task_limit)
        || !optional_matches(record, "providerAccountId", is_provider_account_id)
        || !optional_matches(record, "pinnedAccountId", is_provider_account_id)
        || !optional_matches(record, "backupModels", is_agent_backup_models)
        || !optional_matches(record, "usageLimitReturn", is_agent_usage_limit_return)
        || !optional_matches(record, "pendingRuntime", is_agent_pending_runtime)
        || !optional_matches(record, "avatarColor", is_avatar_color)
        || !optional_matches(record, "chatColor", is_avatar_color)
        || !optional_matches(record, "liveVoice", is_codex_live_voice)
        || !optional_matches(record, "spokenVoice", is_speech_voice)
    {
        return false;
    }
    for key in [
        "computerUse",
        "allowAutomation",
        "allowNewChat",
        "quickAcknowledgement",
        "ownBrowserSession",
        "fastMode",
        "ultrafast",
    ] {
        if let Some(value) = record.get(key)
            && !is_boolean_value(Some(value))
        {
            return false;
        }
    }
    if let Some(value) = record.get("memory")
        && !matches!(value, Value::Bool(false))
    {
        return false;
    }
    if record.contains_key("hiddenAt") && !hidden_at_ok {
        return false;
    }
    if !is_avatar_seed(record.get("avatarSeed")) {
        return false;
    }
    if !matches!(record.get("avatarHue"), Some(Value::Null))
        && !is_avatar_hue(record.get("avatarHue"))
    {
        return false;
    }
    match record.get("marketplaceSource") {
        None => true,
        Some(value) => marketplace_source_allows(value),
    }
}

fn is_legacy_avatar_shape(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text))
            if matches!(
                text.as_str(),
                "blob" | "pebble" | "squircle" | "tablet" | "wedge" | "hex" | "cloud" | "teardrop"
            )
    )
}

fn is_legacy_avatar_color(value: Option<&Value>) -> bool {
    matches!(
        value,
        Some(Value::String(text))
            if matches!(
                text.as_str(),
                "black"
                    | "brown"
                    | "red"
                    | "orange"
                    | "yellow"
                    | "green"
                    | "cyan"
                    | "blue"
                    | "violet"
                    | "magenta"
                    | "gray"
            )
    )
}

fn stored_agent_valid_op(input: &Map<String, Value>) -> Result<Value, String> {
    let windows = flag(input, "windows");
    let hidden_at_ok = flag(input, "hiddenAtOk");
    let result = match input.get("value") {
        Some(Value::Object(map)) => stored_agent_from_record(map, windows, hidden_at_ok),
        _ => false,
    };
    Ok(Value::Bool(result))
}

fn migrate_legacy_agent_value(agent: &Map<String, Value>) -> Value {
    let pick = |key: &str| agent.get(key).cloned().unwrap_or(Value::Null);
    let model = agent.get("model").and_then(Value::as_str).unwrap_or("");
    let provider = if model.starts_with("claude-") {
        "claude"
    } else if model.starts_with("grok-") {
        "grok"
    } else {
        "codex"
    };
    json!({
        "id": pick("id"),
        "name": pick("name"),
        "title": pick("title"),
        "description": pick("description"),
        "notifications": pick("notifications"),
        "provider": provider,
        "model": pick("model"),
        "reasoningEffort": pick("reasoningEffort"),
        "access": "full",
        "computerUse": true,
        "threadId": pick("threadId"),
        "workspacePath": pick("workspacePath"),
        "preview": pick("preview"),
        "updatedAt": pick("updatedAt"),
        "avatarSeed": pick("id"),
        "avatarHue": Value::Null,
        "avatarUrl": Value::Null,
    })
}

fn normalize_stored_agent_value(agent: &Map<String, Value>) -> Result<Value, String> {
    let provider = match agent.get("provider") {
        None | Some(Value::Null) => {
            let model = agent.get("model").and_then(Value::as_str).unwrap_or("");
            let provider = if model.starts_with("claude-") {
                "claude"
            } else if model.starts_with("grok-") {
                "grok"
            } else {
                "codex"
            };
            Value::String(provider.to_string())
        }
        Some(value) => value.clone(),
    };
    let access = match agent.get("access") {
        None | Some(Value::Null) => Value::String("full".to_string()),
        Some(value) => value.clone(),
    };
    let computer_use = match agent.get("computerUse") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(value)) => *value,
        Some(_) => false,
    };
    let mut avatar_valid = false;
    if let Some(Value::String(url)) = agent.get("avatarUrl") {
        let expected = agent.get("id").and_then(Value::as_str);
        match parse_avatar_url_for(url, expected) {
            Ok(Some(_)) => avatar_valid = true,
            Ok(None) => {}
            Err(_) => return Err("Native operation is unavailable.".to_string()),
        }
    }
    let marketplace_present = agent.contains_key("marketplaceSource");
    let mut normalized_marketplace = Value::Null;
    if marketplace_present {
        let normalized = normalize_marketplace_value(agent.get("marketplaceSource"))?;
        if let Value::String(text) = &normalized
            && let Some(message) = text.strip_prefix("error:")
        {
            return Err(message.to_string());
        }
        normalized_marketplace = normalized;
    }
    let mut next = agent.clone();
    next.insert("provider".to_string(), provider);
    next.insert("access".to_string(), access);
    next.insert("computerUse".to_string(), Value::Bool(computer_use));
    next.insert(
        "avatarUrl".to_string(),
        if avatar_valid {
            agent.get("avatarUrl").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    if marketplace_present {
        next.insert("marketplaceSource".to_string(), normalized_marketplace);
    }
    Ok(Value::Object(next))
}

fn normalize_stored_agent_op(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(Value::Object(agent)) = input.get("value") else {
        return Err(invalid());
    };
    match normalize_stored_agent_value(agent) {
        Ok(value) => Ok(json!({ "ok": true, "agent": value })),
        Err(message) => Ok(json!({ "ok": false, "error": message })),
    }
}

fn stored_state_op(input: &Map<String, Value>) -> Result<Value, String> {
    let windows = flag(input, "w");
    let Some(Value::Object(parsed)) = input.get("p") else {
        return Ok(json!({ "s": "c" }));
    };
    let Some(Value::Bool(examples_initialized)) = parsed.get("examplesInitialized") else {
        return Ok(json!({ "s": "c" }));
    };
    let Some(Value::Array(stored)) = parsed.get("bots") else {
        return Ok(json!({ "s": "c" }));
    };
    if stored.iter().any(|agent| {
        agent
            .as_object()
            .is_some_and(|map| map.contains_key("role"))
    }) {
        return Ok(json!({ "s": "o" }));
    }
    let version = parsed.get("version").and_then(Value::as_f64);
    let hidden_ok: Vec<bool> = input
        .get("h")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_bool() == Some(true))
                .collect()
        })
        .unwrap_or_default();
    let mut agents: Vec<Value> = Vec::new();
    if version == Some(1.0)
        && stored.iter().all(|item| {
            item.as_object().is_some_and(|map| {
                stored_agent_base_from_record(map, windows)
                    && is_legacy_avatar_shape(map.get("avatarShape"))
                    && is_legacy_avatar_color(map.get("avatarColor"))
            })
        })
    {
        for item in stored {
            let Some(map) = item.as_object() else {
                return Ok(json!({ "s": "c" }));
            };
            agents.push(migrate_legacy_agent_value(map));
        }
    } else if version == Some(2.0)
        && stored.iter().enumerate().all(|(index, item)| {
            item.as_object().is_some_and(|map| {
                stored_agent_from_record(
                    map,
                    windows,
                    hidden_ok.get(index).copied().unwrap_or(false),
                )
            })
        })
    {
        for item in stored {
            let Some(map) = item.as_object() else {
                return Ok(json!({ "s": "c" }));
            };
            match normalize_stored_agent_value(map) {
                Ok(value) => agents.push(value),
                Err(message) => return Ok(json!({ "s": "m", "m": message })),
            }
        }
    } else {
        return Ok(json!({ "s": "c" }));
    }
    let mut seen: Vec<String> = Vec::new();
    for agent in &agents {
        let id = agent
            .as_object()
            .and_then(|map| map.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if seen.iter().any(|value| value == id) {
            return Ok(json!({ "s": "d" }));
        }
        seen.push(id.to_string());
    }
    Ok(json!({
        "s": "ok",
        "v": {
            "version": 2,
            "examplesInitialized": examples_initialized,
            "agents": agents,
        },
    }))
}

fn join_path(root: &str, name: &str) -> String {
    Path::new(root).join(name).to_string_lossy().to_string()
}

fn unclaimed_legacy_id(id: &str, agent_ids: &[String]) -> Option<String> {
    let legacy = legacy_agent_id(id);
    if legacy == id {
        return Some(id.to_string());
    }
    if agent_ids.iter().any(|candidate| candidate == &legacy) {
        return None;
    }
    Some(legacy)
}

fn reconcile_workspace_start_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "id")?;
    let workspace_path = text_field(input, "wp")?;
    let agents_root = text_field(input, "a")?;
    let legacy_root = text_field(input, "l")?;
    let agent_ids = optional_string_list(input, "ids");
    let Some(legacy_id) = unclaimed_legacy_id(agent_id, &agent_ids) else {
        return Ok(json!({ "skip": true }));
    };
    let target_path = join_path(agents_root, agent_id);
    let legacy_path = join_path(legacy_root, &legacy_id);
    if legacy_path == target_path {
        return Ok(json!({ "skip": true }));
    }
    Ok(json!({
        "skip": false,
        "tp": target_path,
        "lp": legacy_path,
        "wp": workspace_path,
    }))
}

fn reconcile_workspace_decide_op(input: &Map<String, Value>) -> Result<Value, String> {
    let current = input.get("c");
    let legacy = input.get("l");
    let workspace_path = text_field(input, "wp")?;
    let target_path = text_field(input, "tp")?;
    if current == Some(&Value::Bool(false)) && legacy == Some(&Value::Bool(true)) {
        return Ok(json!({ "a": "rename" }));
    }
    if current == Some(&Value::Bool(true))
        && legacy == Some(&Value::Bool(false))
        && workspace_path != target_path
    {
        return Ok(json!({ "a": "set", "p": target_path }));
    }
    Ok(json!({ "a": "none" }))
}

fn reconcile_workspace_renamed_op(input: &Map<String, Value>) -> Result<Value, String> {
    let ok = flag(input, "ok");
    let workspace_path = text_field(input, "wp")?;
    let target_path = text_field(input, "tp")?;
    let legacy_path = text_field(input, "lp")?;
    let (relocated, path) = if ok {
        if workspace_path == target_path {
            (false, Value::Null)
        } else {
            (true, Value::String(target_path.to_string()))
        }
    } else if workspace_path == legacy_path {
        (false, Value::Null)
    } else {
        (true, Value::String(legacy_path.to_string()))
    };
    Ok(json!({ "r": relocated, "p": path }))
}

fn application_workspace(stored: &str, agent_id: &str) -> bool {
    let parts: Vec<&str> = stored.split(['/', '\\']).collect();
    let name = parts.last().copied().unwrap_or("");
    let folder = if parts.len() >= 2 {
        parts[parts.len() - 2]
    } else {
        ""
    };
    let legacy = legacy_agent_id(agent_id);
    if folder == "Agents" {
        name == agent_id
    } else {
        folder == "Bots" && (name == agent_id || name == legacy)
    }
}

fn rebase_plan_op(input: &Map<String, Value>) -> Result<Value, String> {
    let workspace_path = text_field(input, "wp")?;
    let agent_id = text_field(input, "id")?;
    let agents_root = text_field(input, "a")?;
    if !application_workspace(workspace_path, agent_id) || flag(input, "inside") {
        return Ok(json!({ "skip": true }));
    }
    Ok(json!({
        "skip": false,
        "tp": join_path(agents_root, agent_id),
    }))
}

fn avatar_reconcile_start_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "id")?;
    let avatars_root = text_field(input, "r")?;
    let agent_ids = optional_string_list(input, "ids");
    let Some(legacy_id) = unclaimed_legacy_id(agent_id, &agent_ids) else {
        return Ok(json!({ "skip": true }));
    };
    if legacy_id == agent_id {
        return Ok(json!({ "skip": true }));
    }
    Ok(json!({
        "skip": false,
        "cp": join_path(avatars_root, agent_id),
        "lp": join_path(avatars_root, &legacy_id),
    }))
}

fn avatar_file_name_for(mime_type: &str) -> Option<&'static str> {
    match mime_type {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

fn avatar_file_name_op(input: &Map<String, Value>) -> Result<Value, String> {
    let avatar_url = opt_text(input, "u").unwrap_or("");
    let agent_id = text_field(input, "id")?;
    let parsed = parse_avatar_url_for(avatar_url, Some(agent_id))?;
    let Some((version, mime_type)) = parsed else {
        return Ok(Value::Null);
    };
    let extension = avatar_file_name_for(&mime_type).unwrap_or("png");
    Ok(Value::String(format!("{version}.{extension}")))
}

fn avatar_target_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "aid")?;
    let avatars_root = text_field(input, "r")?;
    let version = text_field(input, "v")?;
    let mime_type = text_field(input, "m")?;
    let extension = avatar_file_name_for(mime_type).ok_or_else(invalid)?;
    let directory = join_path(avatars_root, agent_id);
    let target = join_path(&directory, &format!("{version}.{extension}"));
    let url = format!(
        "openbot-avatar://agent/{}?v={}&type={}",
        percent_encode_component(agent_id),
        form_encode(version),
        form_encode(mime_type)
    );
    Ok(json!({ "d": directory, "t": target, "u": url }))
}

fn resolve_avatar_op(input: &Map<String, Value>) -> Result<Value, String> {
    let avatar_url = match input.get("u") {
        Some(Value::String(text)) => text.as_str(),
        _ => return Ok(Value::Null),
    };
    let agent_id = text_field(input, "id")?;
    let avatars_root = text_field(input, "r")?;
    let parsed = parse_avatar_url_for(avatar_url, Some(agent_id))?;
    let Some((version, mime_type)) = parsed else {
        return Ok(Value::Null);
    };
    let extension = avatar_file_name_for(&mime_type).unwrap_or("png");
    Ok(json!({
        "path": join_path(&join_path(avatars_root, agent_id), &format!("{version}.{extension}")),
        "mimeType": mime_type,
        "version": version,
    }))
}

fn legacy_root_plan_op(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = optional_string_list(input, "e");
    let stage_entries: Vec<Value> = entries
        .iter()
        .filter(|entry| entry.ends_with(".openbot-stage"))
        .map(|entry| Value::String(entry.clone()))
        .collect();
    let remove_root = stage_entries.len() == entries.len();
    Ok(json!({
        "s": stage_entries,
        "c": remove_root,
    }))
}

fn delete_agent_paths_op(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let agents_root = text_field(input, "a")?;
    let avatars_root = text_field(input, "v")?;
    let legacy_root = text_field(input, "l")?;
    let duplications_root = text_field(input, "u")?;
    let agent_ids = optional_string_list(input, "ids");
    let avatar_dir = join_path(avatars_root, id);
    let agent_dir = join_path(agents_root, id);
    let agent_paths = vec![
        Value::String(avatar_dir.clone()),
        Value::String(format!("{avatar_dir}.openbot-stage")),
        Value::String(agent_dir.clone()),
        Value::String(format!("{agent_dir}.openbot-stage")),
    ];
    let mut legacy_paths = vec![Value::String(join_path(legacy_root, id))];
    if let Some(legacy_id) = unclaimed_legacy_id(id, &agent_ids) {
        legacy_paths.push(Value::String(join_path(avatars_root, &legacy_id)));
        legacy_paths.push(Value::String(join_path(legacy_root, &legacy_id)));
    }
    Ok(json!({
        "a": agent_paths,
        "m": join_path(duplications_root, &format!("{id}.pending")),
        "l": legacy_paths,
    }))
}

fn agent_id_by_spelling_op(input: &Map<String, Value>) -> Result<Value, String> {
    let wanted = text_field(input, "w")?;
    let ids = optional_string_list(input, "ids");
    if let Some(found) = ids.iter().find(|id| id.as_str() == wanted) {
        return Ok(Value::String(found.clone()));
    }
    if let Some(found) = ids.iter().find(|id| legacy_agent_id(id.as_str()) == wanted) {
        return Ok(Value::String(found.clone()));
    }
    Ok(Value::Null)
}

fn unclaimed_legacy_id_op(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let ids = optional_string_list(input, "ids");
    Ok(unclaimed_legacy_id(id, &ids)
        .map(Value::String)
        .unwrap_or(Value::Null))
}

fn recover_entry_list_op(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("e")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for entry in entries {
        let Some(record) = entry.as_object() else {
            continue;
        };
        if record.get("isFile") != Some(&Value::Bool(true)) {
            continue;
        }
        let Some(name) = record.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(id) = name.strip_suffix(".pending") else {
            continue;
        };
        if !is_generated_agent_id(id) {
            continue;
        }
        out.push(json!({ "i": id, "n": name }));
    }
    Ok(Value::Array(out))
}

fn recover_cleanup_op(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let agent_id = text_field(input, "aid")?;
    let file_name = text_field(input, "fn")?;
    let agents_root = text_field(input, "a")?;
    let legacy_root = text_field(input, "l")?;
    let avatars_root = text_field(input, "v")?;
    let duplications_root = text_field(input, "u")?;
    let names: Vec<&str> = if agent_id == id {
        vec![id]
    } else {
        vec![id, agent_id]
    };
    let mut paths = Vec::new();
    for root in [agents_root, legacy_root, avatars_root] {
        for name in &names {
            let joined = join_path(root, name);
            paths.push(Value::String(joined.clone()));
            paths.push(Value::String(format!("{joined}.openbot-stage")));
        }
    }
    Ok(json!({
        "p": paths,
        "m": join_path(duplications_root, file_name),
    }))
}

fn unclaimed_threads_plan_op(input: &Map<String, Value>) -> Result<Value, String> {
    let threads = input
        .get("unclaimed")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut assignments = Vec::new();
    let mut adopted = 0i64;
    for thread in threads {
        let Some(agent_id) = thread.get("agentId").and_then(Value::as_str) else {
            continue;
        };
        let Some(thread_id) = thread.get("threadId").and_then(Value::as_str) else {
            continue;
        };
        let matched = agents
            .iter()
            .filter_map(Value::as_object)
            .find(|agent| agent.get("id").and_then(Value::as_str) == Some(agent_id))
            .or_else(|| {
                agents.iter().filter_map(Value::as_object).find(|agent| {
                    agent
                        .get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| legacy_agent_id(id) == agent_id)
                })
            });
        let Some(agent) = matched else {
            continue;
        };
        let has_thread = js_truthy(agent.get("threadId"));
        if has_thread {
            continue;
        }
        let Some(target_id) = agent.get("id").and_then(Value::as_str) else {
            continue;
        };
        assignments.push(json!({ "agentId": target_id, "threadId": thread_id }));
        adopted += 1;
    }
    let stranded = threads.len() as i64 - adopted;
    Ok(json!({
        "assignments": assignments,
        "adopted": adopted,
        "stranded": stranded,
    }))
}

fn default_provider_model(provider: &str) -> &'static str {
    match provider {
        "codex" => "gpt-6-luna",
        "claude" => "claude-haiku-5-5",
        "grok" => "grok-4.7",
        "inception" => "mercury-3",
        "deepseek" => "deepseek-v4-pro",
        "openrouter" => "anthropic/claude-sonnet-5.5",
        _ => "",
    }
}

fn readable_folders_value(value: Option<&Value>) -> Value {
    let Some(Value::Array(items)) = value else {
        return Value::Array(Vec::new());
    };
    let filtered: Vec<Value> = items
        .iter()
        .filter(|item| match item {
            Value::String(text) => {
                let length = utf16_len(text);
                length > 0 && length <= 4096
            }
            _ => false,
        })
        .take(32)
        .cloned()
        .collect();
    Value::Array(filtered)
}

enum StoredRead {
    Read {
        agent: Value,
        repaired: Vec<String>,
    },
    Unreadable {
        field: &'static str,
        id: Option<String>,
    },
}

fn rsa_keep(
    repaired: &mut Vec<String>,
    record: &Map<String, Value>,
    field: &str,
    ok: bool,
    fallback: Option<Value>,
) -> Option<Value> {
    if ok {
        record.get(field).cloned()
    } else {
        repaired.push(field.to_string());
        fallback
    }
}

fn read_stored_agent_value(
    agent: &Map<String, Value>,
    windows: bool,
    hidden_at_ok: bool,
    now_iso: &str,
) -> StoredRead {
    let raw_id = agent.get("id").cloned().unwrap_or(Value::Null);
    let valid_id = agent
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| valid_agent_id_for_windows(id, windows));
    if !valid_id {
        return StoredRead::Unreadable {
            field: "id",
            id: None,
        };
    }
    let id_text = match &raw_id {
        Value::String(text) => text.clone(),
        _ => String::new(),
    };
    if !matches!(agent.get("workspacePath"), Some(Value::String(_))) {
        return StoredRead::Unreadable {
            field: "workspacePath",
            id: Some(id_text),
        };
    }
    if !matches!(
        agent.get("threadId"),
        Some(Value::String(_)) | Some(Value::Null)
    ) {
        return StoredRead::Unreadable {
            field: "threadId",
            id: Some(id_text),
        };
    }
    let mut repaired: Vec<String> = Vec::new();
    let provider_ok = match agent.get("provider") {
        None => true,
        Some(value) => is_agent_provider(Some(value)),
    };
    let provider = rsa_keep(&mut repaired, agent, "provider", provider_ok, None);
    let default_model = match agent.get("provider") {
        Some(Value::String(provider))
            if is_agent_provider(Some(&Value::String(provider.clone()))) =>
        {
            default_provider_model(provider)
        }
        _ => "gpt-6-luna",
    };
    let model = rsa_keep(
        &mut repaired,
        agent,
        "model",
        is_agent_model(agent.get("model")),
        Some(Value::String(default_model.to_string())),
    )
    .unwrap_or(Value::Null);
    let access_ok = match agent.get("access") {
        None => true,
        Some(value) => is_agent_access(Some(value)),
    };
    let access = rsa_keep(
        &mut repaired,
        agent,
        "access",
        access_ok,
        Some(Value::String("full".to_string())),
    );
    let additional_ok = match agent.get("additionalFolders") {
        None => true,
        Some(value) => is_agent_additional_folders(Some(value)),
    };
    let additional_folders = if additional_ok {
        agent.get("additionalFolders").cloned()
    } else {
        repaired.push("additionalFolders".to_string());
        Some(readable_folders_value(agent.get("additionalFolders")))
    };
    let excluded_ok = match agent.get("excludedFolders") {
        None => true,
        Some(value) => is_agent_additional_folders(Some(value)),
    };
    let excluded_folders = if excluded_ok {
        agent.get("excludedFolders").cloned()
    } else {
        repaired.push("excludedFolders".to_string());
        Some(readable_folders_value(agent.get("excludedFolders")))
    };
    let optional_bool = |key: &str| match agent.get(key) {
        None => true,
        Some(value) => is_boolean_value(Some(value)),
    };
    let computer_use = rsa_keep(
        &mut repaired,
        agent,
        "computerUse",
        optional_bool("computerUse"),
        Some(Value::Bool(true)),
    );
    let allow_automation = rsa_keep(
        &mut repaired,
        agent,
        "allowAutomation",
        optional_bool("allowAutomation"),
        None,
    );
    let allow_new_chat = rsa_keep(
        &mut repaired,
        agent,
        "allowNewChat",
        optional_bool("allowNewChat"),
        None,
    );
    let quick_acknowledgement = rsa_keep(
        &mut repaired,
        agent,
        "quickAcknowledgement",
        optional_bool("quickAcknowledgement"),
        None,
    );
    let memory_ok = match agent.get("memory") {
        None => true,
        Some(value) => matches!(value, Value::Bool(false)),
    };
    let memory = rsa_keep(&mut repaired, agent, "memory", memory_ok, None);
    let own_browser_session = rsa_keep(
        &mut repaired,
        agent,
        "ownBrowserSession",
        optional_bool("ownBrowserSession"),
        None,
    );
    let browser_profile_id = rsa_keep(
        &mut repaired,
        agent,
        "browserProfileId",
        optional_matches(agent, "browserProfileId", is_browser_profile_id),
        None,
    );
    let fast_mode = rsa_keep(
        &mut repaired,
        agent,
        "fastMode",
        optional_bool("fastMode"),
        None,
    );
    let ultrafast = rsa_keep(
        &mut repaired,
        agent,
        "ultrafast",
        optional_bool("ultrafast"),
        None,
    );
    let busy_message_mode = rsa_keep(
        &mut repaired,
        agent,
        "busyMessageMode",
        optional_matches(agent, "busyMessageMode", is_busy_message_mode),
        None,
    );
    let task_limit = rsa_keep(
        &mut repaired,
        agent,
        "taskLimit",
        optional_matches(agent, "taskLimit", is_agent_task_limit),
        None,
    );
    let provider_account_id = rsa_keep(
        &mut repaired,
        agent,
        "providerAccountId",
        optional_matches(agent, "providerAccountId", is_provider_account_id),
        None,
    );
    let backup_models = rsa_keep(
        &mut repaired,
        agent,
        "backupModels",
        optional_matches(agent, "backupModels", is_agent_backup_models),
        None,
    );
    let usage_limit_return = rsa_keep(
        &mut repaired,
        agent,
        "usageLimitReturn",
        optional_matches(agent, "usageLimitReturn", is_agent_usage_limit_return),
        None,
    );
    let pending_runtime = rsa_keep(
        &mut repaired,
        agent,
        "pendingRuntime",
        optional_matches(agent, "pendingRuntime", is_agent_pending_runtime),
        None,
    );
    let pinned_account_id = rsa_keep(
        &mut repaired,
        agent,
        "pinnedAccountId",
        optional_matches(agent, "pinnedAccountId", is_provider_account_id),
        None,
    );
    let hidden_at = rsa_keep(
        &mut repaired,
        agent,
        "hiddenAt",
        hidden_at_ok,
        Some(Value::String(now_iso.to_string())),
    );
    let avatar_hue_ok = matches!(agent.get("avatarHue"), Some(Value::Null))
        || is_avatar_hue(agent.get("avatarHue"));
    let avatar_hue = rsa_keep(
        &mut repaired,
        agent,
        "avatarHue",
        avatar_hue_ok,
        Some(Value::Null),
    )
    .unwrap_or(Value::Null);
    let avatar_color = rsa_keep(
        &mut repaired,
        agent,
        "avatarColor",
        optional_matches(agent, "avatarColor", is_avatar_color),
        None,
    );
    let chat_color = rsa_keep(
        &mut repaired,
        agent,
        "chatColor",
        optional_matches(agent, "chatColor", is_avatar_color),
        None,
    );
    let live_voice = rsa_keep(
        &mut repaired,
        agent,
        "liveVoice",
        optional_matches(agent, "liveVoice", is_codex_live_voice),
        None,
    );
    let spoken_voice = rsa_keep(
        &mut repaired,
        agent,
        "spokenVoice",
        optional_matches(agent, "spokenVoice", is_speech_voice),
        None,
    );
    let marketplace_present = agent.contains_key("marketplaceSource");
    let marketplace_ok = match agent.get("marketplaceSource") {
        None => true,
        Some(value) => marketplace_source_allows(value),
    };
    let marketplace_source = if marketplace_present {
        if marketplace_ok {
            normalize_marketplace_value(agent.get("marketplaceSource")).ok()
        } else {
            repaired.push("marketplaceSource".to_string());
            None
        }
    } else {
        None
    };
    let session_setting_resets = rsa_keep(
        &mut repaired,
        agent,
        "sessionSettingResets",
        optional_matches(
            agent,
            "sessionSettingResets",
            is_agent_session_setting_resets,
        ),
        None,
    );
    let session_setting_overrides = rsa_keep(
        &mut repaired,
        agent,
        "sessionSettingOverrides",
        optional_matches(
            agent,
            "sessionSettingOverrides",
            is_agent_session_setting_overrides,
        ),
        None,
    );
    let name = if matches!(agent.get("name"), Some(Value::String(_))) {
        agent.get("name").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("name".to_string());
        Value::String(title_from_id_text(&id_text))
    };
    let title = if matches!(agent.get("title"), Some(Value::String(_))) {
        agent.get("title").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("title".to_string());
        Value::String(String::new())
    };
    let description = if matches!(agent.get("description"), Some(Value::String(_))) {
        agent.get("description").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("description".to_string());
        Value::String(String::new())
    };
    let notifications = if is_boolean_value(agent.get("notifications")) {
        agent.get("notifications").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("notifications".to_string());
        Value::Bool(true)
    };
    let reasoning_effort = if is_reasoning_effort(agent.get("reasoningEffort")) {
        agent.get("reasoningEffort").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("reasoningEffort".to_string());
        Value::String("low".to_string())
    };
    let preview = if matches!(agent.get("preview"), Some(Value::String(_))) {
        agent.get("preview").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("preview".to_string());
        Value::String("No messages yet".to_string())
    };
    let updated_at = if matches!(
        agent.get("updatedAt"),
        Some(Value::String(_)) | Some(Value::Null)
    ) {
        agent.get("updatedAt").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("updatedAt".to_string());
        Value::Null
    };
    let avatar_seed = if is_avatar_seed(agent.get("avatarSeed")) {
        agent.get("avatarSeed").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("avatarSeed".to_string());
        Value::String(id_text.clone())
    };
    let avatar_url = match agent.get("avatarUrl") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    let mut next = Map::new();
    let insert_some = |target: &mut Map<String, Value>, key: &str, value: Option<Value>| {
        if let Some(value) = value {
            target.insert(key.to_string(), value);
        }
    };
    next.insert("id".to_string(), Value::String(id_text));
    next.insert("name".to_string(), name);
    next.insert("title".to_string(), title);
    next.insert("description".to_string(), description);
    next.insert("notifications".to_string(), notifications);
    next.insert("model".to_string(), model);
    next.insert("reasoningEffort".to_string(), reasoning_effort);
    next.insert(
        "threadId".to_string(),
        agent.get("threadId").cloned().unwrap_or(Value::Null),
    );
    next.insert(
        "workspacePath".to_string(),
        agent.get("workspacePath").cloned().unwrap_or(Value::Null),
    );
    next.insert("preview".to_string(), preview);
    next.insert("updatedAt".to_string(), updated_at);
    next.insert("avatarSeed".to_string(), avatar_seed);
    next.insert("avatarHue".to_string(), avatar_hue);
    insert_some(&mut next, "avatarColor", avatar_color);
    insert_some(&mut next, "chatColor", chat_color);
    insert_some(&mut next, "liveVoice", live_voice);
    insert_some(&mut next, "spokenVoice", spoken_voice);
    next.insert("avatarUrl".to_string(), avatar_url);
    insert_some(&mut next, "provider", provider);
    insert_some(&mut next, "access", access);
    let folders_non_empty = |value: &Option<Value>| {
        value
            .as_ref()
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    };
    if folders_non_empty(&additional_folders)
        && let Some(value) = additional_folders.clone()
    {
        next.insert("additionalFolders".to_string(), value);
    }
    if folders_non_empty(&excluded_folders)
        && let Some(value) = excluded_folders.clone()
    {
        next.insert("excludedFolders".to_string(), value);
    }
    insert_some(&mut next, "computerUse", computer_use);
    insert_some(&mut next, "allowAutomation", allow_automation);
    insert_some(&mut next, "allowNewChat", allow_new_chat);
    insert_some(&mut next, "quickAcknowledgement", quick_acknowledgement);
    insert_some(&mut next, "memory", memory);
    insert_some(&mut next, "ownBrowserSession", own_browser_session);
    insert_some(&mut next, "browserProfileId", browser_profile_id);
    insert_some(&mut next, "fastMode", fast_mode.clone());
    if ultrafast.as_ref() == Some(&Value::Bool(true))
        && fast_mode.as_ref() == Some(&Value::Bool(true))
    {
        next.insert("ultrafast".to_string(), Value::Bool(true));
    }
    insert_some(&mut next, "busyMessageMode", busy_message_mode);
    insert_some(&mut next, "taskLimit", task_limit);
    insert_some(&mut next, "providerAccountId", provider_account_id);
    insert_some(&mut next, "backupModels", backup_models);
    insert_some(&mut next, "usageLimitReturn", usage_limit_return);
    insert_some(&mut next, "pendingRuntime", pending_runtime);
    insert_some(&mut next, "pinnedAccountId", pinned_account_id);
    insert_some(&mut next, "hiddenAt", hidden_at);
    insert_some(
        &mut next,
        "sessionSettingOverrides",
        session_setting_overrides,
    );
    insert_some(&mut next, "sessionSettingResets", session_setting_resets);
    insert_some(&mut next, "marketplaceSource", marketplace_source);
    StoredRead::Read {
        agent: Value::Object(next),
        repaired,
    }
}

fn read_stored_agents_op(input: &Map<String, Value>) -> Result<Value, String> {
    let windows = flag(input, "w");
    let skip_unreadable = flag(input, "k");
    let now_iso = text_field(input, "t")?;
    let values = input
        .get("v")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let hidden_ok: Vec<bool> = input
        .get("h")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_bool() == Some(true))
                .collect()
        })
        .unwrap_or_default();
    let mut agents = Vec::new();
    let mut repairs = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let Some(record) = value.as_object() else {
            if skip_unreadable {
                continue;
            }
            return Ok(json!({ "s": "u", "u": "profile", "id": Value::Null }));
        };
        let hidden_at_ok = hidden_ok.get(index).copied().unwrap_or(false);
        match read_stored_agent_value(record, windows, hidden_at_ok, now_iso) {
            StoredRead::Unreadable { field, id } => {
                if skip_unreadable {
                    continue;
                }
                return Ok(json!({
                    "s": "u",
                    "u": field,
                    "id": id.map(Value::String).unwrap_or(Value::Null),
                }));
            }
            StoredRead::Read { agent, repaired } => {
                let Some(map) = agent.as_object() else {
                    return Ok(json!({ "s": "e", "m": "Native operation is unavailable." }));
                };
                let normalized = match normalize_stored_agent_value(map) {
                    Ok(value) => value,
                    Err(message) => return Ok(json!({ "s": "e", "m": message })),
                };
                if !repaired.is_empty() {
                    let id = map.get("id").and_then(Value::as_str).unwrap_or("");
                    repairs.push(Value::String(format!("{id}: {}", repaired.join(", "))));
                }
                agents.push(normalized);
            }
        }
    }
    Ok(json!({ "s": "ok", "a": agents, "r": repairs }))
}

fn commit_duplication_receipt_op(input: &Map<String, Value>) -> Result<Value, String> {
    let windows = flag(input, "w");
    let layout_valid = flag(input, "l");
    let hidden_at_ok = flag(input, "h");
    let Some(Value::Object(receipt)) = input.get("r") else {
        return Ok(json!({ "ok": false }));
    };
    let Some(Value::Object(result)) = receipt.get("result") else {
        return Ok(json!({ "ok": false }));
    };
    let Some(Value::Object(agent)) = result.get("agent") else {
        return Ok(json!({ "ok": false }));
    };
    if !layout_valid || !stored_agent_from_record(agent, windows, hidden_at_ok) {
        return Ok(json!({ "ok": false }));
    }
    let normalized = match normalize_stored_agent_value(agent) {
        Ok(value) => value,
        Err(_) => return Ok(json!({ "ok": false })),
    };
    Ok(json!({
        "ok": true,
        "a": normalized,
        "lay": result.get("layout").cloned().unwrap_or(Value::Null),
    }))
}

fn store_texts_op() -> Result<Value, String> {
    Ok(Value::Array(vec![
        Value::String("AgentStore.createAgent".to_string()),
        Value::String("AgentStore.duplicateAgent".to_string()),
        Value::String("AgentStore.commitAgentDuplication".to_string()),
        Value::String("AgentStore.updateAgent".to_string()),
        Value::String("AgentStore.setAvatar".to_string()),
        Value::String("AgentStore.deleteAgent".to_string()),
        Value::String("AgentStore.existing".to_string()),
        Value::String("AgentStore.getOrCreate".to_string()),
        Value::String("AgentStore.reconcileLegacyDirectories".to_string()),
        Value::String("AgentStore.reconcileWorkspaceDirectory".to_string()),
        Value::String("AgentStore.rebaseForeignWorkspace".to_string()),
        Value::String("AgentStore.reconcileAvatarDirectory".to_string()),
        Value::String("AgentStore.adoptLegacyAvatarFile".to_string()),
        Value::String("AgentStore.removeLegacyWorkspaceRoot".to_string()),
        Value::String("AgentStore.recoverPendingDuplications".to_string()),
        Value::String("AgentStore.readDuplicationMarker".to_string()),
        Value::String("AgentStore.ensureThreadId".to_string()),
        Value::String("AgentStore.bindProviderSessionAsync".to_string()),
        Value::String("AgentStore.updatePreview".to_string()),
        Value::String("AgentStore.clearPreview".to_string()),
        Value::String("AgentStore.readState".to_string()),
        Value::String("AgentStore.rewriteWorkspaceSymlinks".to_string()),
        Value::String("AgentStore.visitWorkspaceSymlinks".to_string()),
        Value::String("AgentStore.copiedInternalLinkTarget".to_string()),
        Value::String("AgentStore.copyFolderLinks".to_string()),
        Value::String("AgentStore.renameCopiedFolder".to_string()),
        Value::String("AgentStore.workspaceFingerprint".to_string()),
        Value::String("AgentStore.visitWorkspaceMetadata".to_string()),
        Value::String("AgentStore.fileFingerprint".to_string()),
        Value::String("AgentStore.directoryExists".to_string()),
        Value::String("AgentStore.fileExists".to_string()),
        Value::String("AgentStore.probeDirectory".to_string()),
        Value::String("readStoredAgents".to_string()),
        Value::String("commitDuplicationReceipt".to_string()),
        Value::String("storedState".to_string()),
        Value::String("reconcileWorkspaceStart".to_string()),
        Value::String("reconcileWorkspaceDecide".to_string()),
        Value::String("reconcileWorkspaceRenamed".to_string()),
        Value::String("rebasePlan".to_string()),
        Value::String("avatarReconcileStart".to_string()),
        Value::String("avatarFileName".to_string()),
        Value::String("avatarTarget".to_string()),
        Value::String("resolveAvatar".to_string()),
        Value::String("legacyRootPlan".to_string()),
        Value::String("deleteAgentPaths".to_string()),
        Value::String("agentIdBySpelling".to_string()),
        Value::String("recoverEntryList".to_string()),
        Value::String("recoverCleanup".to_string()),
        Value::String("text".to_string()),
        Value::String("validAgentId".to_string()),
        Value::String("titleFromId".to_string()),
        Value::String("avatarUrl".to_string()),
        Value::String("parseAvatarUrl".to_string()),
        Value::String("duplicationSignature".to_string()),
        Value::String("duplicationCommandId".to_string()),
        Value::String("createAgentInput".to_string()),
        Value::String("createRecord".to_string()),
        Value::String("updateAgent".to_string()),
        Value::String("duplicateFields".to_string()),
        Value::String("duplicationReceipt".to_string()),
        Value::String("saveReviewedProfile".to_string()),
        Value::String("sessionSettingOverrides".to_string()),
        Value::String("clearSessionSettingReset".to_string()),
        Value::String("readDuplicationMarker".to_string()),
        Value::String("restoreRoster".to_string()),
        Value::String("resetFastMode".to_string()),
        Value::String("Stored agent profile fields could not be read and were reset.".to_string()),
        Value::String("Could not move an agent workspace to its new directory.".to_string()),
        Value::String(
            "Could not create the workspace of an agent from another computer.".to_string(),
        ),
        Value::String(
            "An agent workspace path from another computer was changed to this computer."
                .to_string(),
        ),
        Value::String("Could not move an uploaded agent avatar to its new directory.".to_string()),
        Value::String("Could not read the legacy workspace root.".to_string()),
        Value::String(
            "Could not remove an unfinished copy under the legacy workspace root.".to_string(),
        ),
        Value::String("Could not remove the legacy workspace root.".to_string()),
        Value::String("Threads remain that no agent claims.".to_string()),
        Value::String("Agent profiles in the roster event log cannot be read.".to_string()),
        Value::String("Agents were restored to the roster from the event log.".to_string()),
        Value::String("Fast mode was turned off for Claude agents.".to_string()),
        Value::String(
            "Could not check an agent directory during startup reconciliation.".to_string(),
        ),
        Value::String("Invalid agent duplication operation id.".to_string()),
        Value::String("This agent duplication operation is already committed.".to_string()),
        Value::String("The agent duplication receipt is invalid.".to_string()),
        Value::String("This agent duplication marker is invalid.".to_string()),
        Value::String("Invalid hidden agent time.".to_string()),
        Value::String("Native operation is unavailable.".to_string()),
        Value::String("Invalid agent id.".to_string()),
        Value::String("agents.repaired".to_string()),
        Value::String("agent.created".to_string()),
        Value::String("agent.duplicated".to_string()),
        Value::String("agent.updated".to_string()),
        Value::String("agent.marketplace-source-updated".to_string()),
        Value::String("agent.avatar-removed".to_string()),
        Value::String("agent.avatar-updated".to_string()),
        Value::String("agent.workspace-relocated".to_string()),
        Value::String("thread.reclaimed".to_string()),
        Value::String("thread.created".to_string()),
        Value::String("agent.preview-updated".to_string()),
        Value::String("agents.replaced".to_string()),
        Value::String("agents.claude-fast-mode-reset".to_string()),
        Value::String("texts".to_string()),
        Value::String("AgentStore.initialize".to_string()),
        Value::String("error.agent.hostLimit".to_string()),
        Value::String("error.agent.changedWhileDuplicating".to_string()),
        Value::String("error.agent.duplicatedAgentGone".to_string()),
        Value::String("error.provider.sessionSettingInvalid".to_string()),
        Value::String("error.team.logoInvalid".to_string()),
        Value::String("error.agent.oldRoleField".to_string()),
        Value::String("error.agent.duplicateIds".to_string()),
        Value::String("error.agent.stateCorrupt".to_string()),
        Value::String("error.agent.unknown".to_string()),
        Value::String("error.agent.storedProfileUnreadable".to_string()),
        Value::String("error.agent.storedProfileUnreadableId".to_string()),
    ]))
}

fn thread_branch_events_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "a")?;
    let thread_id = text_field(input, "t")?;
    let source_thread = text_field(input, "st")?;
    let source_message = text_field(input, "sm")?;
    let messages = input
        .get("m")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let event_one = json!({
        "aggregateType": "agent-thread",
        "aggregateId": thread_id,
        "eventType": "agent-thread.branched",
        "payload": {
            "agentId": agent_id,
            "origin": "user",
            "sourceThreadId": source_thread,
            "sourceMessageId": source_message,
        },
    });
    let event_two = json!({
        "aggregateType": "thread",
        "aggregateId": thread_id,
        "eventType": "thread.branched",
        "payload": {
            "detail": {
                "sourceThreadId": source_thread,
                "sourceMessageId": source_message,
            },
            "snapshot": {
                "agentId": agent_id,
                "threadId": thread_id,
                "activeTurnId": Value::Null,
                "revision": 0,
                "messages": messages,
            },
            "recovery": { "turnProviderSessionIds": {} },
        },
    });
    Ok(Value::Array(vec![event_one, event_two]))
}

fn thread_branch_rows_op(input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "t")?;
    let h = input.get("h").cloned().unwrap_or(Value::Null);
    let messages = input
        .get("i")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut message_rows: Vec<Value> = Vec::new();
    let mut attachment_rows: Vec<Value> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let Some(record) = message.as_object() else {
            return Err(invalid());
        };
        let id = record.get("id").and_then(Value::as_str).unwrap_or("");
        let turn_id = match record.get("turnId") {
            None | Some(Value::Null) => Value::Null,
            Some(value) => value.clone(),
        };
        let author = record.get("author").cloned().unwrap_or(Value::Null);
        let status = record.get("status").cloned().unwrap_or(Value::Null);
        let item_type = match record.get("itemType") {
            None | Some(Value::Null) => Value::Null,
            Some(value) => value.clone(),
        };
        let created_at = record.get("createdAt").cloned().unwrap_or(Value::Null);
        let serialized = serde_json::to_string(message).map_err(|_| invalid())?;
        message_rows.push(json!([
            thread_id, id, turn_id, author, status, item_type, created_at, index, serialized, h,
        ]));
        let Some(Value::Array(attachments)) = record.get("attachments") else {
            continue;
        };
        for attachment in attachments {
            let Some(att) = attachment.as_object() else {
                continue;
            };
            let attachment_id = att.get("id").and_then(Value::as_str).unwrap_or("");
            let name = att.get("name").cloned().unwrap_or(Value::Null);
            let att_serialized = serde_json::to_string(attachment).map_err(|_| invalid())?;
            let row_id = format!("{thread_id}:{id}:{attachment_id}");
            let message_key = format!("{thread_id}:{id}");
            let created = record.get("createdAt").cloned().unwrap_or(Value::Null);
            attachment_rows.push(json!([
                row_id,
                message_key,
                name,
                att_serialized,
                created,
                h,
            ]));
        }
    }
    Ok(json!({ "m": message_rows, "a": attachment_rows }))
}

fn thread_create_events_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "a")?;
    let thread_id = text_field(input, "t")?;
    let origin = text_field(input, "o")?;
    Ok(Value::Array(vec![json!({
        "aggregateType": "agent-thread",
        "aggregateId": thread_id,
        "eventType": "agent-thread.created",
        "payload": { "agentId": agent_id, "origin": origin },
    })]))
}

fn thread_delete_events_op(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "a")?;
    let ids = input
        .get("ids")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let kind = text_field(input, "k")?;
    Ok(Value::Array(vec![json!({
        "aggregateType": "agent-threads",
        "aggregateId": agent_id,
        "eventType": format!("agent-thread.{kind}"),
        "payload": { "threadIds": ids },
    })]))
}

fn host_message_op(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = input.get("k").and_then(Value::as_i64).unwrap_or(0);
    let text = match kind {
        0 => format!(
            "{} does not exist yet. Write something to it first.",
            opt_text(input, "b").unwrap_or("")
        ),
        1 => format!(
            "A newer version of OpenBot made the shared tables file (schema {}; this version reads {}). Nothing was read or changed. Install the newer version of OpenBot to use the shared tables.",
            input.get("d").and_then(Value::as_i64).unwrap_or(0),
            input.get("m").and_then(Value::as_i64).unwrap_or(0)
        ),
        _ => "Shared data is unavailable in this build.".to_string(),
    };
    Ok(Value::String(text))
}

fn thread_sqls_op() -> Result<Value, String> {
    Ok(Value::Array(vec![Value::String("SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE legacy_task_id = ? OR (legacy_task_id IS NULL AND thread_id = ?)".to_string()), Value::String("SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE agent_id = ? AND routine_id = ?".to_string()), Value::String("SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE thread_id = ?".to_string()), Value::String("SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE agent_id = ?\n           ORDER BY archived_at IS NOT NULL, updated_at DESC, thread_id LIMIT ?".to_string()), Value::String("SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE agent_id = ? AND archived_at IS NOT NULL\n           AND (? IS NULL OR updated_at < ? OR (updated_at = ? AND thread_id > ?))\n           ORDER BY updated_at DESC, thread_id LIMIT ?".to_string()), Value::String("SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE agent_id = ? AND (? IS NULL OR updated_at >= ?)\n           AND (? IS NULL OR updated_at < ? OR (updated_at = ? AND thread_id > ?))\n           ORDER BY updated_at DESC, thread_id LIMIT ?".to_string()), Value::String("SELECT agent_id, thread_id FROM projection_agent_threads".to_string()), Value::String("SELECT agent_id, thread_id FROM projection_agent_threads\n           WHERE archived_at IS NULL ORDER BY updated_at DESC, thread_id".to_string()), Value::String("SELECT COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads\n           WHERE agent_id = ? AND archived_at IS NULL ORDER BY created_at, thread_id".to_string()), Value::String("SELECT 1 FROM projection_thread_messages\n           WHERE thread_id = ? AND message_id = ? AND author = 'assistant' AND status != 'streaming'\n             AND group_start IS NOT NULL".to_string()), Value::String("SELECT message.message_json FROM projection_thread_messages AS message\n           JOIN projection_thread_messages AS chosen ON chosen.thread_id = message.thread_id AND chosen.message_id = ?\n           WHERE message.thread_id = ?\n             AND (message.group_start, message.group_first, message.group_id)\n               <= (chosen.group_start, chosen.group_first, chosen.group_id)\n           ORDER BY message.ordinal, message.message_id".to_string()), Value::String("SELECT message_id FROM projection_thread_messages WHERE thread_id = ? ORDER BY group_start DESC, group_first DESC, group_id DESC, turn_rank DESC, created_at DESC, ordinal DESC, message_id DESC LIMIT 1".to_string()), Value::String("SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE agent_id = ?".to_string()), Value::String("SELECT COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads WHERE agent_id = ?".to_string()), Value::String("SELECT thread_id FROM projection_agent_threads WHERE agent_id = ?".to_string()), Value::String("SELECT title FROM projection_agent_threads WHERE agent_id = ?".to_string()), Value::String("INSERT INTO projection_threads VALUES (?, ?, ?, NULL, ?, ?, ?)".to_string()), Value::String("DELETE FROM projection_threads WHERE thread_id = ?".to_string()), Value::String("\n          INSERT INTO projection_thread_messages (\n            thread_id, message_id, turn_id, author, status, item_type, created_at,\n            ordinal, message_json, last_event_sequence\n          ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)\n        ".to_string()), Value::String("\n          INSERT INTO projection_attachments\n            (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)\n          VALUES (?, 'thread-message', ?, ?, '', ?, ?, ?)\n        ".to_string()), Value::String("INSERT INTO projection_agent_threads\n             (thread_id, agent_id, legacy_task_id, origin, title, title_source, outcome, error, created_at,\n              updated_at, archived_at, last_event_sequence, branch_source_thread_id, branch_source_message_id,\n              branch_through_message_id)\n           VALUES (?, ?, NULL, 'user', ?, 'auto', NULL, NULL, ?, ?, NULL, ?, ?, ?, ?)".to_string()), Value::String("INSERT INTO projection_agent_threads\n             (thread_id, agent_id, legacy_task_id, origin, title, title_source, outcome, error, created_at,\n              updated_at, archived_at, last_event_sequence, routine_id)\n           VALUES (?, ?, NULL, ?, ?, ?, NULL, NULL, ?, ?, NULL, ?, ?)".to_string()), Value::String("UPDATE projection_agent_threads SET title = ?, title_source = 'user', last_event_sequence = ?\n           WHERE thread_id = ?".to_string()), Value::String("UPDATE projection_agent_threads SET title = ?, last_event_sequence = ?\n           WHERE thread_id = ? AND title_source <> 'user'".to_string()), Value::String("UPDATE projection_agent_threads SET outcome = ?, updated_at = ? WHERE (legacy_task_id = ? OR (legacy_task_id IS NULL AND thread_id = ?))".to_string()), Value::String("UPDATE projection_agent_threads SET error = ? WHERE (legacy_task_id = ? OR (legacy_task_id IS NULL AND thread_id = ?))".to_string()), Value::String("UPDATE projection_agent_threads SET updated_at = ? WHERE (legacy_task_id = ? OR (legacy_task_id IS NULL AND thread_id = ?))".to_string()), Value::String("UPDATE projection_agent_threads SET archived_at = ?, updated_at = ? WHERE (legacy_task_id = ? OR (legacy_task_id IS NULL AND thread_id = ?)) AND archived_at IS NULL".to_string()), Value::String("UPDATE projection_agent_threads SET archived_at = NULL, updated_at = ? WHERE (legacy_task_id = ? OR (legacy_task_id IS NULL AND thread_id = ?))".to_string())]))
}

fn restore_roster_read_op(input: &Map<String, Value>) -> Result<Value, String> {
    let values = input
        .get("v")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut req = input.clone();
    req.insert("k".to_string(), Value::Bool(true));
    let out = read_stored_agents_op(&req)?;
    let status = out.get("s").and_then(Value::as_str).unwrap_or("");
    if status != "ok" {
        return Ok(out);
    }
    let agents = out
        .get("a")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let existing = optional_string_list(input, "ids");
    let restored: Vec<Value> = agents
        .iter()
        .filter(|agent| {
            let id = agent.get("id").and_then(Value::as_str).unwrap_or("");
            !existing.iter().any(|present| present.as_str() == id)
        })
        .cloned()
        .collect();
    let replayed = values.len() as f64;
    let readable = agents.len() as f64;
    let restored_count = restored.len() as f64;
    Ok(json!({
        "s": "ok",
        "a": restored,
        "d": (replayed - readable).max(0.0).round() as i64,
        "p": replayed > 0.0 && readable > 0.0 && restored_count > 0.0,
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "agentStoreLogic.texts" => store_texts_op()?,
        "agentStoreLogic.hostMessage" => host_message_op(input)?,
        "agentStoreLogic.threadSqls" => thread_sqls_op()?,
        "agentStoreLogic.readStoredAgents" => read_stored_agents_op(input)?,
        "agentStoreLogic.commitDuplicationReceipt" => commit_duplication_receipt_op(input)?,
        "agentStoreLogic.storedAgentValid" => stored_agent_valid_op(input)?,
        "agentStoreLogic.normalizeStoredAgent" => normalize_stored_agent_op(input)?,
        "agentStoreLogic.storedState" => stored_state_op(input)?,
        "agentStoreLogic.reconcileWorkspaceStart" => reconcile_workspace_start_op(input)?,
        "agentStoreLogic.reconcileWorkspaceDecide" => reconcile_workspace_decide_op(input)?,
        "agentStoreLogic.reconcileWorkspaceRenamed" => reconcile_workspace_renamed_op(input)?,
        "agentStoreLogic.rebasePlan" => rebase_plan_op(input)?,
        "agentStoreLogic.avatarReconcileStart" => avatar_reconcile_start_op(input)?,
        "agentStoreLogic.avatarFileName" => avatar_file_name_op(input)?,
        "agentStoreLogic.avatarTarget" => avatar_target_op(input)?,
        "agentStoreLogic.resolveAvatar" => resolve_avatar_op(input)?,
        "agentStoreLogic.legacyRootPlan" => legacy_root_plan_op(input)?,
        "agentStoreLogic.deleteAgentPaths" => delete_agent_paths_op(input)?,
        "agentStoreLogic.agentIdBySpelling" => agent_id_by_spelling_op(input)?,
        "agentStoreLogic.unclaimedLegacyId" => unclaimed_legacy_id_op(input)?,
        "agentStoreLogic.recoverEntryList" => recover_entry_list_op(input)?,
        "agentStoreLogic.recoverCleanup" => recover_cleanup_op(input)?,
        "agentStoreLogic.unclaimedThreadsPlan" => unclaimed_threads_plan_op(input)?,
        "agentStoreLogic.text" => text_op(input)?,
        "agentStoreLogic.validAgentId" => valid_agent_id_op(input)?,
        "agentStoreLogic.titleFromId" => title_from_id_op(input)?,
        "agentStoreLogic.avatarUrl" => avatar_url_op(input)?,
        "agentStoreLogic.parseAvatarUrl" => parse_avatar_url_op(input)?,
        "agentStoreLogic.duplicationSignature" => duplication_signature_op(input)?,
        "agentStoreLogic.duplicationCommandId" => duplication_command_id_op(input)?,
        "agentStoreLogic.createAgentInput" => create_agent_input_op(input)?,
        "agentStoreLogic.createRecord" => create_record_value(input)?,
        "agentStoreLogic.updateAgent" => update_agent_op(input)?,
        "agentStoreLogic.duplicateFields" => duplicate_fields_op(input)?,
        "agentStoreLogic.duplicationReceipt" => duplication_receipt_op(input)?,
        "agentStoreLogic.saveReviewedProfile" => save_reviewed_profile_op(input)?,
        "agentStoreLogic.sessionSettingOverrides" => session_setting_overrides_op(input)?,
        "agentStoreLogic.clearSessionSettingReset" => clear_session_setting_reset_op(input)?,
        "agentStoreLogic.readDuplicationMarker" => read_duplication_marker_op(input)?,
        "agentStoreLogic.restoreRoster" => restore_roster_op(input)?,
        "agentStoreLogic.restoreRosterRead" => restore_roster_read_op(input)?,
        "agentStoreLogic.resetFastMode" => reset_fast_mode_op(input)?,
        "agentStoreLogic.tableStatement" => table_statement_op(input)?,
        "agentStoreLogic.tableRowMap" => table_row_map_op(input)?,
        "agentStoreLogic.tableFailure" => table_failure_op(input)?,
        "agentStoreLogic.tableProvision" => table_provision_op(input)?,
        "agentStoreLogic.tss" => table_send_statement_op(input)?,
        "agentStoreLogic.tfs" => table_flow_start_op(input)?,
        "agentStoreLogic.tfn" => table_flow_next_op(input)?,
        "agentStoreLogic.authorize" => authorize_op(input)?,
        "agentStoreLogic.sv" => schema_version_decision_op(input)?,
        "agentStoreLogic.evictOldest" => evict_oldest_op(input)?,
        "agentStoreLogic.cpk" => close_path_keys_op(input)?,
        "agentStoreLogic.cellValue" => cell_value_op(input)?,
        "agentStoreLogic.writeResult" => write_result_op(input)?,
        "agentStoreLogic.rf" => redact_failure_op(input)?,
        "agentStoreLogic.df" => database_failure_op(input)?,
        "agentStoreLogic.rcl" => reopen_chmod_list_op(input)?,
        "agentStoreLogic.thread" => thread_row_op(input)?,
        "agentStoreLogic.threadDeleteProceed" => thread_delete_proceed_op(input)?,
        "agentStoreLogic.tbe" => thread_branch_events_op(input)?,
        "agentStoreLogic.threadBranchRows" => thread_branch_rows_op(input)?,
        "agentStoreLogic.tce" => thread_create_events_op(input)?,
        "agentStoreLogic.tde" => thread_delete_events_op(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
