use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn js_trim_end(text: &str) -> &str {
    text.trim_end_matches(is_js_whitespace)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| "invalidRequest".to_string())
}

fn string_field(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn text_value(record: &Map<String, Value>, required: bool) -> Result<Value, String> {
    let value = string_field(record, "value")?;
    let limit = record
        .get("limit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let trimmed = js_trim(&value);
    let mut out = Map::new();
    if required && trimmed.is_empty() {
        out.insert("kind".to_string(), Value::String("required".to_string()));
    } else if trimmed.encode_utf16().count() as u64 > limit {
        out.insert("kind".to_string(), Value::String("tooLong".to_string()));
    } else {
        out.insert("kind".to_string(), Value::String("ok".to_string()));
        out.insert("text".to_string(), Value::String(trimmed.to_string()));
    }
    Ok(Value::Object(out))
}

fn duplicate_name_value(record: &Map<String, Value>) -> Result<Value, String> {
    let source = string_field(record, "sourceName")?;
    let existing_names = string_list(record, "existingNames")?;
    let name_limit = record
        .get("nameLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let host_limit = record
        .get("hostLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let trimmed_source = js_trim(&source);
    let base = {
        let lowered = trimmed_source.to_lowercase();
        let mut found: Option<usize> = None;
        let bytes = lowered.as_bytes();
        let mut index = 0usize;
        while index + 5 < bytes.len() || index + 5 == bytes.len() {
            if &bytes[index..index + 5] == b" copy" {
                let rest = &lowered[index + 5..];
                let valid_rest = rest.is_empty()
                    || (rest.starts_with(' ')
                        && !rest[1..].is_empty()
                        && rest[1..].bytes().all(|byte| byte.is_ascii_digit()));
                if valid_rest {
                    found = Some(index);
                }
            }
            if index + 1 >= bytes.len() {
                break;
            }
            index += 1;
            if index + 5 > bytes.len() {
                break;
            }
        }
        let raw_base = match found {
            Some(position) => &trimmed_source[..position],
            None => trimmed_source,
        };
        let base_trimmed = js_trim(raw_base);
        if base_trimmed.is_empty() {
            trimmed_source.to_string()
        } else {
            base_trimmed.to_string()
        }
    };
    let existing: Vec<String> = existing_names.iter().map(|name| name.to_lowercase()).collect();
    let mut out = Map::new();
    for index in 1..=(host_limit + 1) {
        let suffix = if index == 1 {
            " copy".to_string()
        } else {
            format!(" copy {}", index)
        };
        let keep = usize::try_from(name_limit)
            .map_err(|_| "invalidRequest".to_string())?
            .saturating_sub(utf16_len(&suffix))
            .max(1);
        let sliced = slice_utf16(&base, keep)?;
        let candidate = format!("{}{}", js_trim_end(&sliced), suffix);
        if !existing.contains(&candidate.to_lowercase()) {
            out.insert("kind".to_string(), Value::String("ok".to_string()));
            out.insert("name".to_string(), Value::String(candidate));
            return Ok(Value::Object(out));
        }
    }
    out.insert("kind".to_string(), Value::String("failed".to_string()));
    Ok(Value::Object(out))
}

fn signature_value(record: &Map<String, Value>) -> Result<Value, String> {
    let agent = record
        .get("agent")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut copied = agent.clone();
    for key in ["preview", "updatedAt", "threadId"] {
        copied.shift_remove(key);
    }
    let mut out = Map::new();
    out.insert(
        "signature".to_string(),
        Value::String(serde_json::to_string(&Value::Object(copied)).map_err(|_| "invalidRequest".to_string())?),
    );
    Ok(Value::Object(out))
}

fn basename_of(id: &str, windows: bool) -> String {
    let trimmed = id.trim_end_matches(|ch| ch == '/' || (windows && ch == '\\'));
    let last = trimmed
        .rsplit(|ch| ch == '/' || (windows && ch == '\\'))
        .next()
        .unwrap_or("");
    last.to_string()
}

fn valid_agent_id_value(record: &Map<String, Value>) -> Result<Value, String> {
    let id = string_field(record, "id")?;
    let windows = record
        .get("windows")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let bytes = id.as_bytes();
    let pattern_ok = !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit());
    let rest_ok = bytes
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-');
    let valid = pattern_ok && rest_ok && basename_of(&id, windows) == id;
    let mut out = Map::new();
    out.insert("valid".to_string(), Value::Bool(valid));
    Ok(Value::Object(out))
}

fn application_workspace_value(record: &Map<String, Value>) -> Result<Value, String> {
    let workspace = string_field(record, "workspacePath")?;
    let agent_id = string_field(record, "agentId")?;
    let legacy_id = string_field(record, "legacyAgentId")?;
    let parts: Vec<&str> = workspace.split(['/', '\\']).collect();
    let name = parts.last().copied().unwrap_or("");
    let folder = if parts.len() >= 2 {
        parts[parts.len() - 2]
    } else {
        ""
    };
    let result = if folder == "Agents" {
        name == agent_id
    } else {
        folder == "Bots" && (name == agent_id || name == legacy_id)
    };
    let mut out = Map::new();
    out.insert("result".to_string(), Value::Bool(result));
    Ok(Value::Object(out))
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

fn title_from_id_value(record: &Map<String, Value>) -> Result<Value, String> {
    let id = string_field(record, "id")?;
    let mut out = Map::new();
    out.insert("title".to_string(), Value::String(title_from_id_text(&id)));
    Ok(Value::Object(out))
}

fn percent_encode_component(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        let ch = byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')') {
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

fn avatar_url_value(record: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = string_field(record, "agentId")?;
    let version = string_field(record, "version")?;
    let mime_type = string_field(record, "mimeType")?;
    let url = format!(
        "openbot-avatar://agent/{}?v={}&type={}",
        percent_encode_component(&agent_id),
        form_encode(&version),
        form_encode(&mime_type)
    );
    let mut out = Map::new();
    out.insert("url".to_string(), Value::String(url));
    Ok(Value::Object(out))
}

fn percent_decode(text: &str, plus_as_space: bool) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = text
                    .get(index + 1..index + 3)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let value = u8::from_str_radix(hex, 16).map_err(|_| "invalidRequest".to_string())?;
                out.push(value);
                index += 3;
            }
            b'+' if plus_as_space => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "invalidRequest".to_string())
}

fn parse_avatar_candidate(value: &str) -> Option<(String, String, String)> {
    let separator = value.find("://")?;
    let scheme = &value[..separator];
    if !scheme.eq_ignore_ascii_case("openbot-avatar") {
        return None;
    }
    let rest = &value[separator + 3..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..host_end];
    if !host.eq_ignore_ascii_case("agent") {
        return None;
    }
    let after_host = &rest[host_end..];
    let path_end = after_host.find(['?', '#']).unwrap_or(after_host.len());
    let path = &after_host[..path_end];
    let first_segment = path.split('/').find(|segment| !segment.is_empty()).unwrap_or("");
    let agent_id = percent_decode(first_segment, false).ok()?;
    let query = if path_end < after_host.len() && after_host.as_bytes()[path_end] == b'?' {
        let query_start = path_end + 1;
        let query_end = after_host[query_start..]
            .find('#')
            .map(|offset| query_start + offset)
            .unwrap_or(after_host.len());
        &after_host[query_start..query_end]
    } else {
        ""
    };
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
        let Ok(key) = percent_decode(raw_key, true) else {
            continue;
        };
        let Ok(decoded_value) = percent_decode(raw_value, true) else {
            continue;
        };
        if key == "v" && !seen_version {
            version = decoded_value;
            seen_version = true;
        } else if key == "type" && !seen_type {
            mime_type = decoded_value;
            seen_type = true;
        }
    }
    Some((agent_id, version, mime_type))
}

fn parse_avatar_url_value(record: &Map<String, Value>) -> Result<Value, String> {
    let value = string_field(record, "value")?;
    let candidate = match parse_avatar_candidate(&value) {
        Some((agent_id, version, mime_type)) => {
            let mut map = Map::new();
            map.insert("agentId".to_string(), Value::String(agent_id));
            map.insert("version".to_string(), Value::String(version));
            map.insert("mimeType".to_string(), Value::String(mime_type));
            Value::Object(map)
        }
        None => Value::Null,
    };
    let mut out = Map::new();
    out.insert("candidate".to_string(), candidate);
    Ok(Value::Object(out))
}

fn bool_value(result: bool) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), Value::Bool(result));
    Ok(Value::Object(out))
}

