use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const SIDE_THREAD_EXCLUSION: &str = "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)";
const ARCHIVED_SIDE_THREAD_EXCLUSION: &str = "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads WHERE archived_at IS NOT NULL)";
const SEARCH_LIVE_CHECK_EVERY_ROWS: usize = 256;
const INVALID_CURSOR: &str = "The conversation search cursor is invalid.";

fn normalize_query(query: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in query.chars() {
        if ch.is_whitespace() || ch == '\u{feff}' {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts.join(" ").to_lowercase()
}

fn longest_search_term(normalized: &str) -> &str {
    let mut longest = "";
    let mut longest_len = 0;
    for term in normalized.split(' ') {
        let len = term.encode_utf16().count();
        if len > longest_len {
            longest = term;
            longest_len = len;
        }
    }
    longest
}

fn search_term_can_use_index(normalized: &str) -> bool {
    longest_search_term(normalized).chars().count() >= 3
}

fn escape_like(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn agent_exclusion(ids: &[String]) -> (String, Vec<Value>) {
    if ids.is_empty() {
        return (String::new(), Vec::new());
    }
    (
        "AND thread.agent_id NOT IN (SELECT value FROM json_each(?))".to_string(),
        vec![Value::String(serde_json::to_string(ids).unwrap_or_default())],
    )
}

fn base64url_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        }
    }
    out
}

fn base64url_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        .collect();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    for chunk in bytes.chunks(4) {
        let v0 = base64url_val(chunk[0])? as u32;
        let v1 = base64url_val(chunk[1])? as u32;
        out.push(((v0 << 2) | (v1 >> 4)) as u8);
        if chunk.len() >= 3 {
            let v2 = base64url_val(chunk[2])? as u32;
            out.push((((v1 & 0x0f) << 4) | (v2 >> 2)) as u8);
            if chunk.len() == 4 {
                let v3 = base64url_val(chunk[3])? as u32;
                out.push((((v2 & 0x03) << 6) | v3) as u8);
            }
        }
    }
    Some(out)
}

fn encode_cursor(offset: &Value) -> String {
    let text = format!("{{\"version\":1,\"offset\":{offset}}}");
    base64url_encode(text.as_bytes())
}

fn decode_cursor(value: &str) -> Result<i64, &'static str> {
    let bytes = base64url_decode(value).ok_or(INVALID_CURSOR)?;
    let text = String::from_utf8_lossy(&bytes);
    let parsed: Value = serde_json::from_str(&text).map_err(|_| INVALID_CURSOR)?;
    if !parsed.is_object() {
        return Err(INVALID_CURSOR);
    }
    if parsed.get("version").and_then(Value::as_f64) != Some(1.0) {
        return Err(INVALID_CURSOR);
    }
    let offset = parsed
        .get("offset")
        .and_then(Value::as_f64)
        .ok_or(INVALID_CURSOR)?;
    if offset.fract() != 0.0 || offset < 0.0 || offset.abs() > 9_007_199_254_740_991.0 {
        return Err(INVALID_CURSOR);
    }
    Ok(offset as i64)
}

