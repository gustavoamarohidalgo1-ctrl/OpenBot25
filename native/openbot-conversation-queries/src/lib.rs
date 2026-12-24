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

fn number_result(value: Number) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Number(value));
    Ok(Value::Object(result))
}

fn req_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn req_number(record: &Map<String, Value>, key: &str) -> Result<Number, String> {
    match record.get(key) {
        Some(Value::Number(number)) => Ok(number.clone()),
        _ => Err(invalid()),
    }
}

fn is_integer(value: f64) -> bool {
    value.fract() == 0.0 && value.is_finite()
}

fn b64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(*chunk.get(1).unwrap_or(&0));
        let third = u32::from(*chunk.get(2).unwrap_or(&0));
        let combined = (first << 16) | (second << 8) | third;
        out.push(ALPHABET[(combined >> 18) as usize & 63] as char);
        out.push(ALPHABET[(combined >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(combined >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[combined as usize & 63] as char);
        }
    }
    out
}

fn b64url_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        if ch == '=' {
            continue;
        }
        let value = match ch {
            'A'..='Z' => u32::from(ch as u8 - b'A'),
            'a'..='z' => u32::from(ch as u8 - b'a') + 26,
            '0'..='9' => u32::from(ch as u8 - b'0') + 52,
            '-' | '+' => 62,
            '_' | '/' => 63,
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

fn encode_search_cursor(offset: f64) -> Result<String, String> {
    if !is_integer(offset) || offset < 0.0 || offset > 9_007_199_254_740_991.0 {
        return Err(invalid());
    }
    let json = format!("{{\"version\":1,\"offset\":{}}}", offset as i64);
    Ok(b64url_encode(json.as_bytes()))
}

fn group_prefix(rows: &[Value], target: f64, cap: f64) -> Result<&[Value], String> {
    let group_id = |index: usize| field_str(&rows[index], "group_id").ok_or_else(invalid);
    let mut start = 0usize;
    while start < rows.len() && (start as f64) < target {
        let current_group = group_id(start)?;
        let mut end = start + 1;
        while end < rows.len() && group_id(end)? == current_group {
            end += 1;
        }
        if (end as f64) > cap {
            if start == 0 {
                start = (cap as usize).min(rows.len());
            }
            break;
        }
        start = end;
    }
    Ok(&rows[..start])
}

fn whole_groups(request: &Value) -> Result<Value, String> {
    let rows = request["rows"].as_array().ok_or_else(invalid)?;
    let target = field_num(request, "target").ok_or_else(invalid)?;
    let cap = field_num(request, "cap").ok_or_else(invalid)?;
    Ok(serde_json::json!({ "rows": group_prefix(rows, target, cap)? }))
}

const PAGE_MESSAGE_LIMIT: u64 = 100;

fn page_budget(request: &Value) -> Result<(usize, usize), String> {
    let limit = request["limit"].as_u64().ok_or_else(invalid)?;
    let cap = request["cap"].as_u64().ok_or_else(invalid)?;
    if limit == 0 || limit > cap || cap > PAGE_MESSAGE_LIMIT {
        return Err(invalid());
    }
    Ok((limit as usize, cap as usize))
}

fn older_page_cap(request: &Value) -> Result<Value, String> {
    let (limit, cap) = page_budget(request)?;
    let anchor = field_str(request, "groupId").ok_or_else(invalid)?;
    let newer = request["newer"].as_array().ok_or_else(invalid)?;
    let mut same_turn = 0;
    for row in newer.iter().take(cap - 1) {
        if field_str(row, "group_id").ok_or_else(invalid)? != anchor {
            break;
        }
        same_turn += 1;
    }
    let reserved = same_turn.max(limit.div_ceil(2));
    let value = cap - reserved;
    if value == 0 || value >= cap {
        return Err(invalid());
    }
    number_result(Number::from(value))
}

fn page_rows(request: &Value) -> Result<Value, String> {
    let (limit, cap) = page_budget(request)?;
    let older = request["older"].as_array().ok_or_else(invalid)?;
    let mut rows = Vec::with_capacity(cap);
    if let Some(anchor) = request.get("anchor") {
        let older_cap = anchor["olderCap"].as_u64().ok_or_else(invalid)?;
        if older_cap >= cap as u64 {
            return Err(invalid());
        }
        let newer = anchor["newer"].as_array().ok_or_else(invalid)?;
        let before = group_prefix(older, (limit / 2 + 1) as f64, older_cap as f64)?;
        let remaining = limit.saturating_sub(before.len()).max(1);
        let after = group_prefix(newer, remaining as f64, (cap - before.len()) as f64)?;
        rows.extend(before.iter().rev().cloned());
        rows.extend_from_slice(after);
    } else {
        let before = group_prefix(older, limit as f64, cap as f64)?;
        rows.extend(before.iter().rev().cloned());
    }
    let mut result = Map::new();
    result.insert("rows".to_string(), Value::Array(rows));
    Ok(Value::Object(result))
}

fn page_limit_value(value: f64) -> Result<f64, String> {
    if !is_integer(value) || value < 1.0 {
        return Err(invalid());
    }
    Ok(value.min(PAGE_MESSAGE_LIMIT as f64))
}

fn row_cursor_value(record: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    out.insert("version".to_string(), Value::from(2));
    out.insert(
        "groupStart".to_string(),
        Value::String(req_string(record, "group_start")?),
    );
    out.insert(
        "groupFirst".to_string(),
        Value::Number(cursor_field_int(record, "group_first")?),
    );
    out.insert(
        "groupId".to_string(),
        Value::String(req_string(record, "group_id")?),
    );
    out.insert(
        "turnRank".to_string(),
        Value::Number(cursor_field_int(record, "turn_rank")?),
    );
    out.insert(
        "createdAt".to_string(),
        Value::String(req_string(record, "created_at")?),
    );
    out.insert(
        "ordinal".to_string(),
        Value::Number(cursor_field_int(record, "ordinal")?),
    );
    out.insert(
        "messageId".to_string(),
        Value::String(req_string(record, "message_id")?),
    );
    Ok(out)
}

fn cursor_field_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    req_string(record, key)
}

fn cursor_field_int(record: &Map<String, Value>, key: &str) -> Result<Number, String> {
    let number = req_number(record, key)?;
    if number.as_f64().is_some_and(is_integer) {
        Ok(number)
    } else {
        Err(invalid())
    }
}

