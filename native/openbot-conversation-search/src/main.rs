use openbot_sql::{DEADLINE_MS, install_deadline, open_read_only, query_json};
use rusqlite::functions::FunctionFlags;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Request {
    Search(SearchRequest),
    Close,
    PlanQuery(Box<PlanQueryRequest>),
    NormalizeQuery(TextRequest),
    SearchTermCanUseIndex(TextRequest),
    EscapeLike(TextRequest),
    AgentExclusion(AgentExclusionRequest),
    EncodeCursor(CursorEncodeRequest),
    DecodeCursor(CursorDecodeRequest),
}

#[derive(Deserialize)]
struct TextRequest {
    id: u64,
    text: String,
}

#[derive(Deserialize)]
struct AgentExclusionRequest {
    id: u64,
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct CursorEncodeRequest {
    id: u64,
    offset: Value,
}

#[derive(Deserialize)]
struct CursorDecodeRequest {
    id: u64,
    value: String,
}

#[derive(Deserialize)]
struct ItemTypes {
    quiet: String,
    welcome: String,
    resume: String,
    #[serde(rename = "skillPrefix")]
    skill_prefix: String,
    #[serde(rename = "routinePrefix")]
    routine_prefix: String,
    #[serde(rename = "routineRunPrefix")]
    routine_run_prefix: String,
    #[serde(rename = "hostedPrefix")]
    hosted_prefix: String,
    #[serde(rename = "marketplacePrefix")]
    marketplace_prefix: String,
    #[serde(rename = "settingLinkPrefix")]
    setting_link_prefix: String,
}

#[derive(Deserialize)]
struct PlanParams {
    normalized: String,
    #[serde(rename = "agentId", default)]
    agent_id: Option<String>,
    limit: Value,
    offset: Value,
    #[serde(rename = "includeSideThreads", default)]
    include_side_threads: bool,
    #[serde(rename = "excludedAgentIds", default)]
    excluded_agent_ids: Vec<String>,
    #[serde(rename = "useIndex", default)]
    use_index: bool,
}

#[derive(Deserialize)]
struct PlanQueryRequest {
    id: u64,
    plan: PlanParams,
    #[serde(rename = "checkLive", default)]
    check_live: bool,
    #[serde(rename = "itemTypes")]
    item_types: ItemTypes,
    #[serde(rename = "collapseFunction")]
    collapse_function: String,
    #[serde(rename = "searchLiveFunction")]
    search_live_function: String,
}

#[derive(Deserialize)]
struct SearchRequest {
    id: u64,
    #[serde(rename = "databasePath")]
    database_path: String,
    sql: String,
    parameters: Vec<Value>,
}

#[derive(Default)]
struct Service {
    cached: Option<(String, Connection)>,
}

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'..='\u{000d}'
            | '\u{0020}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn collapse_whitespace(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_space = false;
    for character in value.chars() {
        if is_js_space(character) {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(character);
            in_space = false;
        }
    }
    out
}

impl Service {
    fn connection(&mut self, database_path: &str) -> Result<&Connection, String> {
        let current = self
            .cached
            .as_ref()
            .is_some_and(|(cached, _)| cached == database_path);
        if !current {
            let connection = open_read_only(database_path)?;
            connection
                .create_scalar_function(
                    "openbot_collapse_whitespace",
                    1,
                    FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
                    |context| {
                        let value: Option<String> = context.get(0)?;
                        Ok(value.map(|text| collapse_whitespace(&text)))
                    },
                )
                .map_err(|error| error.to_string())?;
            connection
                .create_scalar_function(
                    "openbot_search_live",
                    1,
                    FunctionFlags::SQLITE_UTF8,
                    |_context| Ok(1i64),
                )
                .map_err(|error| error.to_string())?;
            self.cached = Some((database_path.to_string(), connection));
        }
        Ok(&self.cached.as_ref().expect("connection").1)
    }

    fn search(&mut self, request: &SearchRequest) -> Result<Vec<Value>, String> {
        let connection = self.connection(&request.database_path)?;
        install_deadline(connection, Duration::from_millis(DEADLINE_MS));
        query_json(connection, &request.sql, &request.parameters)
    }
}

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
    let mut out = String::new();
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

