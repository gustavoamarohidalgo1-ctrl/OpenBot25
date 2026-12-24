use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;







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
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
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

fn title_from_id_value(record: &Map<String, Value>) -> Result<Value, String> {
    let id = string_field(record, "id")?;
    let title = id
        .split('-')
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
        .join(" ");
    let mut out = Map::new();
    out.insert("title".to_string(), Value::String(title));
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

fn parse_avatar_url_value(record: &Map<String, Value>) -> Result<Value, String> {
    let value = string_field(record, "value")?;
    let mut out = Map::new();
    let null_result = |out: &mut Map<String, Value>| {
        out.insert("candidate".to_string(), Value::Null);
    };
    let Some(separator) = value.find("://") else {
        null_result(&mut out);
        return Ok(Value::Object(out));
    };
    let scheme = &value[..separator];
    if !scheme.eq_ignore_ascii_case("openbot-avatar") {
        null_result(&mut out);
        return Ok(Value::Object(out));
    }
    let rest = &value[separator + 3..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..host_end];
    if !host.eq_ignore_ascii_case("agent") {
        null_result(&mut out);
        return Ok(Value::Object(out));
    }
    let after_host = &rest[host_end..];
    let path_end = after_host.find(['?', '#']).unwrap_or(after_host.len());
    let path = &after_host[..path_end];
    let first_segment = path.split('/').find(|segment| !segment.is_empty()).unwrap_or("");
    let agent_id = match percent_decode(first_segment, false) {
        Ok(decoded) => decoded,
        Err(_) => {
            null_result(&mut out);
            return Ok(Value::Object(out));
        }
    };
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
    let mut candidate = Map::new();
    candidate.insert("agentId".to_string(), Value::String(agent_id));
    candidate.insert("version".to_string(), Value::String(version));
    candidate.insert("mimeType".to_string(), Value::String(mime_type));
    out.insert("candidate".to_string(), Value::Object(candidate));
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

fn marketplace_source_op(record: &Map<String, Value>) -> Result<Value, String> {
    let Some(value) = record.get("value") else {
        return bool_value(true);
    };
    let Some(map) = value.as_object() else {
        return bool_value(false);
    };
    let string_ok = |key: &str| map.get(key).is_some_and(Value::is_string);
    let version = map.get("version").and_then(Value::as_f64);
    let version_ok = version.is_some_and(|number| number.fract() == 0.0 && number > 0.0);
    let strings_ok = |key: &str| {
        map.get(key)
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().all(Value::is_string))
    };
    let result = (string_ok("listingId") || string_ok("agentId"))
        && string_ok("versionId")
        && version_ok
        && strings_ok("skillIds")
        && strings_ok("routineIds");
    bool_value(result)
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
pub unsafe extern "C" fn openbot_native_agent_store_v1(request: *const c_char) -> *mut c_char {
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
    fn duplicate_name_generates_copy_with_utf8() {
        let res = run(json!({
            "op": "duplicateName",
            "sourceName": "Asistente Español",
            "existingNames": ["Asistente Español"],
            "nameLimit": 64,
            "hostLimit": 20
        }))
        .unwrap();
        assert_eq!(res["kind"], "ok");
        assert!(res["name"].as_str().unwrap().contains("Asistente Español"));
    }
}