fn plan_query(request: &Value) -> Option<(String, Vec<Value>)> {
    let plan = request.get("plan")?.as_object()?;
    let normalized = plan.get("normalized")?.as_str()?;
    let agent_id = plan.get("agentId").and_then(Value::as_str);
    let limit = plan.get("limit")?.clone();
    let offset = plan.get("offset")?.clone();
    let include_side_threads = plan
        .get("includeSideThreads")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let excluded_agent_ids: Vec<String> = plan
        .get("excludedAgentIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let use_index = plan.get("useIndex").and_then(Value::as_bool).unwrap_or(false);
    let check_live = request
        .get("checkLive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let items = request.get("itemTypes")?.as_object()?;
    let collapse_function = request.get("collapseFunction")?.as_str()?;
    let search_live_function = request.get("searchLiveFunction")?.as_str()?;

    let pattern = format!("%{}%", escape_like(normalized));
    let stored_text = "json_extract(message.message_json, '$.text')";
    let text_match = format!("LOWER({stored_text}) LIKE ? ESCAPE '\\'");
    let terms: Vec<&str> = normalized.split(' ').collect();
    let longest_term = longest_search_term(normalized);
    let fts_phrase = if use_index {
        Some(format!("\"{}\"", longest_term.replace('"', "\"\"")))
    } else {
        None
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
    let text_filter = if terms.len() > 1 {
        format!("{fts_filter}{text_match} AND LOWER({collapse_function}({stored_text})) LIKE ? ESCAPE '\\'")
    } else {
        format!("{fts_filter}{text_match}")
    };
    let mut parameters: Vec<Value> = Vec::new();
    if let Some(phrase) = fts_phrase {
        parameters.push(Value::String(phrase));
    }
    if terms.len() > 1 {
        parameters.push(Value::String(format!("%{}%", escape_like(longest_term))));
    }
    parameters.push(Value::String(pattern));
    let (exclusion_sql, exclusion_parameters) = agent_exclusion(&excluded_agent_ids);
    let filter = format!(
        "{} {}",
        if agent_id.is_some() { "AND thread.agent_id = ?" } else { "" },
        exclusion_sql
    );
    let live_check = if check_live {
        format!("(message.rowid % {SEARCH_LIVE_CHECK_EVERY_ROWS} != 0 OR {search_live_function}(message.rowid)) AND ")
    } else {
        String::new()
    };
    if let Some(id) = agent_id {
        parameters.push(Value::String(id.to_string()));
    }
    parameters.extend(exclusion_parameters);
    parameters.push(limit);
    parameters.push(offset);

    let item = |key: &str| items.get(key).and_then(Value::as_str);
    let exclusion = if include_side_threads {
        ARCHIVED_SIDE_THREAD_EXCLUSION
    } else {
        SIDE_THREAD_EXCLUSION
    };
    let sql = format!(
        "WITH matches AS MATERIALIZED (\n             SELECT message.rowid AS message_rowid, thread.agent_id, message.created_at, message.ordinal, message.message_id\n             FROM projection_thread_messages message\n             {fts_join}\n             JOIN projection_threads thread ON thread.thread_id = message.thread_id\n             WHERE {live_check}{text_filter}\n               AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n               AND COALESCE(message.item_type, '') NOT IN ('commentary', '{}', '{}', '{}')\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%' AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND json_extract(message.message_json, '$.routine') IS NULL\n               {exclusion}\n               {filter}\n           )\n           SELECT counted.count, page.agent_id, message.message_json,\n             COALESCE(side.legacy_task_id, side.thread_id) AS task_id\n           FROM (SELECT COUNT(*) AS count FROM matches) counted\n           LEFT JOIN (\n             SELECT * FROM matches\n             ORDER BY created_at DESC, ordinal DESC, message_id DESC\n             LIMIT ? OFFSET ?\n           ) page\n           LEFT JOIN projection_thread_messages message ON message.rowid = page.message_rowid\n           LEFT JOIN projection_agent_threads side ON side.thread_id = message.thread_id\n           ORDER BY page.created_at DESC, page.ordinal DESC, page.message_id DESC",
        item("quiet")?,
        item("welcome")?,
        item("resume")?,
        item("skillPrefix")?,
        item("routinePrefix")?,
        item("routineRunPrefix")?,
        item("hostedPrefix")?,
        item("marketplacePrefix")?,
        item("settingLinkPrefix")?,
    );
    Some((sql, parameters))
}

fn run_plan_query(request: &Value) -> Option<Value> {
    plan_query(request).map(|(sql, parameters)| json!({ "kind": "query", "sql": sql, "parameters": parameters }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("kind")?.as_str()? {
        "plan-query" => run_plan_query(request),
        "messageSearchQuery" => {
            plan_query(request).map(|(sql, parameters)| json!({ "sql": sql, "parameters": parameters }))
        }
        "normalize-query" => Some(json!({
            "kind": "text",
            "text": normalize_query(request.get("text")?.as_str()?)
        })),
        "normalizeSearchQuery" => Some(Value::String(normalize_query(request.get("text")?.as_str()?))),
        "search-term-can-use-index" => Some(json!({
            "kind": "flag",
            "value": search_term_can_use_index(request.get("text")?.as_str()?)
        })),
        "searchTermUsable" => Some(Value::Bool(search_term_can_use_index(
            request.get("text")?.as_str()?,
        ))),
        "escape-like" => Some(json!({
            "kind": "text",
            "text": escape_like(request.get("text")?.as_str()?)
        })),
        "escapeLikeValue" => Some(Value::String(escape_like(request.get("text")?.as_str()?))),
        "agent-exclusion" => {
            let ids = string_ids(request)?;
            let (sql, parameters) = agent_exclusion(&ids);
            Some(json!({ "kind": "exclusion", "sql": sql, "parameters": parameters }))
        }
        "agentExclusionQuery" => {
            let ids = string_ids(request)?;
            let (sql, parameters) = agent_exclusion(&ids);
            Some(json!({ "sql": sql, "parameters": parameters }))
        }
        "encode-cursor" => Some(json!({
            "kind": "cursor",
            "cursor": encode_cursor(request.get("offset")?)
        })),
        "encodeSearchOffset" => Some(Value::String(encode_cursor(request.get("offset")?))),
        "decode-cursor" => {
            let value = request.get("value")?.as_str()?;
            match decode_cursor(value) {
                Ok(offset) => Some(json!({ "kind": "offset", "offset": offset })),
                Err(message) => Some(json!({ "kind": "failed", "message": message })),
            }
        }
        "decodeSearchOffset" => {
            let value = request.get("value")?.as_str()?;
            Some(match decode_cursor(value) {
                Ok(offset) => json!({ "offset": offset }),
                Err(message) => json!({ "error": message }),
            })
        }
        _ => None,
    }
}

fn string_ids(request: &Value) -> Option<Vec<String>> {
    request
        .get("ids")?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_string))
        .collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_conversation_search_plan_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_queries_and_escapes_like_wildcards() {
        assert_eq!(
            handle(&json!({ "kind": "normalize-query", "text": "  Hola   Café\tÑ  " })).unwrap(),
            json!({ "kind": "text", "text": "hola café ñ" })
        );
        assert_eq!(
            handle(&json!({ "kind": "escape-like", "text": "100%_ok\\x" })).unwrap(),
            json!({ "kind": "text", "text": "100\\%\\_ok\\\\x" })
        );
        assert_eq!(
            handle(&json!({ "kind": "search-term-can-use-index", "text": "ab cde" })).unwrap(),
            json!({ "kind": "flag", "value": true })
        );
    }

    #[test]
    fn roundtrips_search_cursors_and_rejects_invalid_ones() {
        let encoded = handle(&json!({ "kind": "encode-cursor", "offset": 42 })).unwrap();
        let cursor = encoded["cursor"].as_str().unwrap();
        assert_eq!(
            handle(&json!({ "kind": "decode-cursor", "value": cursor })).unwrap(),
            json!({ "kind": "offset", "offset": 42 })
        );
        assert_eq!(
            handle(&json!({ "kind": "decode-cursor", "value": "not-valid!" })).unwrap(),
            json!({ "kind": "failed", "message": INVALID_CURSOR })
        );
    }

    #[test]
    fn builds_agent_exclusion_and_fts_search_query() {
        let exclusion = handle(&json!({ "kind": "agent-exclusion", "ids": ["a1", "a2"] })).unwrap();
        assert_eq!(exclusion["parameters"], json!(["[\"a1\",\"a2\"]"]));
        let planned = handle(&json!({
            "kind": "plan-query",
            "plan": {
                "normalized": "hello world",
                "agentId": "a1",
                "limit": 20,
                "offset": 0,
                "includeSideThreads": false,
                "excludedAgentIds": [],
                "useIndex": true
            },
            "checkLive": true,
            "itemTypes": {
                "quiet": "q",
                "welcome": "w",
                "resume": "r",
                "skillPrefix": "s:",
                "routinePrefix": "rt:",
                "routineRunPrefix": "rr:",
                "hostedPrefix": "h:",
                "marketplacePrefix": "m:",
                "settingLinkPrefix": "sl:"
            },
            "collapseFunction": "openbot_collapse_whitespace",
            "searchLiveFunction": "openbot_search_live"
        }))
        .unwrap();
        assert!(planned["sql"].as_str().unwrap().contains("thread_message_search.text MATCH ?"));
        assert_eq!(planned["parameters"].as_array().unwrap().len(), 6);
    }
}