fn flag_of(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn stored_agent_base_op(record: &Map<String, Value>) -> Result<Value, String> {
    let fields = [
        "isRecord",
        "idString",
        "validId",
        "nameString",
        "titleString",
        "descriptionString",
        "notificationsBool",
        "modelValid",
        "effortValid",
        "threadIdStringOrNull",
        "workspacePathString",
        "previewString",
        "updatedAtStringOrNull",
    ];
    bool_value(fields.iter().all(|key| flag_of(record, key)))
}

fn stored_agent_op(record: &Map<String, Value>) -> Result<Value, String> {
    let fields = [
        "base",
        "provider",
        "sessionSettingOverrides",
        "sessionSettingResets",
        "access",
        "additionalFolders",
        "excludedFolders",
        "computerUse",
        "allowAutomation",
        "allowNewChat",
        "quickAcknowledgement",
        "memory",
        "ownBrowserSession",
        "browserProfileId",
        "fastMode",
        "ultrafast",
        "busyMessageMode",
        "taskLimit",
        "providerAccountId",
        "backupModels",
        "usageLimitReturn",
        "pendingRuntime",
        "pinnedAccountId",
        "hiddenAt",
        "avatarSeed",
        "avatarHue",
        "avatarColor",
        "chatColor",
        "liveVoice",
        "spokenVoice",
        "marketplaceSource",
    ];
    bool_value(fields.iter().all(|key| flag_of(record, key)))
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
            || matches!(*byte, b'.' | b'_' | b':' | b'/' | b'[' | b']' | b',' | b'=' | b'-')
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

fn is_agent_session_setting_overrides(value: Option<&Value>) -> bool {
    let Some(Value::Object(map)) = value else {
        return false;
    };
    if map.len() > 32 {
        return false;
    }
    for (identity, values) in map {
        let identity_length = utf16_len(identity);
        if identity_length == 0 || identity_length > 160 {
            return false;
        }
        let Value::Object(inner) = values else {
            return false;
        };
        if inner.len() > 64 {
            return false;
        }
        for (key, entry) in inner {
            let key_length = utf16_len(key);
            let entry_ok = match entry {
                Value::Bool(_) => true,
                Value::String(text) => utf16_len(text) <= 4096,
                _ => false,
            };
            if key_length == 0 || key_length > 256 || !entry_ok {
                return false;
            }
        }
    }
    true
}

fn is_agent_session_setting_resets(value: Option<&Value>) -> bool {
    let Some(Value::Array(items)) = value else {
        return false;
    };
    items.len() <= 32
        && items.iter().all(|item| match item {
            Value::String(text) => {
                let length = utf16_len(text);
                length > 0 && length <= 160
            }
            _ => false,
        })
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

fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')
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
    [0.0, 30.0, 55.0, 100.0, 150.0, 185.0, 215.0, 245.0, 280.0, 320.0].contains(&value)
}

fn is_avatar_seed(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    bytes.iter().all(|byte| {
        matches!(*byte, b'a'..=b'z' | b'0'..=b'9' | b':' | b'-')
    })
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
    items.len() <= 8 && items.iter().all(|item| is_agent_backup_model_choice(Some(item)))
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

fn marketplace_source_op(record: &Map<String, Value>) -> Result<Value, String> {
    let Some(value) = record.get("value") else {
        return bool_value(true);
    };
    bool_value(marketplace_source_allows(value))
}

fn normalize_marketplace_fields(value: Option<&Value>) -> Map<String, Value> {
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
    let skill_ids = if skill_ids_valid {
        record
            .and_then(|map| map.get("skillIds"))
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()))
    } else {
        Value::Array(Vec::new())
    };
    let routine_ids = if routine_ids_valid {
        record
            .and_then(|map| map.get("routineIds"))
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()))
    } else {
        Value::Array(Vec::new())
    };
    let mut out = Map::new();
    out.insert("isRecord".to_string(), Value::Bool(is_record));
    out.insert(
        "listingId".to_string(),
        listing_id.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert(
        "versionId".to_string(),
        version_id.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert("version".to_string(), version.unwrap_or(Value::Null));
    out.insert("skillIdsValid".to_string(), Value::Bool(skill_ids_valid));
    out.insert("routineIdsValid".to_string(), Value::Bool(routine_ids_valid));
    out.insert("skillIds".to_string(), skill_ids);
    out.insert("routineIds".to_string(), routine_ids);
    out
}

fn normalize_marketplace_value(value: Option<&Value>) -> Result<Value, String> {
    let fields = normalize_marketplace_fields(value);
    let envelope = ag_op_normalize_marketplace(&Value::Object(fields))?;
    Ok(envelope.get("value").cloned().unwrap_or(Value::Null))
}

fn valid_agent_id_str(id: &str, windows: bool) -> bool {
    let bytes = id.as_bytes();
    let pattern_ok = !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit());
    let rest_ok = bytes
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-');
    pattern_ok && rest_ok && basename_of(id, windows) == id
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

fn stored_agent_base_from_record(record: &Map<String, Value>, windows: bool) -> bool {
    let id_string = matches!(record.get("id"), Some(Value::String(_)));
    let valid_id = record
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| valid_agent_id_str(id, windows));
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
                "black" | "brown" | "red" | "orange" | "yellow" | "green" | "cyan" | "blue" | "violet" | "magenta" | "gray"
            )
    )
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
            _ => byte.is_ascii_hexdigit(),
        };
        if !ok {
            return false;
        }
    }
    true
}