fn decode_page_cursor(text: &str) -> Result<Map<String, Value>, String> {
    let bytes = b64url_decode(text)?;
    let decoded = String::from_utf8_lossy(&bytes);
    let parsed: Value = serde_json::from_str(&decoded).map_err(|_| invalid())?;
    let record = parsed.as_object().ok_or_else(invalid)?;
    let version = record.get("version").and_then(Value::as_f64);
    if version != Some(1.0) && version != Some(2.0) {
        return Err(invalid());
    }
    let created_at = cursor_field_string(record, "createdAt")?;
    let ordinal = cursor_field_int(record, "ordinal")?;
    let message_id = cursor_field_string(record, "messageId")?;
    let mut out = Map::new();
    if version == Some(1.0) {
        out.insert("version".to_string(), Value::from(1));
        out.insert("createdAt".to_string(), Value::String(created_at));
        out.insert("ordinal".to_string(), Value::Number(ordinal));
        out.insert("messageId".to_string(), Value::String(message_id));
        return Ok(out);
    }
    let group_start = cursor_field_string(record, "groupStart")?;
    let group_first = cursor_field_int(record, "groupFirst")?;
    let group_id = cursor_field_string(record, "groupId")?;
    let turn_rank = cursor_field_int(record, "turnRank")?;
    out.insert("version".to_string(), Value::from(2));
    out.insert("groupStart".to_string(), Value::String(group_start));
    out.insert("groupFirst".to_string(), Value::Number(group_first));
    out.insert("groupId".to_string(), Value::String(group_id));
    out.insert("turnRank".to_string(), Value::Number(turn_rank));
    out.insert("createdAt".to_string(), Value::String(created_at));
    out.insert("ordinal".to_string(), Value::Number(ordinal));
    out.insert("messageId".to_string(), Value::String(message_id));
    Ok(out)
}

fn marker_filter(request: &Value) -> Result<Value, String> {
    let constants = request.get("constants").ok_or_else(invalid)?;
    let text = |key: &str| -> Result<String, String> {
        field_str(constants, key).map(str::to_string).ok_or_else(invalid)
    };
    let flag = |key: &str| field_bool(request, key).unwrap_or(false);
    let mut parts = vec![format!(
        "AND COALESCE(item_type, '') NOT IN ('{}', '{}')",
        text("welcome")?,
        text("channelResume")?
    )];
    if flag("excludeRoutineEvents") {
        parts.push(format!(
            "AND COALESCE(item_type, '') NOT LIKE '{}%' AND COALESCE(item_type, '') NOT LIKE '{}%' AND COALESCE(item_type, '') NOT LIKE '{}%'",
            text("skillPrefix")?,
            text("routinePrefix")?,
            text("marketplacePrefix")?
        ));
    }
    if flag("excludeRoutineRunEvents") {
        parts.push(format!(
            "AND COALESCE(item_type, '') NOT LIKE '{}%'",
            text("routineRunPrefix")?
        ));
    }
    if flag("excludeHostedSiteEvents") {
        parts.push(format!(
            "AND COALESCE(item_type, '') NOT LIKE '{}%'",
            text("hostedPrefix")?
        ));
    }
    if flag("excludeRoutineQuietAnswers") {
        parts.push(format!(
            "AND COALESCE(item_type, '') != '{}'",
            text("quietAnswer")?
        ));
    }
    if flag("excludeSettingLinks") {
        parts.push(format!(
            "AND COALESCE(item_type, '') NOT LIKE '{}%'",
            text("settingLinkPrefix")?
        ));
    }
    string_result(parts.join("\n"))
}

struct FileSearchPlanInput<'a> {
    normalized: &'a str,
    escaped: Option<&'a str>,
    requested_limit: f64,
    offset: f64,
    exclusion_sql: &'a str,
    exclusion_parameters: &'a [Value],
    side_exclusion: &'a str,
    lowercase_fn: &'a str,
    collapse_fn: &'a str,
}

fn file_search_plan(input: FileSearchPlanInput<'_>) -> Result<Value, String> {
    let limit = page_limit_value(input.requested_limit)?;
    let thread_id = "substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)";
    let message_id = "substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)";
    let name_filter = if input.normalized.is_empty() {
        String::new()
    } else {
        format!(
            "AND {}({}(attachment.name)) LIKE ? ESCAPE '\\'",
            input.lowercase_fn, input.collapse_fn
        )
    };
    let sql = format!(
        "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json\n           FROM projection_attachments attachment\n           JOIN projection_threads thread ON thread.thread_id = {thread_id}\n           JOIN projection_thread_messages message\n             ON message.thread_id = thread.thread_id AND message.message_id = {message_id}\n           WHERE attachment.owner_kind = 'thread-message'\n             AND instr(attachment.owner_id, ':') > 1\n             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n             {name_filter}\n             {}\n             {}\n           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC\n           LIMIT ? OFFSET ?",
        input.exclusion_sql, input.side_exclusion
    );
    let mut parameters: Vec<Value> = Vec::new();
    if !input.normalized.is_empty() {
        let escaped = input.escaped.ok_or_else(invalid)?;
        parameters.push(Value::String(format!("%{escaped}%")));
    }
    parameters.extend(input.exclusion_parameters.iter().cloned());
    let mut result = Map::new();
    result.insert("sql".to_string(), Value::String(sql));
    result.insert("parameters".to_string(), Value::Array(parameters));
    result.insert(
        "limit".to_string(),
        serde_json::to_value(limit).map_err(|_| invalid())?,
    );
    result.insert(
        "offset".to_string(),
        serde_json::to_value(input.offset).map_err(|_| invalid())?,
    );
    Ok(Value::Object(result))
}

fn prepare_file_search(request: &Value) -> Result<Value, String> {
    let normalized = field_str(request, "normalized").ok_or_else(invalid)?;
    let requested_limit = field_num(request, "requestedLimit").ok_or_else(invalid)?;
    let offset = field_num(request, "offset").ok_or_else(invalid)?;
    let lowercase_fn = field_str(request, "lowercaseFunction").ok_or_else(invalid)?;
    let collapse_fn = field_str(request, "collapseFunction").ok_or_else(invalid)?;
    let exclusion_sql = field_str(request, "exclusionSql").ok_or_else(invalid)?;
    let side_exclusion = field_str(request, "sideThreadExclusion").ok_or_else(invalid)?;
    let escaped = if normalized.is_empty() {
        None
    } else {
        Some(field_str(request, "escaped").ok_or_else(invalid)?)
    };
    let exclusion_parameters = request
        .get("exclusionParameters")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    file_search_plan(FileSearchPlanInput {
        normalized,
        escaped,
        requested_limit,
        offset,
        exclusion_sql,
        exclusion_parameters,
        side_exclusion,
        lowercase_fn,
        collapse_fn,
    })
}