const SIDE_THREAD_EXCLUSION: &str = "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)";
const ARCHIVED_SIDE_THREAD_EXCLUSION: &str = "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)\n             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads WHERE archived_at IS NOT NULL)";
const SEARCH_LIVE_CHECK_EVERY_ROWS: usize = 256;

fn plan_query(request: &PlanQueryRequest) -> (String, Vec<Value>) {
    let plan = &request.plan;
    let normalized = &plan.normalized;
    let pattern = format!("%{}%", escape_like(normalized));
    let stored_text = "json_extract(message.message_json, '$.text')";
    let text_match = format!("LOWER({stored_text}) LIKE ? ESCAPE '\\'");
    let terms: Vec<&str> = normalized.split(' ').collect();
    let longest_term = longest_search_term(normalized);
    let fts_phrase: Option<String> = if plan.use_index {
        Some(format!("\"{}\"", longest_term.replace('"', "\"\"")))
    } else {
        None
    };
    let fts_join = if plan.use_index {
        "JOIN thread_message_search_map fts_map\n           ON fts_map.thread_id = message.thread_id AND fts_map.message_id = message.message_id\n         JOIN thread_message_search\n           ON thread_message_search.rowid = fts_map.search_rowid"
    } else {
        ""
    };
    let fts_filter = if plan.use_index { "thread_message_search.text MATCH ? AND " } else { "" };
    let text_filter = if terms.len() > 1 {
        format!("{fts_filter}{text_match} AND LOWER({}({stored_text})) LIKE ? ESCAPE '\\'", request.collapse_function)
    } else {
        format!("{fts_filter}{text_match}")
    };
    let mut parameters: Vec<Value> = Vec::new();
    if let Some(phrase) = &fts_phrase {
        parameters.push(Value::String(phrase.clone()));
    }
    if terms.len() > 1 {
        parameters.push(Value::String(format!("%{}%", escape_like(longest_term))));
    }
    parameters.push(Value::String(pattern));
    let (exclusion_sql, exclusion_parameters) = agent_exclusion(&plan.excluded_agent_ids);
    let filter = format!("{} {}", if plan.agent_id.is_some() { "AND thread.agent_id = ?" } else { "" }, exclusion_sql);
    let live_check = if request.check_live {
        format!("(message.rowid % {SEARCH_LIVE_CHECK_EVERY_ROWS} != 0 OR {}(message.rowid)) AND ", request.search_live_function)
    } else {
        String::new()
    };
    if let Some(agent_id) = &plan.agent_id {
        parameters.push(Value::String(agent_id.clone()));
    }
    parameters.extend(exclusion_parameters);
    parameters.push(plan.limit.clone());
    parameters.push(plan.offset.clone());
    let items = &request.item_types;
    let exclusion = if plan.include_side_threads { ARCHIVED_SIDE_THREAD_EXCLUSION } else { SIDE_THREAD_EXCLUSION };
    let sql = format!(
        "WITH matches AS MATERIALIZED (\n             SELECT message.rowid AS message_rowid, thread.agent_id, message.created_at, message.ordinal, message.message_id\n             FROM projection_thread_messages message\n             {fts_join}\n             JOIN projection_threads thread ON thread.thread_id = message.thread_id\n             WHERE {live_check}{text_filter}\n               AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')\n               AND COALESCE(message.item_type, '') NOT IN ('commentary', '{}', '{}', '{}')\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%' AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND COALESCE(message.item_type, '') NOT LIKE '{}%'\n               AND json_extract(message.message_json, '$.routine') IS NULL\n               {exclusion}\n               {filter}\n           )\n           SELECT counted.count, page.agent_id, message.message_json,\n             COALESCE(side.legacy_task_id, side.thread_id) AS task_id\n           FROM (SELECT COUNT(*) AS count FROM matches) counted\n           LEFT JOIN (\n             SELECT * FROM matches\n             ORDER BY created_at DESC, ordinal DESC, message_id DESC\n             LIMIT ? OFFSET ?\n           ) page\n           LEFT JOIN projection_thread_messages message ON message.rowid = page.message_rowid\n           LEFT JOIN projection_agent_threads side ON side.thread_id = message.thread_id\n           ORDER BY page.created_at DESC, page.ordinal DESC, page.message_id DESC",
        items.quiet, items.welcome, items.resume, items.skill_prefix, items.routine_prefix, items.routine_run_prefix, items.hosted_prefix, items.marketplace_prefix, items.setting_link_prefix,
    );
    (sql, parameters)
}