fn parse_avatar_url_for(
    value: &str,
    expected_agent_id: Option<&str>,
) -> Result<Option<(String, String)>, String> {
    for character in value.chars() {
        if (character as u32) <= 0x20 {
            return Err("invalidRequest".to_string());
        }
    }
    if let Some(authority_start) = value.find("://") {
        let authority_rest = &value[authority_start + 3..];
        let authority_end = authority_rest.find('/');
        let authority = match authority_end {
            Some(offset) => &authority_rest[..offset],
            None => authority_rest,
        };
        if authority.contains('@') {
            return Err("invalidRequest".to_string());
        }
    }
    let Some((agent_id, version, mime_type)) = parse_avatar_candidate(value) else {
        return Ok(None);
    };
    if expected_agent_id != Some(agent_id.as_str()) {
        return Ok(None);
    }
    if !is_uuid_v4_text(&version) {
        return Ok(None);
    }
    if !matches!(mime_type.as_str(), "image/png" | "image/jpeg" | "image/webp") {
        return Ok(None);
    }
    Ok(Some((version, mime_type)))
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

fn provider_for_legacy_model(model: &str) -> &'static str {
    if model.starts_with("claude-") {
        "claude"
    } else if model.starts_with("grok-") {
        "grok"
    } else {
        "codex"
    }
}

fn stored_agent_base_value_op(record: &Map<String, Value>) -> Result<Value, String> {
    let windows = record
        .get("windows")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let result = match record.get("value") {
        Some(Value::Object(map)) => stored_agent_base_from_record(map, windows),
        _ => false,
    };
    bool_value(result)
}

fn stored_agent_value_op(record: &Map<String, Value>) -> Result<Value, String> {
    let windows = record
        .get("windows")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let hidden_at_ok = record
        .get("hiddenAtOk")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let result = match record.get("value") {
        Some(Value::Object(map)) => stored_agent_from_record(map, windows, hidden_at_ok),
        _ => false,
    };
    bool_value(result)
}

fn stored_legacy_value_op(record: &Map<String, Value>) -> Result<Value, String> {
    let windows = record
        .get("windows")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let result = match record.get("value") {
        Some(Value::Object(map)) => {
            stored_agent_base_from_record(map, windows)
                && is_legacy_avatar_shape(map.get("avatarShape"))
                && is_legacy_avatar_color(map.get("avatarColor"))
        }
        _ => false,
    };
    bool_value(result)
}