fn decode_file_search_page(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let limit = field_num(request, "limit").ok_or_else(invalid)?;
    let offset = field_num(request, "offset").ok_or_else(invalid)?;
    let has_more = (rows.len() as f64) > limit;
    let take = if limit.is_finite() && limit > 0.0 {
        (limit as usize).min(rows.len())
    } else {
        0
    };
    let mut results = Vec::new();
    for row in rows[..take].iter() {
        let record = row.as_object().ok_or_else(invalid)?;
        if !field_bool(row, "valid").unwrap_or(false) {
            continue;
        }
        let mut entry = Map::new();
        entry.insert(
            "agentId".to_string(),
            Value::String(req_string(record, "agentId")?),
        );
        entry.insert(
            "messageId".to_string(),
            Value::String(req_string(record, "messageId")?),
        );
        entry.insert(
            "createdAt".to_string(),
            Value::String(req_string(record, "createdAt")?),
        );
        let attachment = record.get("attachment").cloned().ok_or_else(invalid)?;
        entry.insert("attachment".to_string(), attachment);
        results.push(Value::Object(entry));
    }
    let next_cursor = if has_more {
        Value::String(encode_search_cursor(offset + limit)?)
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("results".to_string(), Value::Array(results));
    result.insert("nextCursor".to_string(), next_cursor);
    Ok(Value::Object(result))
}

fn normalize_search_query(query: &str) -> String {
    let trimmed = js_trim(query);
    let mut collapsed = String::new();
    let mut in_space = false;
    for ch in trimmed.chars() {
        if is_js_space(ch) {
            if !in_space {
                collapsed.push(' ');
                in_space = true;
            }
        } else {
            collapsed.push(ch);
            in_space = false;
        }
    }
    collapsed.to_lowercase()
}

fn longest_term(normalized: &str) -> &str {
    let mut longest = "";
    for term in normalized.split(' ') {
        if term.encode_utf16().count() > longest.encode_utf16().count() {
            longest = term;
        }
    }
    longest
}

fn escape_like(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn message_search_page(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let offset = field_num(request, "offset").ok_or_else(invalid)?;
    let total = match rows.first() {
        None => 0.0,
        Some(first) => {
            let record = first.as_object().ok_or_else(invalid)?;
            req_number(record, "count")?
                .as_f64()
                .ok_or_else(invalid)?
        }
    };
    let mut results = Vec::new();
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        if !field_bool(row, "hasMessage").unwrap_or(false) {
            continue;
        }
        let mut entry = Map::new();
        entry.insert(
            "agentId".to_string(),
            Value::String(req_string(record, "agentId")?),
        );
        let message = record.get("message").cloned().ok_or_else(invalid)?;
        entry.insert("message".to_string(), message);
        match record.get("taskId") {
            Some(Value::Null) | None => {}
            Some(Value::String(task_id)) => {
                entry.insert("taskId".to_string(), Value::String(task_id.clone()));
            }
            Some(_) => return Err(invalid()),
        }
        results.push(Value::Object(entry));
    }
    let next_offset = offset + results.len() as f64;
    let next_cursor = if next_offset < total {
        Value::String(encode_search_cursor(next_offset)?)
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("results".to_string(), Value::Array(results));
    result.insert(
        "total".to_string(),
        serde_json::to_value(total).map_err(|_| invalid())?,
    );
    result.insert("nextCursor".to_string(), next_cursor);
    Ok(Value::Object(result))
}

fn decode_search_offset(text: &str) -> Result<f64, String> {
    let bytes = b64url_decode(text)?;
    let decoded = String::from_utf8_lossy(&bytes);
    let parsed: Value = serde_json::from_str(&decoded).map_err(|_| invalid())?;
    let record = parsed.as_object().ok_or_else(invalid)?;
    let version_ok =
        matches!(record.get("version"), Some(Value::Number(n)) if n.as_f64() == Some(1.0));
    let offset = record
        .get("offset")
        .and_then(Value::as_f64)
        .filter(|value| is_integer(*value) && *value >= 0.0 && *value <= 9_007_199_254_740_991.0)
        .ok_or_else(invalid)?;
    if !version_ok {
        return Err(invalid());
    }
    Ok(offset)
}

fn prepare_conversation_file_search(request: &Value) -> Result<Value, String> {
    let query = field_str(request, "query").ok_or_else(invalid)?;
    let requested_limit = field_num(request, "requestedLimit").ok_or_else(invalid)?;
    if !requested_limit.is_finite() {
        return Err(invalid());
    }
    let normalized = normalize_search_query(query);
    let cursor_text: Option<&str> = match request.get("cursor") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.is_empty() => None,
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Bool(false)) => None,
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => None,
        _ => return Err(invalid()),
    };
    let offset = match cursor_text {
        Some(text) => decode_search_offset(text)?,
        None => 0.0,
    };
    let ids: Vec<String> = request
        .get("excludedAgentIds")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect::<Result<Vec<_>, String>>()?;
    let (exclusion_sql, exclusion_parameters) = if ids.is_empty() {
        (String::new(), Vec::new())
    } else {
        (
            "AND thread.agent_id NOT IN (SELECT value FROM json_each(?))".to_string(),
            vec![Value::String(serde_json::to_string(&ids).map_err(|_| invalid())?)],
        )
    };
    let escaped = if normalized.is_empty() {
        None
    } else {
        Some(escape_like(&normalized))
    };
    let side_exclusion = field_str(request, "sideThreadExclusion").ok_or_else(invalid)?;
    let lowercase_fn = field_str(request, "lowercaseFunction").ok_or_else(invalid)?;
    let collapse_fn = field_str(request, "collapseFunction").ok_or_else(invalid)?;
    file_search_plan(FileSearchPlanInput {
        normalized: &normalized,
        escaped: escaped.as_deref(),
        requested_limit,
        offset,
        exclusion_sql: &exclusion_sql,
        exclusion_parameters: &exclusion_parameters,
        side_exclusion,
        lowercase_fn,
        collapse_fn,
    })
}

const INPUT_IDENTIFIER_LIMIT: usize = 128;
const ACCOUNT_NAME_LIMIT: usize = 120;
const ROUTINE_NAME_LIMIT: usize = 80;
const AGENT_MEMORY_TEXT_LIMIT: usize = 500;
const AGENT_INSTRUCTIONS_FILE_LIMIT: usize = 32_000;
const MESSAGE_TEXT_LIMIT: usize = 100_000;
const PROMPT_QUESTIONS_LIMIT: usize = 32;
const PROMPT_OPTIONS_LIMIT: usize = 5;
const PROMPT_HEADER_LIMIT: usize = 120;
const PROMPT_QUESTION_LIMIT: usize = 2_000;
const PROMPT_OPTION_LABEL_LIMIT: usize = 120;
const PROMPT_OPTION_DESCRIPTION_LIMIT: usize = 2_000;
const ATTACHMENTS_LIMIT: usize = 10;
const MESSAGE_RECIPIENTS_LIMIT: usize = 32;
const TEAM_MEMBERS_LIMIT: usize = 100;
const AVATAR_URL_LIMIT: usize = 2_048;
const ATTACHMENT_NAME_LIMIT: usize = 255;
const MIME_TYPE_LIMIT: usize = 255;
const TRACE_STEP_LIMIT: usize = 500;
const TRACE_TEXT_LIMIT: usize = 500;
const TRACE_TIME_LIMIT: usize = 160;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_bounded(value: &Value, limit: usize) -> bool {
    value.as_str().is_some_and(|text| js_len(text) <= limit)
}

fn is_identifier(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| !text.is_empty() && js_len(text) <= INPUT_IDENTIFIER_LIMIT)
}

fn map_identifier(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).is_some_and(is_identifier)
}

fn map_bounded(record: &Map<String, Value>, key: &str, limit: usize) -> bool {
    record.get(key).is_some_and(|value| is_bounded(value, limit))
}

fn map_string(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).is_some_and(Value::is_string)
}

fn field_one_of(record: &Map<String, Value>, key: &str, values: &[&str]) -> bool {
    record
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|text| values.contains(&text))
}

fn optional_field(record: &Map<String, Value>, key: &str, check: impl Fn(&Value) -> bool) -> bool {
    record.get(key).is_none_or(check)
}

fn nullable_bounded_field(record: &Map<String, Value>, key: &str, limit: usize) -> bool {
    match record.get(key) {
        Some(Value::Null) => true,
        Some(value) => is_bounded(value, limit),
        None => false,
    }
}

