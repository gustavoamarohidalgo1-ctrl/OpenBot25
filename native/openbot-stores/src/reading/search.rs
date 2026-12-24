use crate::args::Args;
use crate::catalog::query;
use crate::conversation::write;
use crate::failure::{Failure, Outcome};
use crate::js_text::{js_trim, utf16_len};
use crate::reading::conversation::page_limit;
use crate::reading::json::{Json, array, json, object};
use crate::reading::message::decode_found_message;
use crate::reading::message_rules::is_attachment;
use crate::reading::order::{base64url, bytes_of_base64url};
use crate::reading::unavailable;
use crate::text_functions::collapse_whitespace;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MAX_SAFE: f64 = 9_007_199_254_740_991.0;
const SIDE_THREADS: &str = "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)
             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads)";
const ARCHIVED_SIDE_THREADS: &str = "AND message.thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts)
             AND message.thread_id NOT IN (SELECT thread_id FROM projection_agent_threads WHERE archived_at IS NOT NULL)";
const NOT_THESE_AGENTS: &str = "AND thread.agent_id NOT IN (SELECT value FROM json_each(?))";
const INDEX_JOIN: &str = "JOIN thread_message_search_map fts_map
           ON fts_map.thread_id = message.thread_id AND fts_map.message_id = message.message_id
         JOIN thread_message_search
           ON thread_message_search.rowid = fts_map.search_rowid";
const STILL_WANTED: &str =
    "(message.rowid % 256 != 0 OR openbot_search_live(openbot_search_cancelled(message.rowid))) AND ";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    normalized: String,
    agent_id: Option<String>,
    limit: usize,
    offset: i64,
    include_side_threads: bool,
    excluded_agent_ids: Vec<String>,
    use_index: bool,
}

fn normalized(text: &str) -> String {
    collapse_whitespace(js_trim(text)).to_lowercase()
}

fn like(text: &str) -> String {
    let escaped: String = text
        .chars()
        .flat_map(|character| matches!(character, '\\' | '%' | '_').then_some('\\').into_iter().chain([character]))
        .collect();
    format!("%{escaped}%")
}

fn longest_term(normalized: &str) -> &str {
    normalized.split(' ').fold("", |best, term| if utf16_len(term) > utf16_len(best) { term } else { best })
}

fn cursor(offset: i64) -> String {
    base64url(format!("{{\"version\":1,\"offset\":{offset}}}").as_bytes())
}

fn offset_of(cursor: &str) -> Option<i64> {
    let text = String::from_utf8(bytes_of_base64url(cursor)?).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let offset = value.get("offset")?.as_f64().filter(|at| at.fract() == 0.0 && (0.0..=MAX_SAFE).contains(at))?;
    (value.get("version")?.as_f64() == Some(1.0)).then_some(offset as i64)
}

fn search_state(db: &Connection) -> Outcome<(bool, i64)> {
    let sql = query("conversationQueries.ensureSearchStateLoaded", &[]);
    let state = db
        .prepare_cached(&sql)?
        .query_row([], |row| Ok((row.get::<_, i64>("backfilled")? == 1, row.get("after_rowid")?)))
        .optional()?;
    Ok(state.unwrap_or_default())
}

fn index_messages(db: &mut Connection, limit: usize) -> Outcome<Value> {
    let mut answer = write(db, &json!({ "id": 0, "command": { "kind": "indexMessages", "input": limit } }))?;
    match answer["error"].as_str() {
        Some(message) => Err(Failure::message(message)),
        None => Ok(answer["result"].take()),
    }
}

fn is_ready(db: &mut Connection) -> Outcome<bool> {
    let (complete, after) = search_state(db)?;
    if complete {
        return Ok(true);
    }
    let sql = query("conversationQueries.isMessageSearchReady", &[]);
    if db.prepare(&sql)?.exists([after])? {
        return Ok(false);
    }
    Ok(index_messages(db, 1)?["ready"] == true)
}