fn read_stored_agent_value_op(record: &Map<String, Value>) -> Result<Value, String> {
    let windows = record
        .get("windows")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let hidden_at_ok = record
        .get("hiddenAtOk")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let Some(Value::Object(agent)) = record.get("value") else {
        return rsa_unreadable("profile", None);
    };
    let now_iso = string_field(record, "nowIso")?;
    let mut flags = Map::new();
    flags.insert("value".to_string(), Value::Object(agent.clone()));
    let valid_id = agent
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| valid_agent_id_str(id, windows));
    flags.insert("validId".to_string(), Value::Bool(valid_id));
    let provider_ok = match agent.get("provider") {
        None => true,
        Some(value) => is_agent_provider(Some(value)),
    };
    flags.insert("providerOk".to_string(), Value::Bool(provider_ok));
    flags.insert(
        "modelOk".to_string(),
        Value::Bool(is_agent_model(agent.get("model"))),
    );
    let access_ok = match agent.get("access") {
        None => true,
        Some(value) => is_agent_access(Some(value)),
    };
    flags.insert("accessOk".to_string(), Value::Bool(access_ok));
    let additional_ok = match agent.get("additionalFolders") {
        None => true,
        Some(value) => is_agent_additional_folders(Some(value)),
    };
    flags.insert(
        "additionalFoldersOk".to_string(),
        Value::Bool(additional_ok),
    );
    if !additional_ok {
        flags.insert(
            "additionalFoldersValue".to_string(),
            readable_folders_value(agent.get("additionalFolders")),
        );
    }
    let excluded_ok = match agent.get("excludedFolders") {
        None => true,
        Some(value) => is_agent_additional_folders(Some(value)),
    };
    flags.insert("excludedFoldersOk".to_string(), Value::Bool(excluded_ok));
    if !excluded_ok {
        flags.insert(
            "excludedFoldersValue".to_string(),
            readable_folders_value(agent.get("excludedFolders")),
        );
    }
    let optional_boolean = |key: &str| match agent.get(key) {
        None => true,
        Some(value) => is_boolean_value(Some(value)),
    };
    for key in [
        "computerUse",
        "allowAutomation",
        "allowNewChat",
        "quickAcknowledgement",
    ] {
        flags.insert(format!("{key}Ok"), Value::Bool(optional_boolean(key)));
    }
    let memory_ok = match agent.get("memory") {
        None => true,
        Some(value) => matches!(value, Value::Bool(false)),
    };
    flags.insert("memoryOk".to_string(), Value::Bool(memory_ok));
    for key in ["ownBrowserSession", "fastMode", "ultrafast"] {
        flags.insert(format!("{key}Ok"), Value::Bool(optional_boolean(key)));
    }
    let optional_predicate = |key: &str, check: fn(Option<&Value>) -> bool| match agent.get(key) {
        None => true,
        Some(value) => check(Some(value)),
    };
    flags.insert(
        "browserProfileIdOk".to_string(),
        Value::Bool(optional_predicate("browserProfileId", is_browser_profile_id)),
    );
    flags.insert(
        "busyMessageModeOk".to_string(),
        Value::Bool(optional_predicate("busyMessageMode", is_busy_message_mode)),
    );
    flags.insert(
        "taskLimitOk".to_string(),
        Value::Bool(optional_predicate("taskLimit", is_agent_task_limit)),
    );
    flags.insert(
        "providerAccountIdOk".to_string(),
        Value::Bool(optional_predicate("providerAccountId", is_provider_account_id)),
    );
    flags.insert(
        "backupModelsOk".to_string(),
        Value::Bool(optional_predicate("backupModels", is_agent_backup_models)),
    );
    flags.insert(
        "usageLimitReturnOk".to_string(),
        Value::Bool(optional_predicate("usageLimitReturn", is_agent_usage_limit_return)),
    );
    flags.insert(
        "pendingRuntimeOk".to_string(),
        Value::Bool(optional_predicate("pendingRuntime", is_agent_pending_runtime)),
    );
    flags.insert(
        "pinnedAccountIdOk".to_string(),
        Value::Bool(optional_predicate("pinnedAccountId", is_provider_account_id)),
    );
    flags.insert("hiddenAtOk".to_string(), Value::Bool(hidden_at_ok));
    let avatar_hue_ok = matches!(agent.get("avatarHue"), Some(Value::Null))
        || is_avatar_hue(agent.get("avatarHue"));
    flags.insert("avatarHueOk".to_string(), Value::Bool(avatar_hue_ok));
    flags.insert(
        "avatarColorOk".to_string(),
        Value::Bool(optional_predicate("avatarColor", is_avatar_color)),
    );
    flags.insert(
        "chatColorOk".to_string(),
        Value::Bool(optional_predicate("chatColor", is_avatar_color)),
    );
    flags.insert(
        "liveVoiceOk".to_string(),
        Value::Bool(optional_predicate("liveVoice", is_codex_live_voice)),
    );
    flags.insert(
        "spokenVoiceOk".to_string(),
        Value::Bool(optional_predicate("spokenVoice", is_speech_voice)),
    );
    let marketplace_present = agent.contains_key("marketplaceSource");
    let marketplace_ok = match agent.get("marketplaceSource") {
        None => true,
        Some(value) => marketplace_source_allows(value),
    };
    flags.insert(
        "marketplacePresent".to_string(),
        Value::Bool(marketplace_present),
    );
    flags.insert("marketplaceOk".to_string(), Value::Bool(marketplace_ok));
    if marketplace_present && marketplace_ok {
        flags.insert(
            "marketplaceValue".to_string(),
            normalize_marketplace_value(agent.get("marketplaceSource"))?,
        );
    }
    flags.insert(
        "sessionSettingResetsOk".to_string(),
        Value::Bool(optional_predicate(
            "sessionSettingResets",
            is_agent_session_setting_resets,
        )),
    );
    flags.insert(
        "sessionSettingOverridesOk".to_string(),
        Value::Bool(optional_predicate(
            "sessionSettingOverrides",
            is_agent_session_setting_overrides,
        )),
    );
    flags.insert(
        "nameOk".to_string(),
        Value::Bool(matches!(agent.get("name"), Some(Value::String(_)))),
    );
    flags.insert(
        "titleOk".to_string(),
        Value::Bool(matches!(agent.get("title"), Some(Value::String(_)))),
    );
    flags.insert(
        "descriptionOk".to_string(),
        Value::Bool(matches!(agent.get("description"), Some(Value::String(_)))),
    );
    flags.insert(
        "notificationsOk".to_string(),
        Value::Bool(is_boolean_value(agent.get("notifications"))),
    );
    flags.insert(
        "reasoningOk".to_string(),
        Value::Bool(is_reasoning_effort(agent.get("reasoningEffort"))),
    );
    flags.insert(
        "previewOk".to_string(),
        Value::Bool(matches!(agent.get("preview"), Some(Value::String(_)))),
    );
    flags.insert(
        "updatedAtOk".to_string(),
        Value::Bool(matches!(
            agent.get("updatedAt"),
            Some(Value::String(_)) | Some(Value::Null)
        )),
    );
    flags.insert(
        "avatarSeedOk".to_string(),
        Value::Bool(is_avatar_seed(agent.get("avatarSeed"))),
    );
    let default_model = match agent.get("provider") {
        Some(Value::String(provider)) if is_agent_provider(Some(&Value::String(provider.clone()))) => {
            default_provider_model(provider)
        }
        _ => "gpt-6-luna",
    };
    flags.insert(
        "defaultModel".to_string(),
        Value::String(default_model.to_string()),
    );
    flags.insert("defaultAccess".to_string(), Value::String("full".to_string()));
    flags.insert(
        "defaultReasoningEffort".to_string(),
        Value::String("low".to_string()),
    );
    flags.insert(
        "newAgentPreview".to_string(),
        Value::String("No messages yet".to_string()),
    );
    let title_fallback = match agent.get("id") {
        Some(Value::String(id)) => title_from_id_text(id),
        _ => String::new(),
    };
    flags.insert(
        "titleFallback".to_string(),
        Value::String(title_fallback),
    );
    flags.insert("nowIso".to_string(), Value::String(now_iso));
    read_stored_agent_op(&flags)
}