fn safe_nonnegative_integer(value: f64) -> bool {
    is_integer(value) && (0.0..=MAX_SAFE_INTEGER).contains(&value)
}

fn safe_nonnegative_integer_value(value: &Value) -> bool {
    value.as_f64().is_some_and(safe_nonnegative_integer)
}

fn is_image_size_value(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|number| is_integer(number) && number > 0.0 && number <= 100_000.0)
}

fn is_attachment_thumbhash(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    let len = text.len();
    if !(6..=66).contains(&len) {
        return false;
    }
    let bytes = text.as_bytes();
    let mut end = len;
    let mut pad = 0;
    while end > 0 && bytes[end - 1] == b'=' && pad < 2 {
        end -= 1;
        pad += 1;
    }
    if !(6..=64).contains(&end) || len - end > 2 {
        return false;
    }
    bytes[..end]
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
}

fn is_attachment_summary(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && map_bounded(record, "name", ATTACHMENT_NAME_LIMIT)
        && record
            .get("size")
            .and_then(Value::as_f64)
            .is_some_and(|number| number.is_finite() && number >= 0.0)
        && field_one_of(record, "kind", &["image", "file"])
        && map_bounded(record, "mimeType", MIME_TYPE_LIMIT)
        && field_one_of(record, "previewKind", &["image", "pdf", "text", "none"])
        && match record.get("previewUrl") {
            Some(Value::Null) => true,
            Some(value) => is_bounded(value, AVATAR_URL_LIMIT),
            None => false,
        }
        && optional_field(record, "width", is_image_size_value)
        && optional_field(record, "height", is_image_size_value)
        && optional_field(record, "thumbhash", is_attachment_thumbhash)
}

fn is_conversation_message_sender(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id") && map_bounded(record, "name", ACCOUNT_NAME_LIMIT)
}

fn is_message_reaction(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty())
}

fn is_conversation_reaction(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(actor) = record.get("actor").and_then(Value::as_object) else {
        return false;
    };
    record.get("emoji").is_some_and(is_message_reaction)
        && (actor.get("kind").and_then(Value::as_str) == Some("user")
            || (actor.get("kind").and_then(Value::as_str) == Some("agent")
                && actor
                    .get("agentId")
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.is_empty())))
}

fn is_queue_delivery_status(text: &str) -> bool {
    matches!(
        text,
        "queued" | "starting" | "running" | "completed" | "failed" | "interrupted" | "cancelled"
    )
}

fn is_position_value(value: &Value) -> bool {
    value.is_null()
        || value
            .as_f64()
            .is_some_and(|number| is_integer(number) && number >= 1.0)
}

fn is_conversation_delivery(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && record
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(is_queue_delivery_status)
        && record.get("position").is_some_and(is_position_value)
}

fn is_agent_exchange_summary(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    field_one_of(record, "direction", &["incoming", "outgoing"])
        && map_identifier(record, "messageId")
        && map_identifier(record, "senderAgentId")
        && record
            .get("recipientAgentIds")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.len() <= MESSAGE_RECIPIENTS_LIMIT && items.iter().all(is_identifier)
            })
        && match record.get("replyToMessageId") {
            Some(Value::Null) => true,
            Some(value) => is_identifier(value),
            None => false,
        }
        && record
            .get("deliveries")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.len() <= MESSAGE_RECIPIENTS_LIMIT
                    && items.iter().all(|delivery| {
                        let Some(entry) = delivery.as_object() else {
                            return false;
                        };
                        map_identifier(entry, "id")
                            && map_identifier(entry, "recipientAgentId")
                            && entry
                                .get("status")
                                .and_then(Value::as_str)
                                .is_some_and(is_queue_delivery_status)
                            && entry.get("position").is_some_and(is_position_value)
                            && match entry.get("error") {
                                Some(Value::Null) => true,
                                Some(error) => is_bounded(error, MESSAGE_TEXT_LIMIT),
                                None => false,
                            }
                    })
            })
        && optional_field(record, "expectsReply", Value::is_boolean)
        && optional_field(record, "senderTaskId", is_identifier)
}

fn is_agent_prompt_question(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_bounded(record, "id", INPUT_IDENTIFIER_LIMIT)
        && map_bounded(record, "header", PROMPT_HEADER_LIMIT)
        && map_bounded(record, "question", PROMPT_QUESTION_LIMIT)
        && optional_field(record, "detail", |value| {
            is_bounded(value, PROMPT_QUESTION_LIMIT)
        })
        && record.get("isSecret").is_some_and(Value::is_boolean)
        && optional_field(record, "multiSelect", Value::is_boolean)
        && match record.get("options") {
            Some(Value::Null) => true,
            Some(Value::Array(items)) => {
                items.len() <= PROMPT_OPTIONS_LIMIT
                    && items.iter().all(|option| {
                        let Some(entry) = option.as_object() else {
                            return false;
                        };
                        map_bounded(entry, "label", PROMPT_OPTION_LABEL_LIMIT)
                            && map_bounded(entry, "description", PROMPT_OPTION_DESCRIPTION_LIMIT)
                    })
            }
            _ => false,
        }
}

fn is_agent_prompt_resolution(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    match record.get("status").and_then(Value::as_str) {
        Some("cancelled") | Some("expired") => true,
        Some("answered") => record
            .get("responses")
            .and_then(Value::as_object)
            .is_some_and(|responses| {
                responses.values().all(|response| {
                    let Some(entry) = response.as_object() else {
                        return false;
                    };
                    match entry.get("status").and_then(Value::as_str) {
                        Some("skipped") => true,
                        Some("answered") => optional_field(entry, "answers", |answers| {
                            answers
                                .as_array()
                                .is_some_and(|items| items.iter().all(Value::is_string))
                        }),
                        _ => false,
                    }
                })
            }),
        _ => false,
    }
}

fn is_conversation_question_prompt(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    record
        .get("requestId")
        .is_some_and(|value| value.is_number() || is_identifier(value))
        && record
            .get("questions")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.len() <= PROMPT_QUESTIONS_LIMIT && items.iter().all(is_agent_prompt_question)
            })
        && match record.get("resolution") {
            Some(Value::Null) => true,
            Some(value) => is_agent_prompt_resolution(value),
            None => false,
        }
}

fn is_conversation_plan(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let explanation = match record.get("explanation") {
        Some(Value::Null) => true,
        Some(value) => is_bounded(value, PROMPT_QUESTION_LIMIT),
        None => false,
    };
    explanation
        && record
            .get("steps")
            .and_then(Value::as_array)
            .is_some_and(|steps| {
                steps.len() <= 100
                    && steps.iter().all(|step| {
                        let Some(entry) = step.as_object() else {
                            return false;
                        };
                        map_identifier(entry, "id")
                            && map_bounded(entry, "text", PROMPT_QUESTION_LIMIT)
                            && optional_field(entry, "activeText", |value| {
                                is_bounded(value, PROMPT_QUESTION_LIMIT)
                            })
                            && field_one_of(entry, "status", &["pending", "inProgress", "completed"])
                    })
            })
}

