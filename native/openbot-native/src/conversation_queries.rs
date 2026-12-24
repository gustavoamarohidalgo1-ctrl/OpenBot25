use serde_json::{Map, Number, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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
        if ch.is_ascii_whitespace() || ch == '=' {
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
    if !is_integer(offset) || !(0.0..=9_007_199_254_740_991.0).contains(&offset) {
        return Err(invalid());
    }
    let json = format!("{{\"version\":1,\"offset\":{}}}", offset as i64);
    Ok(b64url_encode(json.as_bytes()))
}

fn whole_groups(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let target = field_num(request, "target").ok_or_else(invalid)?;
    let cap = field_num(request, "cap").ok_or_else(invalid)?;
    let group_id = |index: usize| -> Result<String, String> {
        let row = rows.get(index).and_then(Value::as_object);
        match row {
            Some(record) => req_string(record, "group_id"),
            None => Err(invalid()),
        }
    };
    let mut taken: Vec<Value> = Vec::new();
    let mut start = 0usize;
    while start < rows.len() && (taken.len() as f64) < target {
        let current_group = group_id(start)?;
        let mut end = start + 1;
        while end < rows.len() && group_id(end)? == current_group {
            end += 1;
        }
        if (end as f64) > cap {
            if taken.is_empty() {
                let count = if cap.is_finite() && cap > 0.0 {
                    (cap as usize).min(rows.len())
                } else {
                    0
                };
                taken.extend(rows[..count].iter().cloned());
            }
            break;
        }
        taken.extend(rows[start..end].iter().cloned());
        start = end;
    }
    let mut result = Map::new();
    result.insert("rows".to_string(), Value::Array(taken));
    Ok(Value::Object(result))
}

fn page_limit_value(value: f64) -> Result<f64, String> {
    if !is_integer(value) || value < 1.0 {
        return Err(invalid());
    }
    Ok(value.min(100.0))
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
        Value::Number(req_number(record, "group_first")?),
    );
    out.insert(
        "groupId".to_string(),
        Value::String(req_string(record, "group_id")?),
    );
    out.insert(
        "turnRank".to_string(),
        Value::Number(req_number(record, "turn_rank")?),
    );
    out.insert(
        "createdAt".to_string(),
        Value::String(req_string(record, "created_at")?),
    );
    out.insert(
        "ordinal".to_string(),
        Value::Number(req_number(record, "ordinal")?),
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
        field_str(constants, key)
            .map(str::to_string)
            .ok_or_else(invalid)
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

fn prepare_file_search(request: &Value) -> Result<Value, String> {
    let normalized = field_str(request, "normalized").ok_or_else(invalid)?;
    let limit = page_limit_value(field_num(request, "requestedLimit").ok_or_else(invalid)?)?;
    let offset = field_num(request, "offset").ok_or_else(invalid)?;
    let thread_id = "substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)";
    let message_id = "substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)";
    let lowercase_fn = field_str(request, "lowercaseFunction").ok_or_else(invalid)?;
    let collapse_fn = field_str(request, "collapseFunction").ok_or_else(invalid)?;
    let name_filter = if normalized.is_empty() {
        String::new()
    } else {
        format!("AND {lowercase_fn}({collapse_fn}(attachment.name)) LIKE ? ESCAPE '\\'")
    };
    let exclusion_sql = field_str(request, "exclusionSql").ok_or_else(invalid)?;
    let side_exclusion = field_str(request, "sideThreadExclusion").ok_or_else(invalid)?;
    let sql = format!(
        "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json\n           FROM projection_attachments attachment\n           JOIN projection_threads thread ON thread.thread_id = {thread_id}\n           JOIN projection_thread_messages message\n             ON message.thread_id = thread.thread_id AND message.message_id = {message_id}\n           WHERE attachment.owner_kind = 'thread-message'\n             AND instr(attachment.owner_id, ':') > 1\n             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n             {name_filter}\n             {exclusion_sql}\n             {side_exclusion}\n           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC\n           LIMIT ? OFFSET ?"
    );
    let mut parameters: Vec<Value> = Vec::new();
    if !normalized.is_empty() {
        let escaped = field_str(request, "escaped").ok_or_else(invalid)?;
        parameters.push(Value::String(format!("%{escaped}%")));
    }
    if let Some(items) = request.get("exclusionParameters").and_then(Value::as_array) {
        parameters.extend(items.iter().cloned());
    }
    let mut result = Map::new();
    result.insert("sql".to_string(), Value::String(sql));
    result.insert("parameters".to_string(), Value::Array(parameters));
    result.insert(
        "limit".to_string(),
        serde_json::to_value(limit).map_err(|_| invalid())?,
    );
    result.insert(
        "offset".to_string(),
        serde_json::to_value(offset).map_err(|_| invalid())?,
    );
    Ok(Value::Object(result))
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
    for row in &rows[..take] {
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
            req_number(record, "count")?.as_f64().ok_or_else(invalid)?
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

fn empty_search_page() -> Value {
    let mut out = Map::new();
    out.insert("results".to_string(), Value::Array(Vec::new()));
    out.insert("total".to_string(), Value::from(0));
    out.insert("nextCursor".to_string(), Value::Null);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Value::Object(result)
}

fn page_cursor_decision(request: &Value) -> Value {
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
    Value::Object(result)
}

fn rows_before_decision(request: &Value) -> Value {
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
                .unwrap_or_else(|| Value::from(0))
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
    Value::Object(result)
}

fn run_request(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "rowsBeforeDecision" => Ok(rows_before_decision(&request)),
        "pageCursorDecision" => Ok(page_cursor_decision(&request)),
        "emptySearchPage" => Ok(empty_search_page()),
        "wholeGroups" => whole_groups(&request),
        "pageLimit" => {
            let value = field_num(&request, "value").ok_or_else(invalid)?;
            let limit = page_limit_value(value)?;
            number_result(Number::from_f64(limit).ok_or_else(invalid)?)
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
        "decodeFileSearchPage" => decode_file_search_page(&request),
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
            let bytes = b64url_decode(text)?;
            let decoded = String::from_utf8_lossy(&bytes);
            let parsed: Value = serde_json::from_str(&decoded).map_err(|_| invalid())?;
            let record = parsed.as_object().ok_or_else(invalid)?;
            let version_ok = matches!(record.get("version"), Some(Value::Number(n)) if n.as_f64() == Some(1.0));
            let offset = record
                .get("offset")
                .and_then(Value::as_f64)
                .filter(|value| is_integer(*value) && (0.0..=9_007_199_254_740_991.0).contains(value))
                .ok_or_else(invalid)?;
            if !version_ok {
                return Err(invalid());
            }
            number_result(Number::from_f64(offset).ok_or_else(invalid)?)
        }
        "longestSearchTerm" => {
            let normalized = field_str(&request, "normalized").ok_or_else(invalid)?;
            string_result(longest_term(normalized).to_string())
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
            let marketplace_prefix = field_str(&request, "marketplacePrefix").ok_or_else(invalid)?;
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
pub unsafe extern "C" fn openbot_native_conversation_queries_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run_request(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run_request;
    use serde_json::json;

    #[test]
    fn roundtrips_page_and_search_cursors_and_groups() {
        let encoded = run_request(json!({
            "op": "encodePageCursor",
            "cursor": {
                "version": 2,
                "groupStart": "2026-01-01T00:00:00Z",
                "groupFirst": 1,
                "groupId": "turn:t-café",
                "turnRank": 0,
                "createdAt": "2026-01-01T00:00:00Z",
                "ordinal": 1,
                "messageId": "m1"
            }
        }))
        .expect("encodePageCursor");
        let decoded = run_request(json!({
            "op": "decodeCursor",
            "value": encoded["value"]
        }))
        .expect("decodeCursor");
        assert_eq!(decoded["cursor"]["groupId"], "turn:t-café");

        let sc = run_request(json!({ "op": "encodeSearchCursor", "offset": 40 })).expect("encode");
        let sc_dec = run_request(json!({ "op": "decodeSearchCursor", "value": sc["value"] }))
            .expect("decode");
        assert_eq!(sc_dec["value"], 40.0);

        let grouped = run_request(json!({
            "op": "wholeGroups",
            "rows": [
                { "group_id": "g1", "id": 1 },
                { "group_id": "g1", "id": 2 },
                { "group_id": "g2", "id": 3 }
            ],
            "target": 1,
            "cap": 5
        }))
        .expect("wholeGroups");
        assert_eq!(grouped["rows"].as_array().expect("rows").len(), 2);
    }

    #[test]
    fn builds_search_queries_and_pages_with_utf8() {
        let norm = run_request(json!({
            "op": "normalizeSearchQuery",
            "query": "  Hola\u{00A0}\u{00A0}Café  "
        }))
        .expect("normalize");
        assert_eq!(norm["value"], "hola café");

        let can_idx = run_request(json!({
            "op": "searchTermCanUseIndex",
            "normalized": "a café"
        }))
        .expect("index");
        assert_eq!(can_idx["value"], true);

        let escaped = run_request(json!({
            "op": "escapeLike",
            "value": "50%_test\\ok"
        }))
        .expect("escapeLike");
        assert_eq!(escaped["value"], "50\\%\\_test\\\\ok");

        let sql = run_request(json!({
            "op": "messageSearchSql",
            "normalized": "hola café",
            "pattern": "%hola café%",
            "longestTermPattern": "%café%",
            "longestTerm": "café",
            "agentId": "a1",
            "limit": 20,
            "offset": 0,
            "useIndex": true,
            "includeSideThreads": false,
            "checkLive": false,
            "excludedAgentIds": ["a2"],
            "collapseFunction": "collapse_ws",
            "liveFunction": "check_live",
            "checkEveryRows": 64,
            "routineQuietType": "rq",
            "agentWelcomeType": "aw",
            "channelResumeType": "cr",
            "skillPrefix": "sk:",
            "routinePrefix": "rt:",
            "routineRunPrefix": "rr:",
            "hostedPrefix": "hs:",
            "marketplacePrefix": "mp:",
            "settingLinkPrefix": "sl:"
        }))
        .expect("messageSearchSql");
        assert!(sql["sql"].as_str().expect("sql").contains("MATCH ?"));
        assert_eq!(sql["parameters"].as_array().expect("params").len(), 7);
    }
}