fn normalize_stored_agent_value_op(record: &Map<String, Value>) -> Result<Value, String> {
    let Some(Value::Object(agent)) = record.get("value") else {
        return Err("invalidRequest".to_string());
    };
    let provider = match agent.get("provider") {
        None | Some(Value::Null) => Value::String(
            provider_for_legacy_model(agent.get("model").and_then(Value::as_str).unwrap_or(""))
                .to_string(),
        ),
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
            Err(_) => {
                let mut error = Map::new();
                error.insert(
                    "value".to_string(),
                    Value::String("error:Native operation is unavailable.".to_string()),
                );
                return Ok(Value::Object(error));
            }
        }
    }
    let marketplace_present = agent.contains_key("marketplaceSource");
    let marketplace_normalized = if marketplace_present {
        let normalized = normalize_marketplace_value(agent.get("marketplaceSource"))?;
        if let Value::String(text) = &normalized
            && text.starts_with("error:")
        {
            let mut error = Map::new();
            error.insert("value".to_string(), normalized);
            return Ok(Value::Object(error));
        }
        normalized
    } else {
        Value::Null
    };
    let mut request = Map::new();
    request.insert("agent".to_string(), Value::Object(agent.clone()));
    request.insert("provider".to_string(), provider);
    request.insert("access".to_string(), access);
    request.insert("computerUse".to_string(), Value::Bool(computer_use));
    request.insert("avatarValid".to_string(), Value::Bool(avatar_valid));
    request.insert(
        "marketplacePresent".to_string(),
        Value::Bool(marketplace_present),
    );
    request.insert(
        "marketplaceNormalized".to_string(),
        marketplace_normalized,
    );
    normalize_stored_agent_op(&request)
}

fn normalize_marketplace_source_value_op(record: &Map<String, Value>) -> Result<Value, String> {
    let normalized = normalize_marketplace_value(record.get("value"))?;
    let mut out = Map::new();
    out.insert("value".to_string(), normalized);
    Ok(Value::Object(out))
}

fn parse_avatar_url_for_op(record: &Map<String, Value>) -> Result<Value, String> {
    let value = string_field(record, "value")?;
    let expected = string_field(record, "expectedAgentId")?;
    let text = match parse_avatar_url_for(&value, Some(&expected))? {
        Some((version, mime_type)) => {
            let mut candidate = Map::new();
            candidate.insert("version".to_string(), Value::String(version));
            candidate.insert("mimeType".to_string(), Value::String(mime_type));
            Value::Object(candidate).to_string()
        }
        None => "null".to_string(),
    };
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(out))
}

fn apply_avatar_color_op(record: &Map<String, Value>) -> Result<Value, String> {
    let has_color = flag_of(record, "hasColor");
    let color = record.get("color").and_then(Value::as_str).map(|text| text.to_string());
    let hue = record.get("hue").cloned().unwrap_or(Value::Null);
    let nearest = record.get("nearestHue").cloned().unwrap_or(Value::Null);
    let delete_color = flag_of(record, "deleteColor");
    let value = if has_color {
        serde_json::json!({
            "setColor": true,
            "color": color,
            "hue": nearest,
            "deleteColor": false,
        })
    } else {
        serde_json::json!({
            "setColor": false,
            "color": Value::Null,
            "hue": hue,
            "deleteColor": delete_color,
        })
    };
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(out))
}

fn migrate_legacy_agent_op(record: &Map<String, Value>) -> Result<Value, String> {
    let empty = Map::new();
    let agent = record.get("agent").and_then(Value::as_object).unwrap_or(&empty);
    let pick = |key: &str| agent.get(key).cloned().unwrap_or(Value::Null);
    let migrated = serde_json::json!({
        "id": pick("id"),
        "name": pick("name"),
        "title": pick("title"),
        "description": pick("description"),
        "notifications": pick("notifications"),
        "provider": record.get("provider").cloned().unwrap_or(Value::Null),
        "model": pick("model"),
        "reasoningEffort": pick("reasoningEffort"),
        "access": record.get("defaultAccess").cloned().unwrap_or(Value::Null),
        "computerUse": true,
        "threadId": pick("threadId"),
        "workspacePath": pick("workspacePath"),
        "preview": pick("preview"),
        "updatedAt": pick("updatedAt"),
        "avatarSeed": pick("id"),
        "avatarHue": Value::Null,
        "avatarUrl": Value::Null,
    });
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(migrated.to_string()));
    Ok(Value::Object(out))
}

fn normalize_stored_agent_op(record: &Map<String, Value>) -> Result<Value, String> {
    let mut agent = record
        .get("agent")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    agent.insert("provider".to_string(), record.get("provider").cloned().unwrap_or(Value::Null));
    agent.insert("access".to_string(), record.get("access").cloned().unwrap_or(Value::Null));
    agent.insert("computerUse".to_string(), Value::Bool(flag_of(record, "computerUse")));
    let avatar_url = if flag_of(record, "avatarValid") {
        agent.get("avatarUrl").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    agent.insert("avatarUrl".to_string(), avatar_url);
    if flag_of(record, "marketplacePresent") {
        agent.insert(
            "marketplaceSource".to_string(),
            record.get("marketplaceNormalized").cloned().unwrap_or(Value::Null),
        );
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(Value::Object(agent).to_string()));
    Ok(Value::Object(out))
}

fn rsa_flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn rsa_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn rsa_reset(repaired: &mut Vec<String>, field: &str, fallback: Option<Value>) -> Option<Value> {
    repaired.push(field.to_string());
    fallback
}

fn rsa_keep_or_reset(
    repaired: &mut Vec<String>,
    record: &Map<String, Value>,
    request: &Map<String, Value>,
    field: &str,
    flag: &str,
    fallback: Option<Value>,
) -> Option<Value> {
    if rsa_flag(request, flag) {
        record.get(field).cloned()
    } else {
        rsa_reset(repaired, field, fallback)
    }
}

fn rsa_unreadable(field: &str, id: Option<Value>) -> Result<Value, String> {
    let rendered = serde_json::json!({ "unreadable": field, "id": id });
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(rendered.to_string()));
    Ok(Value::Object(out))
}