fn is_conversation_subagents(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.len() <= 24
            && items.iter().all(|item| {
                let Some(record) = item.as_object() else {
                    return false;
                };
                map_identifier(record, "id")
                    && map_bounded(record, "title", 300)
                    && nullable_bounded_field(record, "agentType", 80)
                    && nullable_bounded_field(record, "prompt", 2_000)
                    && field_one_of(record, "status", &["running", "completed", "failed", "stopped"])
                    && map_bounded(record, "startedAt", TRACE_TIME_LIMIT)
                    && nullable_bounded_field(record, "endedAt", TRACE_TIME_LIMIT)
                    && record
                        .get("steps")
                        .and_then(Value::as_array)
                        .is_some_and(|steps| {
                            steps.len() <= 40
                                && steps.iter().all(|step| {
                                    let Some(entry) = step.as_object() else {
                                        return false;
                                    };
                                    map_identifier(entry, "id")
                                        && field_one_of(
                                            entry,
                                            "kind",
                                            &[
                                                "thinking", "text", "search", "read", "edit",
                                                "command", "web", "tool",
                                            ],
                                        )
                                        && map_bounded(entry, "text", 500)
                                })
                        })
                    && nullable_bounded_field(record, "error", 500)
                    && matches!(record.get("background"), None | Some(Value::Bool(true)))
            })
    })
}

fn is_conversation_memory_changes(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.len() <= 50
            && items.iter().all(|item| {
                let Some(record) = item.as_object() else {
                    return false;
                };
                map_identifier(record, "memoryId")
                    && field_one_of(record, "action", &["saved", "updated", "forgotten", "notChanged"])
                    && map_bounded(record, "text", AGENT_MEMORY_TEXT_LIMIT)
                    && optional_field(record, "previousText", |value| {
                        is_bounded(value, AGENT_MEMORY_TEXT_LIMIT)
                    })
            })
    })
}

fn is_agent_instructions_change(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_bounded(record, "before", AGENT_INSTRUCTIONS_FILE_LIMIT)
        && map_bounded(record, "after", AGENT_INSTRUCTIONS_FILE_LIMIT)
}

fn is_conversation_skill_suggestion(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    record.get("name").is_some_and(|name| {
        name.as_str()
            .is_some_and(|text| js_len(text) <= 200 && !js_trim(text).is_empty())
    })
}

fn is_conversation_ui_block(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    if record.get("version").and_then(Value::as_f64) != Some(1.0) {
        return false;
    }
    let Some(block_id) = record.get("blockId").and_then(Value::as_str) else {
        return false;
    };
    if block_id.is_empty()
        || block_id.len() > 64
        || block_id.starts_with('_')
        || !block_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
    {
        return false;
    }
    let Some(spec) = record.get("spec").and_then(Value::as_object) else {
        return false;
    };
    let Some(state) = record.get("state").and_then(Value::as_object) else {
        return false;
    };
    field_one_of(spec, "type", &["confirm", "quick_replies", "choice", "form"])
        && field_one_of(state, "status", &["pending", "answered", "expired", "closed"])
}

fn is_near_rule_domain(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if text.is_empty() || js_len(text) > 253 {
        return false;
    }
    let labels: Vec<&str> = text.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let suffix = labels[labels.len() - 1];
    if suffix.len() < 2
        || suffix.len() > 63
        || !suffix.bytes().all(|byte| byte.is_ascii_lowercase())
    {
        return false;
    }
    labels[..labels.len() - 1].iter().all(|label| {
        let bytes = label.as_bytes();
        !bytes.is_empty()
            && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
            && (bytes[bytes.len() - 1].is_ascii_lowercase()
                || bytes[bytes.len() - 1].is_ascii_digit())
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
    })
}

fn is_near_transaction_hash(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        (32..=64).contains(&text.len())
            && text.bytes().all(|byte| {
                matches!(
                    byte,
                    b'1'..=b'9' | b'A'..=b'H' | b'J'..=b'N' | b'P'..=b'Z' | b'a'..=b'k' | b'm'..=b'z'
                )
            })
    })
}

fn is_conversation_near_payment(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    record.get("domain").is_some_and(is_near_rule_domain)
        && map_bounded(record, "amount", 80)
        && map_bounded(record, "symbol", 160)
        && map_bounded(record, "reason", 500)
        && field_one_of(record, "state", &["sending", "paid", "rejected", "failed", "uncertain"])
        && record.get("automatic").is_some_and(Value::is_boolean)
        && match record.get("transactionHash") {
            Some(Value::Null) => true,
            Some(value) => is_near_transaction_hash(value),
            None => false,
        }
        && nullable_bounded_field(record, "detail", 1_000)
}

fn is_conversation_trace_step(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && field_one_of(record, "kind", &["reasoning", "tool", "message"])
        && optional_field(record, "text", |value| is_bounded(value, TRACE_TEXT_LIMIT))
        && optional_field(record, "command", |value| is_bounded(value, TRACE_TEXT_LIMIT))
        && optional_field(record, "error", |value| is_bounded(value, TRACE_TEXT_LIMIT))
        && match record.get("recipientAgentIds") {
            Some(Value::Array(items)) => {
                items.len() <= MESSAGE_RECIPIENTS_LIMIT && items.iter().all(is_identifier)
            }
            Some(_) => false,
            None => true,
        }
        && map_bounded(record, "startedAt", TRACE_TIME_LIMIT)
        && nullable_bounded_field(record, "endedAt", TRACE_TIME_LIMIT)
        && matches!(record.get("failed"), None | Some(Value::Bool(true)))
}

fn is_conversation_turn_trace(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_bounded(record, "startedAt", TRACE_TIME_LIMIT)
        && nullable_bounded_field(record, "endedAt", TRACE_TIME_LIMIT)
        && record
            .get("steps")
            .and_then(Value::as_array)
            .is_some_and(|steps| {
                steps.len() <= TRACE_STEP_LIMIT && steps.iter().all(is_conversation_trace_step)
            })
        && optional_field(record, "tokens", safe_nonnegative_integer_value)
        && optional_field(record, "cachedInput", safe_nonnegative_integer_value)
        && match record.get("costUsd") {
            None | Some(Value::Null) => true,
            Some(value) => value
                .as_f64()
                .is_some_and(|number| number.is_finite() && number >= 0.0),
        }
}