fn plan(db: &mut Connection, args: &Args) -> Outcome<Option<Plan>> {
    let normalized = normalized(args.text(0)?);
    if normalized.is_empty() {
        return Ok(None);
    }
    let text = |index| Ok::<_, Failure>(args.optional_text(index)?.filter(|text| !text.is_empty()));
    let limit = page_limit(args.value(3).as_f64().unwrap_or(100.0))?;
    let offset = text(2)?
        .map(|cursor| offset_of(cursor).ok_or_else(|| Failure::message("The conversation search cursor is invalid.")))
        .transpose()?;
    Ok(Some(Plan {
        use_index: longest_term(&normalized).chars().count() >= 3 && is_ready(db)?,
        agent_id: text(1)?.map(str::to_string),
        limit,
        offset: offset.unwrap_or(0),
        include_side_threads: args.flag(4)?,
        excluded_agent_ids: if args.is_missing(5) { Vec::new() } else { args.parse(5)? },
        normalized,
    }))
}

fn excluded(ids: &[String]) -> (&'static str, Option<String>) {
    if ids.is_empty() { ("", None) } else { (NOT_THESE_AGENTS, Some(json!(ids).to_string())) }
}

fn found_page(results: &[String], total: i64, next_cursor: Option<String>) -> Outcome<String> {
    object([("results", array(results)), ("total", json(&total)?), ("nextCursor", json(&next_cursor)?)])
}

fn found_messages(db: &Connection, plan: &Plan, can_stop: bool) -> Outcome<String> {
    let longest = longest_term(&plan.normalized);
    let several_terms = plan.normalized.contains(' ');
    let (exclusion, excluded_ids) = excluded(&plan.excluded_agent_ids);
    let sql = format!(
        "WITH matches AS MATERIALIZED (
             SELECT message.rowid AS message_rowid, thread.agent_id, message.created_at, message.ordinal, message.message_id
             FROM projection_thread_messages message
             {index_join}
             JOIN projection_threads thread ON thread.thread_id = message.thread_id
             WHERE {live}{index_filter}LOWER(json_extract(message.message_json, '$.text')) LIKE ? ESCAPE '\\'{every_term}
               AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')
               AND COALESCE(message.item_type, '') NOT IN ('commentary', 'routine_quiet_answer', 'agent_welcome', 'channel_resume')
               AND COALESCE(message.item_type, '') NOT LIKE 'skill-event:%'
               AND COALESCE(message.item_type, '') NOT LIKE 'routine-event:%'
               AND COALESCE(message.item_type, '') NOT LIKE 'routine-run-event:%'
               AND COALESCE(message.item_type, '') NOT LIKE 'hosted-site-event:%'
               AND COALESCE(message.item_type, '') NOT LIKE 'marketplace-suggestion:%'
               AND COALESCE(message.item_type, '') NOT LIKE 'setting-link:%'
               AND json_extract(message.message_json, '$.routine') IS NULL
               {side_threads}
               {agent} {exclusion}
           )
           SELECT counted.count, page.agent_id, message.message_json,
             COALESCE(side.legacy_task_id, side.thread_id) AS task_id
           FROM (SELECT COUNT(*) AS count FROM matches) counted
           LEFT JOIN (
             SELECT * FROM matches
             ORDER BY created_at DESC, ordinal DESC, message_id DESC
             LIMIT ? OFFSET ?
           ) page
           LEFT JOIN projection_thread_messages message ON message.rowid = page.message_rowid
           LEFT JOIN projection_agent_threads side ON side.thread_id = message.thread_id
           ORDER BY page.created_at DESC, page.ordinal DESC, page.message_id DESC",
        index_join = if plan.use_index { INDEX_JOIN } else { "" },
        live = if can_stop { STILL_WANTED } else { "" },
        index_filter = if plan.use_index { "thread_message_search.text MATCH ? AND " } else { "" },
        every_term = if several_terms {
            " AND LOWER(openbot_collapse_whitespace(json_extract(message.message_json, '$.text'))) LIKE ? ESCAPE '\\'"
        } else {
            ""
        },
        side_threads = if plan.include_side_threads { ARCHIVED_SIDE_THREADS } else { SIDE_THREADS },
        agent = if plan.agent_id.is_some() { "AND thread.agent_id = ?" } else { "" },
    );
    let texts = [
        plan.use_index.then(|| format!("\"{}\"", longest.replace('"', "\"\""))),
        several_terms.then(|| like(longest)),
        Some(like(&plan.normalized)),
        plan.agent_id.clone(),
        excluded_ids,
    ];
    let numbers = [SqlValue::Integer(plan.limit as i64), SqlValue::Integer(plan.offset)];
    let values = texts.into_iter().flatten().map(SqlValue::Text).chain(numbers);
    let mut statement = db.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(values))?;
    let (mut total, mut results) = (0, Vec::new());
    while let Some(row) = rows.next()? {
        total = row.get("count")?;
        let Some(text) = row.get::<_, Option<String>>("message_json")? else { continue };
        let message = decode_found_message(text)?;
        let task_id = row.get::<_, Option<String>>("task_id")?.map(|id| json(&id)).transpose()?;
        let fields = [("agentId", json(&row.get::<_, String>("agent_id")?)?), ("message", message)];
        results.push(object(fields.into_iter().chain(task_id.map(|id| ("taskId", id))))?);
    }
    let next = plan.offset + results.len() as i64;
    found_page(&results, total, (next < total).then(|| cursor(next)))
}