fn read_stored_agent_op(request: &Map<String, Value>) -> Result<Value, String> {
    let record = match request.get("value") {
        Some(Value::Object(value)) => value.clone(),
        _ => return Err("invalidRequest".to_string()),
    };
    let raw_id = record.get("id").cloned().unwrap_or(Value::Null);
    if !rsa_flag(request, "validId") {
        return rsa_unreadable("id", None);
    }
    let id_text = match &raw_id {
        Value::String(text) => text.clone(),
        _ => String::new(),
    };
    if !matches!(record.get("workspacePath"), Some(Value::String(_))) {
        return rsa_unreadable("workspacePath", Some(Value::String(id_text.clone())));
    }
    if !matches!(record.get("threadId"), Some(Value::String(_)) | Some(Value::Null)) {
        return rsa_unreadable("threadId", Some(Value::String(id_text.clone())));
    }
    let mut repaired: Vec<String> = Vec::new();
    let provider = rsa_keep_or_reset(&mut repaired, &record, request, "provider", "providerOk", None);
    let model = rsa_keep_or_reset(
        &mut repaired,
        &record,
        request,
        "model",
        "modelOk",
        Some(Value::String(rsa_text(request, "defaultModel"))),
    )
    .unwrap_or(Value::Null);
    let access = rsa_keep_or_reset(
        &mut repaired,
        &record,
        request,
        "access",
        "accessOk",
        request.get("defaultAccess").cloned(),
    );
    let additional_folders = if rsa_flag(request, "additionalFoldersOk") {
        record.get("additionalFolders").cloned()
    } else {
        repaired.push("additionalFolders".to_string());
        request.get("additionalFoldersValue").cloned()
    };
    let excluded_folders = if rsa_flag(request, "excludedFoldersOk") {
        record.get("excludedFolders").cloned()
    } else {
        repaired.push("excludedFolders".to_string());
        request.get("excludedFoldersValue").cloned()
    };
    let computer_use = rsa_keep_or_reset(
        &mut repaired,
        &record,
        request,
        "computerUse",
        "computerUseOk",
        Some(Value::Bool(true)),
    );
    let allow_automation = rsa_keep_or_reset(&mut repaired, &record, request, "allowAutomation", "allowAutomationOk", None);
    let allow_new_chat = rsa_keep_or_reset(&mut repaired, &record, request, "allowNewChat", "allowNewChatOk", None);
    let quick_acknowledgement =
        rsa_keep_or_reset(&mut repaired, &record, request, "quickAcknowledgement", "quickAcknowledgementOk", None);
    let memory = rsa_keep_or_reset(&mut repaired, &record, request, "memory", "memoryOk", None);
    let own_browser_session = rsa_keep_or_reset(&mut repaired, &record, request, "ownBrowserSession", "ownBrowserSessionOk", None);
    let browser_profile_id = rsa_keep_or_reset(&mut repaired, &record, request, "browserProfileId", "browserProfileIdOk", None);
    let fast_mode = rsa_keep_or_reset(&mut repaired, &record, request, "fastMode", "fastModeOk", None);
    let ultrafast = rsa_keep_or_reset(&mut repaired, &record, request, "ultrafast", "ultrafastOk", None);
    let busy_message_mode = rsa_keep_or_reset(&mut repaired, &record, request, "busyMessageMode", "busyMessageModeOk", None);
    let task_limit = rsa_keep_or_reset(&mut repaired, &record, request, "taskLimit", "taskLimitOk", None);
    let provider_account_id = rsa_keep_or_reset(&mut repaired, &record, request, "providerAccountId", "providerAccountIdOk", None);
    let backup_models = rsa_keep_or_reset(&mut repaired, &record, request, "backupModels", "backupModelsOk", None);
    let usage_limit_return = rsa_keep_or_reset(&mut repaired, &record, request, "usageLimitReturn", "usageLimitReturnOk", None);
    let pending_runtime = rsa_keep_or_reset(&mut repaired, &record, request, "pendingRuntime", "pendingRuntimeOk", None);
    let pinned_account_id = rsa_keep_or_reset(&mut repaired, &record, request, "pinnedAccountId", "pinnedAccountIdOk", None);
    let hidden_at = rsa_keep_or_reset(
        &mut repaired,
        &record,
        request,
        "hiddenAt",
        "hiddenAtOk",
        Some(Value::String(rsa_text(request, "nowIso"))),
    );
    let avatar_hue = rsa_keep_or_reset(
        &mut repaired,
        &record,
        request,
        "avatarHue",
        "avatarHueOk",
        Some(Value::Null),
    )
    .unwrap_or(Value::Null);
    let avatar_color = rsa_keep_or_reset(&mut repaired, &record, request, "avatarColor", "avatarColorOk", None);
    let chat_color = rsa_keep_or_reset(&mut repaired, &record, request, "chatColor", "chatColorOk", None);
    let live_voice = rsa_keep_or_reset(&mut repaired, &record, request, "liveVoice", "liveVoiceOk", None);
    let spoken_voice = rsa_keep_or_reset(&mut repaired, &record, request, "spokenVoice", "spokenVoiceOk", None);
    let marketplace_source = if rsa_flag(request, "marketplacePresent") {
        if rsa_flag(request, "marketplaceOk") {
            request.get("marketplaceValue").cloned()
        } else {
            repaired.push("marketplaceSource".to_string());
            None
        }
    } else {
        None
    };
    let session_setting_resets =
        rsa_keep_or_reset(&mut repaired, &record, request, "sessionSettingResets", "sessionSettingResetsOk", None);
    let session_setting_overrides = rsa_keep_or_reset(
        &mut repaired,
        &record,
        request,
        "sessionSettingOverrides",
        "sessionSettingOverridesOk",
        None,
    );
    let name = if rsa_flag(request, "nameOk") {
        record.get("name").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("name".to_string());
        Value::String(rsa_text(request, "titleFallback"))
    };
    let title = if rsa_flag(request, "titleOk") {
        record.get("title").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("title".to_string());
        Value::String(String::new())
    };
    let description = if rsa_flag(request, "descriptionOk") {
        record.get("description").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("description".to_string());
        Value::String(String::new())
    };
    let notifications = if rsa_flag(request, "notificationsOk") {
        record.get("notifications").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("notifications".to_string());
        Value::Bool(true)
    };
    let reasoning_effort = if rsa_flag(request, "reasoningOk") {
        record.get("reasoningEffort").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("reasoningEffort".to_string());
        Value::String(rsa_text(request, "defaultReasoningEffort"))
    };
    let preview = if rsa_flag(request, "previewOk") {
        record.get("preview").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("preview".to_string());
        Value::String(rsa_text(request, "newAgentPreview"))
    };
    let updated_at = if rsa_flag(request, "updatedAtOk") {
        record.get("updatedAt").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("updatedAt".to_string());
        Value::Null
    };
    let avatar_seed = if rsa_flag(request, "avatarSeedOk") {
        record.get("avatarSeed").cloned().unwrap_or(Value::Null)
    } else {
        repaired.push("avatarSeed".to_string());
        Value::String(id_text.clone())
    };
    let avatar_url = match record.get("avatarUrl") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    let mut agent = Map::new();
    let insert_some = |agent: &mut Map<String, Value>, key: &str, value: Option<Value>| {
        if let Some(value) = value {
            agent.insert(key.to_string(), value);
        }
    };
    agent.insert("id".to_string(), Value::String(id_text.clone()));
    agent.insert("name".to_string(), name);
    agent.insert("title".to_string(), title);
    agent.insert("description".to_string(), description);
    agent.insert("notifications".to_string(), notifications);
    agent.insert("model".to_string(), model);
    agent.insert("reasoningEffort".to_string(), reasoning_effort);
    agent.insert("threadId".to_string(), record.get("threadId").cloned().unwrap_or(Value::Null));
    agent.insert("workspacePath".to_string(), record.get("workspacePath").cloned().unwrap_or(Value::Null));
    agent.insert("preview".to_string(), preview);
    agent.insert("updatedAt".to_string(), updated_at);
    agent.insert("avatarSeed".to_string(), avatar_seed);
    agent.insert("avatarHue".to_string(), avatar_hue);
    insert_some(&mut agent, "avatarColor", avatar_color);
    insert_some(&mut agent, "chatColor", chat_color);
    insert_some(&mut agent, "liveVoice", live_voice);
    insert_some(&mut agent, "spokenVoice", spoken_voice);
    agent.insert("avatarUrl".to_string(), avatar_url);
    insert_some(&mut agent, "provider", provider);
    insert_some(&mut agent, "access", access);
    let folders_non_empty = |value: &Option<Value>| -> bool {
        value.as_ref().and_then(Value::as_array).is_some_and(|items| !items.is_empty())
    };
    if folders_non_empty(&additional_folders) {
        agent.insert("additionalFolders".to_string(), additional_folders.clone().unwrap());
    }
    if folders_non_empty(&excluded_folders) {
        agent.insert("excludedFolders".to_string(), excluded_folders.clone().unwrap());
    }
    insert_some(&mut agent, "computerUse", computer_use);
    insert_some(&mut agent, "allowAutomation", allow_automation);
    insert_some(&mut agent, "allowNewChat", allow_new_chat);
    insert_some(&mut agent, "quickAcknowledgement", quick_acknowledgement);
    insert_some(&mut agent, "memory", memory);
    insert_some(&mut agent, "ownBrowserSession", own_browser_session);
    insert_some(&mut agent, "browserProfileId", browser_profile_id);
    insert_some(&mut agent, "fastMode", fast_mode.clone());
    if ultrafast.as_ref() == Some(&Value::Bool(true)) && fast_mode.as_ref() == Some(&Value::Bool(true)) {
        agent.insert("ultrafast".to_string(), Value::Bool(true));
    }
    insert_some(&mut agent, "busyMessageMode", busy_message_mode);
    insert_some(&mut agent, "taskLimit", task_limit);
    insert_some(&mut agent, "providerAccountId", provider_account_id);
    insert_some(&mut agent, "backupModels", backup_models);
    insert_some(&mut agent, "usageLimitReturn", usage_limit_return);
    insert_some(&mut agent, "pendingRuntime", pending_runtime);
    insert_some(&mut agent, "pinnedAccountId", pinned_account_id);
    insert_some(&mut agent, "hiddenAt", hidden_at);
    insert_some(&mut agent, "sessionSettingOverrides", session_setting_overrides);
    insert_some(&mut agent, "sessionSettingResets", session_setting_resets);
    insert_some(&mut agent, "marketplaceSource", marketplace_source);
    let rendered = serde_json::json!({
        "agent": Value::Object(agent),
        "repaired": repaired,
    });
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(rendered.to_string()));
    Ok(Value::Object(out))
}