pub fn is_conversation_message(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    map_identifier(record, "id")
        && map_string(record, "text")
        && map_bounded(record, "createdAt", 160)
        && field_one_of(record, "author", &["user", "assistant", "agent", "system"])
        && field_one_of(record, "status", &["streaming", "completed", "failed", "interrupted"])
        && optional_field(record, "turnId", is_identifier)
        && optional_field(record, "itemType", |value| {
            is_bounded(value, INPUT_IDENTIFIER_LIMIT)
        })
        && match record.get("source") {
            None => true,
            Some(value) => {
                field_one_of(record, "source", &["user", "assistant", "agent", "system", "routine"])
                    && value.is_string()
            }
        }
        && optional_field(record, "senderAgentId", is_identifier)
        && optional_field(record, "senderMember", is_conversation_message_sender)
        && match record.get("replyToMessageId") {
            None | Some(Value::Null) => true,
            Some(value) => is_identifier(value),
        }
        && match record.get("attachments") {
            None => true,
            Some(Value::Array(items)) => {
                items.len() <= ATTACHMENTS_LIMIT && items.iter().all(is_attachment_summary)
            }
            Some(_) => false,
        }
        && optional_field(record, "voiceRecording", is_attachment_summary)
        && optional_field(record, "delivery", is_conversation_delivery)
        && matches!(record.get("steered"), None | Some(Value::Bool(true)))
        && optional_field(record, "exchange", is_agent_exchange_summary)
        && match record.get("reaction") {
            None | Some(Value::Null) => true,
            Some(value) => is_message_reaction(value),
        }
        && match record.get("reactions") {
            None => true,
            Some(Value::Array(items)) => {
                items.len() <= TEAM_MEMBERS_LIMIT && items.iter().all(is_conversation_reaction)
            }
            Some(_) => false,
        }
        && optional_field(record, "routine", |value| {
            let Some(entry) = value.as_object() else {
                return false;
            };
            map_identifier(entry, "routineId")
                && map_identifier(entry, "runId")
                && map_bounded(entry, "name", ROUTINE_NAME_LIMIT)
                && map_bounded(entry, "scheduledFor", 160)
        })
        && optional_field(record, "imageGeneration", |value| {
            let Some(entry) = value.as_object() else {
                return false;
            };
            optional_field(entry, "prompt", Value::is_string)
                && map_string(entry, "resolution")
                && field_one_of(entry, "aspectRatio", &["square", "portrait", "landscape"])
                && optional_field(entry, "error", Value::is_string)
        })
        && optional_field(record, "videoGeneration", |value| {
            let Some(entry) = value.as_object() else {
                return false;
            };
            optional_field(entry, "prompt", Value::is_string)
                && field_one_of(entry, "aspectRatio", &["square", "portrait", "landscape"])
                && optional_field(entry, "durationSeconds", |duration| {
                    duration
                        .as_f64()
                        .is_some_and(|number| number.is_finite() && number > 0.0)
                })
                && optional_field(entry, "resolution", |resolution| {
                    is_bounded(resolution, 40)
                })
                && optional_field(entry, "error", Value::is_string)
        })
        && optional_field(record, "questionPrompt", is_conversation_question_prompt)
        && optional_field(record, "plan", is_conversation_plan)
        && optional_field(record, "subagents", is_conversation_subagents)
        && optional_field(record, "memoryChanges", is_conversation_memory_changes)
        && optional_field(record, "instructionsChange", is_agent_instructions_change)
        && optional_field(record, "skillSuggestion", is_conversation_skill_suggestion)
        && optional_field(record, "uiBlock", is_conversation_ui_block)
        && optional_field(record, "nearPayment", is_conversation_near_payment)
        && optional_field(record, "trace", is_conversation_turn_trace)
}

const LEGACY_MESSAGE_KEYS: [(&str, &str); 4] = [
    ("botId", "agentId"),
    ("recipientBotId", "recipientAgentId"),
    ("recipientBotIds", "recipientAgentIds"),
    ("senderBotId", "senderAgentId"),
];

fn to_current_keys(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(to_current_keys).collect()),
        Value::Object(record) => {
            let mut result = Map::new();
            for (key, entry) in record {
                let current = LEGACY_MESSAGE_KEYS
                    .iter()
                    .find(|(legacy, _)| *legacy == key.as_str())
                    .map(|(_, renamed)| *renamed)
                    .unwrap_or(key.as_str());
                if current != key.as_str() && record.contains_key(current) {
                    continue;
                }
                let converted = if key == "kind" && entry == &Value::String("bot".to_string()) {
                    Value::String("agent".to_string())
                } else {
                    to_current_keys(entry)
                };
                result.insert(current.to_string(), converted);
            }
            Value::Object(result)
        }
        _ => value.clone(),
    }
}

fn without_empty_reply_ids(value: Value) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    let empty_reply = record
        .get("replyToMessageId")
        .and_then(Value::as_str)
        .is_some_and(str::is_empty);
    if empty_reply {
        record.insert("replyToMessageId".to_string(), Value::Null);
    }
    let exchange_empty = record
        .get("exchange")
        .and_then(Value::as_object)
        .and_then(|exchange| exchange.get("replyToMessageId"))
        .and_then(Value::as_str)
        .is_some_and(str::is_empty);
    if exchange_empty
        && let Some(Value::Object(mut exchange)) = record.get("exchange").cloned()
    {
        exchange.insert("replyToMessageId".to_string(), Value::Null);
        record.insert("exchange".to_string(), Value::Object(exchange));
    }
    Value::Object(record)
}