fn encode_cursor(offset: &Value) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let text = format!("{{\"version\":1,\"offset\":{}}}", offset);
    URL_SAFE_NO_PAD.encode(text.as_bytes())
}

const INVALID_CURSOR: &str = "The conversation search cursor is invalid.";

fn decode_cursor(value: &str) -> Result<i64, String> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let filtered: String = value.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_').collect();
    let bytes = URL_SAFE_NO_PAD.decode(filtered.as_bytes()).map_err(|_| INVALID_CURSOR.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let parsed: Value = serde_json::from_str(&text).map_err(|_| INVALID_CURSOR.to_string())?;
    if !parsed.is_object() {
        return Err(INVALID_CURSOR.to_string());
    }
    if parsed.get("version").and_then(|entry| entry.as_f64()) != Some(1.0) {
        return Err(INVALID_CURSOR.to_string());
    }
    let offset = parsed.get("offset").and_then(|entry| entry.as_f64()).ok_or_else(|| INVALID_CURSOR.to_string())?;
    if offset.fract() != 0.0 || offset < 0.0 || offset.abs() > 9_007_199_254_740_991.0 {
        return Err(INVALID_CURSOR.to_string());
    }
    Ok(offset as i64)
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    {
        let mut out = stdout.lock();
        let _ = writeln!(out, "{{\"kind\":\"ready\"}}");
        let _ = out.flush();
    }
    let mut service = Service::default();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            continue;
        };
        match request {
            Request::Close => break,
            Request::PlanQuery(plan_request) => {
                let (sql, parameters) = plan_query(&plan_request);
                let answer = serde_json::json!({ "kind": "query", "id": plan_request.id, "sql": sql, "parameters": parameters });
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
            Request::NormalizeQuery(text_request) => {
                let answer = serde_json::json!({ "kind": "text", "id": text_request.id, "text": normalize_query(&text_request.text) });
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
            Request::SearchTermCanUseIndex(text_request) => {
                let answer = serde_json::json!({ "kind": "flag", "id": text_request.id, "value": search_term_can_use_index(&text_request.text) });
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
            Request::EscapeLike(text_request) => {
                let answer = serde_json::json!({ "kind": "text", "id": text_request.id, "text": escape_like(&text_request.text) });
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
            Request::AgentExclusion(exclusion_request) => {
                let (sql, parameters) = agent_exclusion(&exclusion_request.ids);
                let answer = serde_json::json!({ "kind": "exclusion", "id": exclusion_request.id, "sql": sql, "parameters": parameters });
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
            Request::EncodeCursor(cursor_request) => {
                let answer = serde_json::json!({ "kind": "cursor", "id": cursor_request.id, "cursor": encode_cursor(&cursor_request.offset) });
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
            Request::DecodeCursor(cursor_request) => {
                let answer = match decode_cursor(&cursor_request.value) {
                    Ok(offset) => serde_json::json!({ "kind": "offset", "id": cursor_request.id, "offset": offset }),
                    Err(message) => serde_json::json!({ "kind": "failed", "id": cursor_request.id, "message": message }),
                };
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
            Request::Search(search) => {
                let answer = match service.search(&search) {
                    Ok(rows) => serde_json::json!({ "id": search.id, "result": rows }),
                    Err(message) => serde_json::json!({ "id": search.id, "error": message }),
                };
                let mut out = stdout.lock();
                let _ = writeln!(out, "{answer}");
                let _ = out.flush();
            }
        }
    }
}