fn files(db: &Connection, args: &Args) -> Outcome {
    let normalized = normalized(args.text(0)?);
    let offset = args.optional_text(1)?.filter(|cursor| !cursor.is_empty());
    let offset = offset.map(|cursor| offset_of(cursor).ok_or_else(unavailable)).transpose()?.unwrap_or(0);
    let limit = page_limit(args.value(2).as_f64().unwrap_or(50.0))?;
    let excluded_ids: Vec<String> = if args.is_missing(3) { Vec::new() } else { args.parse(3)? };
    let (exclusion, excluded_ids) = excluded(&excluded_ids);
    let name_filter = if normalized.is_empty() {
        ""
    } else {
        "AND openbot_lowercase(openbot_collapse_whitespace(attachment.name)) LIKE ? ESCAPE '\\'"
    };
    let sql = format!(
        "SELECT thread.agent_id, message.message_id, attachment.created_at, attachment.metadata_json
           FROM projection_attachments attachment
           JOIN projection_threads thread ON thread.thread_id = substr(attachment.owner_id, 1, instr(attachment.owner_id, ':') - 1)
           JOIN projection_thread_messages message
             ON message.thread_id = thread.thread_id
               AND message.message_id = substr(attachment.owner_id, instr(attachment.owner_id, ':') + 1)
           WHERE attachment.owner_kind = 'thread-message'
             AND instr(attachment.owner_id, ':') > 1
             AND COALESCE(json_extract(message.message_json, '$.delivery.status'), '') NOT IN ('queued', 'cancelled')
             {name_filter}
             {exclusion}
             {SIDE_THREADS}
           ORDER BY attachment.created_at DESC, attachment.attachment_id DESC
           LIMIT ? OFFSET ?"
    );
    let texts = [(!normalized.is_empty()).then(|| like(&normalized)), excluded_ids];
    let numbers = [SqlValue::Integer(limit as i64 + 1), SqlValue::Integer(offset)];
    let mut statement = db.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(texts.into_iter().flatten().map(SqlValue::Text).chain(numbers)))?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let text: String = row.get("metadata_json")?;
        let attachment: Value = serde_json::from_str(&text).map_err(|_| unavailable())?;
        let file = json!({
            "agentId": row.get::<_, String>("agent_id")?,
            "messageId": row.get::<_, String>("message_id")?,
            "createdAt": row.get::<_, String>("created_at")?,
            "attachment": attachment,
        });
        found.push(is_attachment(Json::of(text.trim())).then_some(file));
    }
    let next = (found.len() > limit).then(|| cursor(offset + limit as i64));
    found.truncate(limit);
    let results: Vec<Value> = found.into_iter().flatten().collect();
    Ok(json!({ "results": results, "nextCursor": next }))
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome<String> {
    match name {
        "isReady" => json(&is_ready(db)?),
        "backfill" => {
            let limit = args.value(0).as_f64().unwrap_or(500.0).floor().max(1.0);
            json(&index_messages(db, limit as usize)?["indexed"])
        }
        "plan" => json(&plan(db, args)?),
        "messages" => match args.parse::<Option<Plan>>(0)? {
            Some(plan) => found_messages(db, &plan, args.flag(1)?),
            None => found_page(&[], 0, None),
        },
        "files" => json(&files(db, args)?),
        _ => Err(Failure::unknown(name)),
    }
}