fn routine_name_in_limit(name: &str, limit: usize) -> String {
    if js_len(name) <= limit {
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

fn with_routine_name_in_limit(value: Value, limit: usize) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    let Some(Value::Object(mut routine)) = record.get("routine").cloned() else {
        return Value::Object(record);
    };
    let Some(Value::String(name)) = routine.get("name").cloned() else {
        return Value::Object(record);
    };
    routine.insert(
        "name".to_string(),
        Value::String(routine_name_in_limit(&name, limit)),
    );
    record.insert("routine".to_string(), Value::Object(routine));
    Value::Object(record)
}

fn without_invalid_trace(value: Value) -> Value {
    let Value::Object(mut record) = value else {
        return value;
    };
    if record
        .get("trace")
        .is_some_and(|trace| !is_conversation_turn_trace(trace))
    {
        record.shift_remove("trace");
    }
    Value::Object(record)
}

pub fn current_conversation_message(value: &Value) -> Option<Value> {
    if let Some(record) = value.as_object()
        && !record.contains_key("senderBotId")
        && is_conversation_message(value)
    {
        return Some(value.clone());
    }
    converted_conversation_message(value)
}

pub fn converted_conversation_message(value: &Value) -> Option<Value> {
    let transformed = to_current_keys(value);
    let replies = without_empty_reply_ids(transformed);
    let truncated = with_routine_name_in_limit(replies, ROUTINE_NAME_LIMIT);
    let cleaned = without_invalid_trace(truncated);
    is_conversation_message(&cleaned).then_some(cleaned)
}

fn decode_current_message_text(text: &str) -> Result<Value, String> {
    let parsed: Value = serde_json::from_str(text).map_err(|_| invalid())?;
    current_conversation_message(&parsed).ok_or_else(invalid)
}

fn decode_conversation_file_search_page(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let limit = field_num(request, "limit").ok_or_else(invalid)?;
    let offset = field_num(request, "offset").ok_or_else(invalid)?;
    if !safe_nonnegative_integer(limit) || !safe_nonnegative_integer(offset) {
        return Err(invalid());
    }
    let mut prepared: Vec<(&Map<String, Value>, Value, bool)> = Vec::with_capacity(rows.len());
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let metadata_json = record
            .get("metadata_json")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let attachment: Value = serde_json::from_str(metadata_json).map_err(|_| invalid())?;
        let valid = is_attachment_summary(&attachment);
        prepared.push((record, attachment, valid));
    }
    let has_more = (prepared.len() as f64) > limit;
    let take = if limit > 0.0 {
        (limit as usize).min(prepared.len())
    } else {
        0
    };
    let mut results: Vec<Value> = Vec::new();
    for (record, attachment, valid) in prepared.into_iter().take(take) {
        if !valid {
            continue;
        }
        let agent_id = req_string(record, "agent_id")?;
        let message_id = req_string(record, "message_id")?;
        let created_at = req_string(record, "created_at")?;
        let mut entry = Map::new();
        entry.insert("agentId".to_string(), Value::String(agent_id));
        entry.insert("messageId".to_string(), Value::String(message_id));
        entry.insert("createdAt".to_string(), Value::String(created_at));
        entry.insert("attachment".to_string(), attachment);
        results.push(Value::Object(entry));
    }
    let next_cursor = if has_more {
        Value::String(encode_search_cursor(offset + limit)?)
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("results".to_string(), Value::Array(results));
    result.insert("nextCursor".to_string(), next_cursor);
    Ok(Value::Object(result))
}

fn message_search_page_rows(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let offset = field_num(request, "offset").ok_or_else(invalid)?;
    let total = match rows.first() {
        None => 0.0,
        Some(first) => {
            let record = first.as_object().ok_or_else(invalid)?;
            req_number(record, "count")?
                .as_f64()
                .ok_or_else(invalid)?
        }
    };
    let mut results: Vec<Value> = Vec::new();
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let Some(json) = record.get("message_json") else {
            return Err(invalid());
        };
        let Some(task_id) = record.get("task_id") else {
            return Err(invalid());
        };
        if !(json.is_null() || json.is_string()) {
            return Err(invalid());
        }
        if !(task_id.is_null() || task_id.is_string()) {
            return Err(invalid());
        }
        let message = if json.is_null() {
            None
        } else {
            Some(decode_current_message_text(json.as_str().ok_or_else(invalid)?)?)
        };
        if let Some(message) = message {
            let agent_id = req_string(record, "agent_id")?;
            let mut entry = Map::new();
            entry.insert("agentId".to_string(), Value::String(agent_id));
            entry.insert("message".to_string(), message);
            if let Value::String(task) = task_id {
                entry.insert("taskId".to_string(), Value::String(task.clone()));
            }
            results.push(Value::Object(entry));
        }
    }
    let next_offset = offset + results.len() as f64;
    let next_cursor = if next_offset < total {
        Value::String(encode_search_cursor(next_offset)?)
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("results".to_string(), Value::Array(results));
    result.insert(
        "total".to_string(),
        serde_json::to_value(total).map_err(|_| invalid())?,
    );
    result.insert("nextCursor".to_string(), next_cursor);
    Ok(Value::Object(result))
}

fn cq_op_empty_search_page() -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("results".to_string(), Value::Array(Vec::new()));
    out.insert("total".to_string(), Value::from(0));
    out.insert("nextCursor".to_string(), Value::Null);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cq_op_page_cursor_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("version2") {
        "alreadyV2"
    } else if flag("rowFound") {
        "fromRow"
    } else {
        "fromCursor"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "groupStart".to_string(),
        record
            .get("groupStart")
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    out.insert(
        "groupFirst".to_string(),
        record
            .get("groupFirst")
            .and_then(Value::as_f64)
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    out.insert(
        "groupId".to_string(),
        record
            .get("groupId")
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    out.insert(
        "turnRank".to_string(),
        record
            .get("turnRank")
            .and_then(Value::as_f64)
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cq_op_rows_before_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let found = record.get("rowFound") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert(
        "count".to_string(),
        if found {
            record
                .get("countValue")
                .and_then(Value::as_f64)
                .map(Value::from)
                .unwrap_or(Value::from(0))
        } else {
            Value::from(0)
        },
    );
    out.insert(
        "oldestAt".to_string(),
        if found {
            record
                .get("oldestAt")
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "rowsBeforeDecision" => cq_op_rows_before_decision(&request),
        "pageCursorDecision" => cq_op_page_cursor_decision(&request),
        "emptySearchPage" => cq_op_empty_search_page(),
        "wholeGroups" => whole_groups(&request),
        "olderPageCap" => older_page_cap(&request),
        "pageRows" => page_rows(&request),
        "pageLimit" => {
            let value = field_num(&request, "value").ok_or_else(invalid)?;
            let limit = page_limit_value(value)?;
            number_result(serde_json::Number::from_f64(limit).ok_or_else(invalid)?)
        }
        "rowCursor" => {
            let row = request
                .get("row")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("cursor".to_string(), Value::Object(row_cursor_value(row)?));
            Ok(Value::Object(result))
        }
        "pageKeyValues" => {
            let cursor = request
                .get("cursor")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let values = vec![
                Value::String(cursor_field_string(cursor, "groupStart")?),
                Value::Number(cursor_field_int(cursor, "groupFirst")?),
                Value::String(cursor_field_string(cursor, "groupId")?),
                Value::Number(cursor_field_int(cursor, "turnRank")?),
                Value::String(cursor_field_string(cursor, "createdAt")?),
                Value::Number(cursor_field_int(cursor, "ordinal")?),
                Value::String(cursor_field_string(cursor, "messageId")?),
            ];
            let mut result = Map::new();
            result.insert("values".to_string(), Value::Array(values));
            Ok(Value::Object(result))
        }
        "encodePageCursor" => {
            let cursor = request.get("cursor").ok_or_else(invalid)?;
            if !cursor.is_object() {
                return Err(invalid());
            }
            let json = serde_json::to_string(cursor).map_err(|_| invalid())?;
            string_result(b64url_encode(json.as_bytes()))
        }
        "decodeCursor" => {
            let text = field_str(&request, "value").ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert(
                "cursor".to_string(),
                Value::Object(decode_page_cursor(text)?),
            );
            Ok(Value::Object(result))
        }
        "markerFilter" => marker_filter(&request),
        "prepareFileSearch" => prepare_file_search(&request),
        "prepareConversationFileSearch" => prepare_conversation_file_search(&request),
        "decodeFileSearchPage" => decode_file_search_page(&request),
        "decodeConversationFileSearchPage" => decode_conversation_file_search_page(&request),
        "messageSearchPageRows" => message_search_page_rows(&request),
        "normalizeSearchQuery" => {
            let query = field_str(&request, "query").ok_or_else(invalid)?;
            string_result(normalize_search_query(query))
        }
        "searchTermCanUseIndex" => {
            let normalized = field_str(&request, "normalized").ok_or_else(invalid)?;
            let longest = longest_term(normalized);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(longest.chars().count() >= 3),
            );
            Ok(Value::Object(result))
        }
        "escapeLike" => {
            let value = field_str(&request, "value").ok_or_else(invalid)?;
            string_result(escape_like(value))
        }
        "agentExclusion" => {
            let ids = request
                .get("ids")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut result = Map::new();
            if ids.is_empty() {
                result.insert("sql".to_string(), Value::String(String::new()));
                result.insert("parameters".to_string(), Value::Array(Vec::new()));
            } else {
                for id in ids {
                    if !id.is_string() {
                        return Err(invalid());
                    }
                }
                result.insert(
                    "sql".to_string(),
                    Value::String(
                        "AND thread.agent_id NOT IN (SELECT value FROM json_each(?))".to_string(),
                    ),
                );
                result.insert(
                    "parameters".to_string(),
                    Value::Array(vec![Value::String(
                        serde_json::to_string(&Value::Array(ids.clone())).map_err(|_| invalid())?,
                    )]),
                );
            }
            Ok(Value::Object(result))
        }
        "encodeSearchCursor" => {
            let offset = field_num(&request, "offset").ok_or_else(invalid)?;
            string_result(encode_search_cursor(offset)?)
        }
        "decodeSearchCursor" => {
            let text = field_str(&request, "value").ok_or_else(invalid)?;
            let offset = decode_search_offset(text)?;
            number_result(Number::from_f64(offset).ok_or_else(invalid)?)
        }
        "longestSearchTerm" => {
            let normalized = field_str(&request, "normalized").ok_or_else(invalid)?;
            let longest = normalized.split(' ').fold("", |best, term| {
                if term.encode_utf16().count() > best.encode_utf16().count() {
                    term
                } else {
                    best
                }
            });
            string_result(longest.to_string())
        }
        "messageSearchSql" => {
            let normalized = field_str(&request, "normalized").ok_or_else(invalid)?;
            let pattern = field_str(&request, "pattern").ok_or_else(invalid)?;
            let longest_term_pattern =
                field_str(&request, "longestTermPattern").ok_or_else(invalid)?;
            let longest_term = field_str(&request, "longestTerm").ok_or_else(invalid)?;
            let agent_id = field_str(&request, "agentId");
            let limit = request.get("limit").cloned().ok_or_else(invalid)?;
            let offset = request.get("offset").cloned().ok_or_else(invalid)?;
            let use_index = request
                .get("useIndex")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let include_side = request
                .get("includeSideThreads")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let check_live = request
                .get("checkLive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let excluded_ids: Vec<String> = request
                .get("excludedAgentIds")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, String>>()?;
            let collapse_fn = field_str(&request, "collapseFunction").ok_or_else(invalid)?;
            let live_fn = field_str(&request, "liveFunction").ok_or_else(invalid)?;
            let check_every = request
                .get("checkEveryRows")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            let routine_quiet = field_str(&request, "routineQuietType").ok_or_else(invalid)?;
            let agent_welcome = field_str(&request, "agentWelcomeType").ok_or_else(invalid)?;
            let channel_resume = field_str(&request, "channelResumeType").ok_or_else(invalid)?;
            let skill_prefix = field_str(&request, "skillPrefix").ok_or_else(invalid)?;
            let routine_prefix = field_str(&request, "routinePrefix").ok_or_else(invalid)?;
            let routine_run_prefix = field_str(&request, "routineRunPrefix").ok_or_else(invalid)?;
            let hosted_prefix = field_str(&request, "hostedPrefix").ok_or_else(invalid)?;
            let marketplace_prefix =
                field_str(&request, "marketplacePrefix").ok_or_else(invalid)?;
            let setting_link_prefix =
                field_str(&request, "settingLinkPrefix").ok_or_else(invalid)?;
            let terms: Vec<&str> = normalized.split(' ').collect();
            let fts_phrase = if use_index {
                format!("\"{}\"", longest_term.replace('"', "\"\""))
            } else {
                String::new()
            };
            let fts_join = if use_index {
                "JOIN thread_message_search_map fts_map\n           ON fts_map.thread_id = message.thread_id AND fts_map.message_id = message.message_id\n         JOIN thread_message_search\n           ON thread_message_search.rowid = fts_map.search_rowid"
            } else {
                ""
            };
            let fts_filter = if use_index {
                "thread_message_search.text MATCH ? AND "
            } else {
                ""
            };
            let stored_text = "json_extract(message.message_json, '$.text')";
            let text_match = format!("LOWER({stored_text}) LIKE ? ESCAPE '\\'");
            let text_filter = if terms.len() > 1 {
                format!(
                    "{fts_filter}{text_match} AND LOWER({collapse_fn}({stored_text})) LIKE ? ESCAPE '\\'"
                )
            } else {
                format!("{fts_filter}{text_match}")
            };
            let mut parameters: Vec<Value> = Vec::new();
            if use_index {
                parameters.push(Value::String(fts_phrase));
            }
            if terms.len() > 1 {
                parameters.push(Value::String(longest_term_pattern.to_string()));
            }
            parameters.push(Value::String(pattern.to_string()));
            let exclusion_sql = if excluded_ids.is_empty() {
                ""
            } else {
                "AND thread.agent_id NOT IN (SELECT value FROM json_each(?))"
            };
            if let Some(agent_id) = agent_id {
                parameters.push(Value::String(agent_id.to_string()));
            }
            if !excluded_ids.is_empty() {
                parameters.push(Value::String(
                    serde_json::to_string(&excluded_ids).map_err(|_| invalid())?,
                ));
            }
            parameters.push(limit);
            parameters.push(offset);
            let filter = format!(
                "{} {exclusion_sql}",
                if agent_id.is_some() {
                    "AND thread.agent_id = ?"
                } else {
                    ""
                }
            );
            let live_check = if check_live {
                format!("(message.rowid % {check_every} != 0 OR {live_fn}(message.rowid)) AND ")
            } else {
                String::new()
            };
            let side_exclusion = if include_side {
                "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads WHERE archived_at IS NOT NULL)"
            } else {
                "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)"
            };
            let sql = format!(
                "WITH matches AS MATERIALIZED (\n             SELECT message.rowid AS message_rowid, thread.agent_id, message.created_at, message.ordinal, message.message_id\n             FROM projection_thread_messages message\n             {fts_join}\n             JOIN projection_threads thread ON thread.thread_id = message.thread_id\n             WHERE {live_check}{text_filter}\n               AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n               AND COALESCE(message.item_type, '') NOT IN ('commentary', '{routine_quiet}', '{agent_welcome}', '{channel_resume}')\n               AND COALESCE(message.item_type, '') NOT LIKE '{skill_prefix}%' AND COALESCE(message.item_type, '') NOT LIKE '{routine_prefix}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{routine_run_prefix}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{hosted_prefix}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{marketplace_prefix}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{setting_link_prefix}%'\n               AND json_extract(message.message_json, '$.routine') IS NULL\n               {side_exclusion}\n               {filter}\n           )\n           SELECT counted.count, page.agent_id, message.message_json,\n             COALESCE(side.legacy_task_id, side.thread_id) AS task_id\n           FROM (SELECT COUNT(*) AS count FROM matches) counted\n           LEFT JOIN (\n             SELECT * FROM matches\n             ORDER BY created_at DESC, ordinal DESC, message_id DESC\n             LIMIT ? OFFSET ?\n           ) page\n           LEFT JOIN projection_thread_messages message ON message.rowid = page.message_rowid\n           LEFT JOIN projection_agent_threads side ON side.thread_id = message.thread_id\n           ORDER BY page.created_at DESC, page.ordinal DESC, page.message_id DESC"
            );
            let mut result = Map::new();
            result.insert("sql".to_string(), Value::String(sql));
            result.insert("parameters".to_string(), Value::Array(parameters));
            Ok(Value::Object(result))
        }
        "messageSearchPage" => message_search_page(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_queries_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_conversation_queries_next(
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