fn ag_op_normalize_marketplace(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let error_result = |message: &str| {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(format!("error:{message}")));
        Ok(Value::Object(result))
    };
    if !flag("isRecord") {
        return error_result("The stored marketplace source is invalid.");
    }
    let listing = record.get("listingId").and_then(Value::as_str);
    let version_id = record.get("versionId").and_then(Value::as_str);
    let version = record.get("version").and_then(Value::as_f64);
    if listing.is_none() || version_id.is_none() || version.is_none() {
        return error_result("The stored marketplace source has no listing id.");
    }
    if !flag("skillIdsValid") || !flag("routineIdsValid") {
        return error_result("The stored marketplace source is invalid.");
    }
    let text_list = |key: &str| -> Vec<Value> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.to_vec())
            .unwrap_or_default()
    };
    let mut out = Map::new();
    out.insert("listingId".to_string(), Value::String(listing.unwrap_or("").to_string()));
    out.insert("versionId".to_string(), Value::String(version_id.unwrap_or("").to_string()));
    out.insert("version".to_string(), Value::from(version.unwrap_or(0.0)));
    out.insert("skillIds".to_string(), Value::Array(text_list("skillIds")));
    out.insert("routineIds".to_string(), Value::Array(text_list("routineIds")));
    let _ = text_of("unused");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_reset_fast_mode(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let already_done = record.get("alreadyDone") == Some(&Value::Bool(true));
    let mut agent_ids: Vec<Value> = Vec::new();
    if let Some(agents) = record.get("agents").and_then(Value::as_array) {
        for agent in agents {
            if agent.get("providerIsClaude") == Some(&Value::Bool(true))
                && agent.get("fastMode") == Some(&Value::Bool(true))
            {
                agent_ids.push(Value::String(
                    agent
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ));
            }
        }
    }
    let mut out = Map::new();
    out.insert(
        "code".to_string(),
        Value::String(if already_done { "alreadyDone" } else { "proceed" }.to_string()),
    );
    out.insert("agentIds".to_string(), Value::Array(agent_ids));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_avatar_hue_changed(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let draft_hue = record.get("draftAvatarHue").cloned().unwrap_or(Value::Null);
    let previous_hue = record.get("previousAvatarHue").cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert(
        "changed".to_string(),
        Value::Bool(draft_hue != previous_hue),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_create_record_fields(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let id = text("id");
    let agents_root = text("agentsRoot");
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id.clone()));
    out.insert("name".to_string(), Value::String(text("name")));
    out.insert("title".to_string(), Value::String(text("title")));
    out.insert(
        "description".to_string(),
        Value::String(text("description")),
    );
    out.insert("notifications".to_string(), Value::Bool(true));
    out.insert(
        "provider".to_string(),
        record.get("defaultProvider").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "model".to_string(),
        record.get("defaultModel").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "reasoningEffort".to_string(),
        record.get("defaultReasoningEffort").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "access".to_string(),
        record.get("defaultAccess").cloned().unwrap_or(Value::Null),
    );
    out.insert("computerUse".to_string(), Value::Bool(true));
    out.insert("threadId".to_string(), Value::Null);
    out.insert(
        "workspacePath".to_string(),
        Value::String(format!("{agents_root}/{id}")),
    );
    out.insert(
        "preview".to_string(),
        record.get("newAgentPreview").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "avatarSeed".to_string(),
        Value::String(id.clone()),
    );
    out.insert("avatarHue".to_string(), Value::Null);
    out.insert("avatarUrl".to_string(), Value::Null);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_duplication_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("receiptFound") {
        "notFound"
    } else if !flag("receiptValid") {
        "invalidReceipt"
    } else if !flag("agentFound") {
        "agentGone"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_restore_roster_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let replayed = number("replayedCount");
    let readable = number("readableCount");
    let restored = number("restoredCount");
    let code = if replayed == 0.0 {
        "empty"
    } else if restored == 0.0 {
        "nothingRestored"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "droppedCount".to_string(),
        Value::from(replayed - readable),
    );
    out.insert(
        "restoredCount".to_string(),
        Value::from(restored),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("resetFastMode") => as_op_reset_fast_mode(&request),
        Some("avatarHueChanged") => as_op_avatar_hue_changed(&request),
        Some("createRecordFields") => as_op_create_record_fields(&request),
        Some("duplicationDecision") => as_op_duplication_decision(&request),
        Some("restoreRosterDecision") => as_op_restore_roster_decision(&request),
        Some("normalizeMarketplaceSource") => ag_op_normalize_marketplace(&request),
        Some("text") => {
            let required = record
                .get("required")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            text_value(record, required)
        }
        Some("duplicateName") => duplicate_name_value(record),
        Some("storedAgentBase") => stored_agent_base_op(record),
        Some("storedAgent") => stored_agent_op(record),
        Some("storedAgentBaseValue") => stored_agent_base_value_op(record),
        Some("storedAgentValue") => stored_agent_value_op(record),
        Some("storedLegacyValue") => stored_legacy_value_op(record),
        Some("readStoredAgentValue") => read_stored_agent_value_op(record),
        Some("normalizeStoredAgentValue") => normalize_stored_agent_value_op(record),
        Some("normalizeMarketplaceSourceValue") => normalize_marketplace_source_value_op(record),
        Some("parseAvatarUrlFor") => parse_avatar_url_for_op(record),
        Some("marketplaceSource") => marketplace_source_op(record),
        Some("applyAvatarColor") => apply_avatar_color_op(record),
        Some("migrateLegacyAgent") => migrate_legacy_agent_op(record),
        Some("normalizeStoredAgent") => normalize_stored_agent_op(record),
        Some("readStoredAgent") => read_stored_agent_op(record),
        Some("signature") => signature_value(record),
        Some("validAgentId") => valid_agent_id_value(record),
        Some("applicationWorkspace") => application_workspace_value(record),
        Some("permissionRefusalCode") => {
            let code = record.get("code").and_then(Value::as_str);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(matches!(code, Some("EACCES") | Some("EPERM"))),
            );
            Ok(Value::Object(result))
        }
        Some("duplicationCommandId") => {
            let operation_id = record
                .get("operationId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(format!("agent-duplication:{operation_id}")),
            );
            Ok(Value::Object(result))
        }
        Some("rebasedFolder") => {
            let inside_by_path = record.get("insideByPath").and_then(Value::as_bool).unwrap_or(false);
            let inside_by_parts = record.get("insideByParts").and_then(Value::as_bool).unwrap_or(false);
            let joined = record.get("joined").and_then(Value::as_str);
            let joined_parts = record.get("joinedParts").and_then(Value::as_str);
            let folder = record
                .get("folder")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let value = if inside_by_path {
                joined.ok_or_else(|| "invalidRequest".to_string())?
            } else if inside_by_parts {
                joined_parts.ok_or_else(|| "invalidRequest".to_string())?
            } else {
                folder
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value.to_string()));
            Ok(Value::Object(result))
        }
        Some("stringListValid") => {
            let valid = record.get("valid").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        Some("unreadableProfileKind") => {
            let has_id = record.get("hasId").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert(
                "kind".to_string(),
                Value::String(if has_id { "id" } else { "field" }.to_string()),
            );
            Ok(Value::Object(result))
        }
        Some("titleFromId") => title_from_id_value(record),
        Some("avatarUrl") => avatar_url_value(record),
        Some("parseAvatarUrl") => parse_avatar_url_value(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
