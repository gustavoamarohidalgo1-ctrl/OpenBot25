use crate::args::Args;
use crate::catalog::{placeholders, query};
use crate::failure::{Failure, Outcome};
use crate::reading::memo::{self, LatestReply};
use crate::reading::json::{Record, array, json, object};
use crate::reading::message::{decode_message, decode_page_message};
use crate::reading::order::{KEYS, KEYS_DESC, OrderKey, bound, decoded, encoded, key_of, keys, source};
use crate::reading::sorting::sorted;
use crate::reading::unavailable;
use indexmap::IndexMap;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Params, params, params_from_iter};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

const PAGE_CAP: usize = 100;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Exclusions {
    exclude_routine_events: bool,
    exclude_routine_run_events: bool,
    exclude_hosted_site_events: bool,
    exclude_routine_quiet_answers: bool,
    exclude_setting_links: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Anchor {
    Latest,
    Before { cursor: String },
    Around { message_id: String },
}

struct Thread {
    active_turn_id: Option<String>,
    revision: i64,
}

struct Shown {
    message: String,
    id: String,
    reply_to: Option<String>,
}

impl Thread {
    fn snapshot(
        found: Option<&Thread>,
        agent_id: &str,
        thread_id: Option<&str>,
        messages: &[String],
    ) -> Outcome<[(&'static str, String); 5]> {
        Ok([
            ("agentId", json(&agent_id)?),
            ("threadId", json(&thread_id)?),
            ("activeTurnId", json(&found.and_then(|thread| thread.active_turn_id.as_ref()))?),
            ("revision", json(&found.map_or(0, |thread| thread.revision))?),
            ("messages", array(messages)),
        ])
    }
}

impl Exclusions {
    pub fn from_args(args: &Args, index: usize) -> Outcome<Exclusions> {
        if args.is_missing(index) { Ok(Exclusions::default()) } else { args.parse(index) }
    }

    pub fn filter(&self) -> String {
        let mut parts = vec!["AND COALESCE(item_type, '') NOT IN ('agent_welcome', 'channel_resume')"];
        if self.exclude_routine_events {
            parts.push("AND COALESCE(item_type, '') NOT LIKE 'skill-event:%' AND COALESCE(item_type, '') NOT LIKE 'routine-event:%' AND COALESCE(item_type, '') NOT LIKE 'marketplace-suggestion:%'");
        }
        if self.exclude_routine_run_events {
            parts.push("AND COALESCE(item_type, '') NOT LIKE 'routine-run-event:%'");
        }
        if self.exclude_hosted_site_events {
            parts.push("AND COALESCE(item_type, '') NOT LIKE 'hosted-site-event:%'");
        }
        if self.exclude_routine_quiet_answers {
            parts.push("AND COALESCE(item_type, '') != 'routine_quiet_answer'");
        }
        if self.exclude_setting_links {
            parts.push("AND COALESCE(item_type, '') NOT LIKE 'setting-link:%'");
        }
        parts.join("\n")
    }
}

fn message_texts(db: &Connection, sql: &str, values: impl Params) -> Outcome<Vec<String>> {
    let mut statement = db.prepare_cached(sql)?;
    Ok(statement.query_map(values, |row| row.get("message_json"))?.collect::<rusqlite::Result<_>>()?)
}

fn messages(db: &Connection, sql: &str, values: impl Params) -> Outcome<Vec<String>> {
    message_texts(db, sql, values)?.into_iter().map(|text| decode_message(db, text)).collect()
}

fn thread(db: &Connection, agent_id: &str, thread_id: &str) -> Outcome<Option<Thread>> {
    Ok(db
        .prepare_cached(&query("conversationQueries.snapshot", &[]))?
        .query_row([thread_id, agent_id], |row| {
            Ok(Thread { active_turn_id: row.get("active_turn_id")?, revision: row.get("last_event_sequence")? })
        })
        .optional()?)
}

fn snapshot(
    db: &Connection,
    agent_id: &str,
    thread_id: Option<&str>,
    read: impl FnOnce(&str) -> Outcome<Vec<String>>,
) -> Outcome<String> {
    let found = thread_id.map(|id| thread(db, agent_id, id)).transpose()?.flatten();
    let messages = match (thread_id, &found) {
        (Some(id), Some(_)) => sorted(db, read(id)?)?,
        _ => Vec::new(),
    };
    object(Thread::snapshot(found.as_ref(), agent_id, thread_id, &messages)?)
}

fn running_turns(db: &Connection) -> Outcome<Vec<(String, Vec<String>)>> {
    let mut statement = db.prepare_cached(&query("conversationQueries.readRunningTurnIds", &[]))?;
    let mut turns: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        turns.entry(row.get("thread_id")?).or_default().push(row.get("turn_id")?);
    }
    Ok(turns.into_iter().collect())
}

fn sent_stats(db: &Connection) -> Outcome {
    Ok(db.prepare_cached(&query("conversationQueries.readSentMessageStats", &[]))?.query_row([], |row| {
        let (first, count): (Option<String>, i64) = (row.get("first_sent_at")?, row.get("sent_count")?);
        Ok(json!({ "firstSentAt": first, "sentCount": count }))
    })?)
}

pub fn change_sequence(db: &Connection, thread_id: &str) -> Outcome<Option<i64>> {
    let sql = query("conversationQueries.threadMessageChangeSequence", &[]);
    Ok(db.prepare_cached(&sql)?.query_row([thread_id], |row| row.get("sequence"))?)
}

fn latest_reply(db: &Connection, thread_id: &str) -> Outcome<Option<String>> {
    let sql = query(
        "conversationQueries.readConversationRuntimeProjectionThreadMessages",
        &["visual-reply:", "routine_quiet_answer"],
    );
    let text: Option<String> =
        db.prepare_cached(&sql)?.query_row([thread_id], |row| row.get("latest_message_json")).optional()?;
    text.map(|text| decode_message(db, text)).transpose()
}

fn runtime(db: &Connection, agent_id: &str, thread_id: Option<&str>) -> Outcome<String> {
    let found = thread_id.map(|id| thread(db, agent_id, id)).transpose()?.flatten();
    let (Some(thread_id), Some(Thread { active_turn_id, revision })) = (thread_id, found) else {
        return json(&json!({ "activeTurnId": null, "latestMessage": null }));
    };
    let read = || latest_reply(db, thread_id);
    let message = if db.is_autocommit() {
        memo::latest_reply(db, thread_id, LatestReply { agent_id: agent_id.to_string(), revision }, read)?
    } else {
        read()?
    };
    let message = message.unwrap_or_else(|| "null".to_string());
    object([("activeTurnId", json(&active_turn_id)?), ("latestMessage", message)])
}

fn chosen_messages(db: &Connection, args: &Args) -> Outcome<Vec<String>> {
    let (Some(thread_id), ids) = (args.optional_text(1)?, args.texts(2)?) else { return Ok(Vec::new()) };
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = query("conversationQueries.readConversationMessages", &[&placeholders(ids.len())]);
    let values = std::iter::once(thread_id).chain(ids).chain([args.text(0)?]);
    messages(db, &sql, params_from_iter(values))
}

pub fn page_limit(limit: f64) -> Outcome<usize> {
    if limit.fract() != 0.0 || limit < 1.0 { Err(unavailable()) } else { Ok(limit.min(PAGE_CAP as f64) as usize) }
}

fn whole_groups(keys: &[OrderKey], target: usize, cap: usize) -> &[OrderKey] {
    let mut end = 0;
    while end < keys.len() && end < target {
        let group = keys[end..].iter().take_while(|key| key.group_id == keys[end].group_id).count();
        if end + group > cap {
            if end == 0 {
                end = cap;
            }
            break;
        }
        end += group;
    }
    &keys[..end]
}

fn in_reading_order(older: &[OrderKey]) -> Vec<OrderKey> {
    older.iter().rev().cloned().collect()
}

fn page_keys(
    db: &Connection,
    thread_id: &str,
    anchor: &Anchor,
    limit: usize,
    filter: &str,
) -> Outcome<Vec<OrderKey>> {
    let source = source();
    let older = |key: &OrderKey, comparison: &str, count: usize| {
        let sql = query(comparison, &[&source, KEYS, KEYS, filter, KEYS_DESC]);
        keys(db, &sql, bound(&[thread_id], key, Some(count)))
    };
    let message_id = match anchor {
        Anchor::Latest => {
            let sql = query("conversationQueries.conversationPageKeys", &[&source, KEYS, filter, KEYS_DESC]);
            let values = vec![SqlValue::Text(thread_id.to_string()), SqlValue::Integer(PAGE_CAP as i64 + 1)];
            return Ok(in_reading_order(whole_groups(&keys(db, &sql, values)?, limit, PAGE_CAP)));
        }
        Anchor::Before { cursor } => {
            let key = decoded(db, thread_id, cursor)?;
            let found = older(&key, "conversationQueries.conversationPageKeysOrdered", PAGE_CAP + 1)?;
            return Ok(in_reading_order(whole_groups(&found, limit, PAGE_CAP)));
        }
        Anchor::Around { message_id } => message_id,
    };
    let sql = query("conversationQueries.conversationPageKeysOrdered2", &[&source, KEYS, filter]);
    let center = db.prepare_cached(&sql)?.query_row([thread_id, message_id], OrderKey::from_row).optional()?;
    let Some(center) = center else { return Ok(Vec::new()) };
    let sql = query("conversationQueries.conversationPageKeysOrdered3", &[&source, KEYS, KEYS, filter, KEYS]);
    let newer = keys(db, &sql, bound(&[thread_id], &center, Some(PAGE_CAP + 1)))?;
    let same_turn = newer.iter().take(PAGE_CAP - 1).take_while(|key| key.group_id == center.group_id).count();
    let older_cap = PAGE_CAP - same_turn.max(limit.div_ceil(2));
    let found = older(&center, "conversationQueries.conversationPageKeysOrdered4", older_cap + 1)?;
    let before = whole_groups(&found, limit / 2 + 1, older_cap);
    let after = whole_groups(&newer, limit.saturating_sub(before.len()).max(1), PAGE_CAP - before.len());
    Ok(in_reading_order(before).into_iter().chain(after.iter().cloned()).collect())
}

fn shown(message: &Record<'_>) -> Outcome<(String, Option<String>)> {
    let text = |name| message.text(name).map(|text| text.into_owned());
    Ok((text("id").unwrap_or_default(), text("replyToMessageId")))
}

fn messages_by_id(
    db: &Connection,
    thread_id: &str,
    ids: &[&str],
    name: &str,
    filter: &str,
) -> Outcome<IndexMap<String, Shown>> {
    if ids.is_empty() {
        return Ok(IndexMap::new());
    }
    let mut statement = db.prepare(&query(name, &[&placeholders(ids.len()), filter]))?;
    let mut rows = statement.query(params_from_iter(std::iter::once(&thread_id).chain(ids)))?;
    let mut found = IndexMap::new();
    while let Some(row) = rows.next()? {
        let (message, (id, reply_to)) = decode_page_message(db, row.get("message_json")?, shown)?;
        found.insert(row.get("message_id")?, Shown { message, id, reply_to });
    }
    Ok(found)
}

fn rows_before(db: &Connection, thread_id: &str, key: &OrderKey, filter: &str) -> Outcome<(i64, Option<String>)> {
    let sql = query("conversationQueries.conversationRowsBefore", &[&source(), filter, KEYS, filter]);
    let values = params_from_iter(bound(&[thread_id, thread_id], key, None));
    Ok(db.prepare_cached(&sql)?.query_row(values, |row| Ok((row.get("older_count")?, row.get("oldest_at")?)))?)
}

fn missing_replies(messages: &[Shown]) -> Vec<&str> {
    let mut known: HashSet<&str> = messages.iter().map(|message| message.id.as_str()).collect();
    messages.iter().filter_map(|message| message.reply_to.as_deref()).filter(|id| known.insert(id)).collect()
}

fn page(db: &Connection, args: &Args) -> Outcome<String> {
    let (agent_id, thread_id) = (args.text(0)?, args.optional_text(1)?);
    let limit = args.value(3).as_f64().unwrap_or(50.0);
    let wanted = thread_id.filter(|id| !id.is_empty());
    let limit = if wanted.is_some() { page_limit(limit)? } else { 0 };
    let found = wanted.map(|id| thread(db, agent_id, id)).transpose()?.flatten();
    let mut page_info = json!({ "hasOlder": false, "olderCursor": null });
    let (mut messages, mut references) = (Vec::new(), IndexMap::new());
    if let (Some(thread_id), Some(_)) = (wanted, &found) {
        let anchor = if args.is_missing(2) { Anchor::Latest } else { args.parse(2)? };
        let filter = Exclusions::from_args(args, 4)?.filter();
        let keys = page_keys(db, thread_id, &anchor, limit, &filter)?;
        let ids: Vec<&str> = keys.iter().map(|key| key.message_id.as_str()).collect();
        let mut rows = messages_by_id(db, thread_id, &ids, "conversationQueries.conversationPageRows", "")?;
        let shown: Vec<Shown> = ids.iter().filter_map(|id| rows.swap_remove(*id)).collect();
        let replies = missing_replies(&shown);
        references = messages_by_id(db, thread_id, &replies, "conversationQueries.readConversationPage", &filter)?;
        messages = shown.into_iter().map(|shown| shown.message).collect();
        if let Some(first) = keys.first() {
            let (count, oldest_at) = rows_before(db, thread_id, first, &filter)?;
            if count > 0 {
                page_info = json!({ "hasOlder": true, "olderCursor": encoded(first)?, "olderCount": count });
            }
            if let Some(oldest_at) = oldest_at.filter(|at| !at.is_empty()) {
                page_info["oldestAt"] = json!(oldest_at);
            }
        }
    }
    let references = object(references.into_iter().map(|(id, shown)| (id, shown.message)))?;
    let snapshot = Thread::snapshot(found.as_ref(), agent_id, thread_id, &messages)?;
    object(snapshot.into_iter().chain([("references", references), ("pageInfo", json(&page_info)?)]))
}

fn has_after(db: &Connection, thread_id: &str, message_id: &str, filter: &str) -> Outcome<bool> {
    let Some(key) = key_of(db, thread_id, message_id)? else { return Ok(false) };
    let sql = query("conversationQueries.conversationHasAfter", &[&source(), KEYS, filter]);
    Ok(db.prepare_cached(&sql)?.exists(params_from_iter(bound(&[thread_id], &key, None)))?)
}

pub fn supported_cursor(
    db: &Connection,
    thread_id: &str,
    message_id: Option<&str>,
    exclusions: &Exclusions,
) -> Outcome<Option<String>> {
    let key = message_id.filter(|id| !id.is_empty()).map(|id| key_of(db, thread_id, id)).transpose()?.flatten();
    let Some(key) = key else { return Ok(None) };
    let filter = exclusions.filter();
    let sql = query("conversationQueries.supportedConversationCursor", &[&source(), KEYS, &filter, KEYS_DESC]);
    let values = params_from_iter(bound(&[thread_id], &key, None));
    Ok(db.prepare_cached(&sql)?.query_row(values, |row| row.get("message_id")).optional()?)
}

fn optional_text(db: &Connection, name: &str, column: &str, values: impl Params) -> Outcome<Option<String>> {
    let found = db.prepare_cached(&query(name, &[]))?.query_row(values, |row| row.get(column)).optional()?;
    Ok(found.flatten())
}

fn revision(db: &Connection, agent_id: &str, thread_id: Option<&str>) -> Outcome<i64> {
    let sql = query("conversationQueries.readConversationRevision", &[]);
    let found = db
        .prepare_cached(&sql)?
        .query_row(params![thread_id, agent_id], |row| row.get("last_event_sequence"))
        .optional()?;
    Ok(found.unwrap_or(0))
}

fn thread_messages(db: &Connection, name: &str, args: &Args) -> Outcome<Vec<String>> {
    let sql = query(&format!("conversationQueries.{name}"), &[]);
    let agent_id = args.text(0)?;
    match name {
        "readTurnAssistantMessages" => messages(db, &sql, [args.text(1)?, agent_id]),
        "readConversationMessagesOfItemType" => messages(db, &sql, [args.text(1)?, args.text(2)?, agent_id]),
        "readTurnMessagesOfItemType" => {
            let values = params![args.text(1)?, args.text(2)?, args.text(3)?, agent_id, args.number(4)?];
            messages(db, &sql, values)
        }
        _ => {
            let turn_id = args.optional_text(2)?;
            messages(db, &sql, params![args.optional_text(1)?, agent_id, turn_id, turn_id])
        }
    }
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome<String> {
    match name {
        "readConversation" => snapshot(db, args.text(0)?, args.optional_text(1)?.filter(|id| !id.is_empty()), |id| {
            message_texts(db, &query("conversationQueries.readConversation", &[]), [id])
        }),
        "readTurnConversation" => snapshot(db, args.text(0)?, Some(args.text(1)?), |id| {
            message_texts(db, &query("conversationQueries.readTurnConversation", &[]), [id, args.text(2)?])
        }),
        "readLatestTurnId" => {
            let ids = args.value(0).to_string();
            json(&optional_text(db, "conversationQueries.readLatestTurnId", "turn_id", [ids])?)
        }
        "readActiveTurnId" => {
            let values = params![args.optional_text(1)?, args.text(0)?];
            json(&optional_text(db, "conversationQueries.readActiveTurnId", "active_turn_id", values)?)
        }
        "readRunningTurnIds" => json(&running_turns(db)?),
        "readSentMessageStats" => json(&sent_stats(db)?),
        "readConversationRevision" => json(&revision(db, args.text(0)?, args.optional_text(1)?)?),
        "threadMessageChangeSequence" => json(&change_sequence(db, args.text(0)?)?),
        "readConversationRuntime" => runtime(db, args.text(0)?, args.optional_text(1)?),
        "readConversationMessages" => Ok(array(&chosen_messages(db, args)?)),
        "readTurnAssistantMessages"
        | "readConversationMessagesOfItemType"
        | "readTurnMessagesOfItemType"
        | "readConversationRecoveryMessages" => Ok(array(&thread_messages(db, name, args)?)),
        "readConversationPage" => page(db, args),
        "conversationCursorAt" => {
            json(&key_of(db, args.text(0)?, args.text(1)?)?.map(|key| encoded(&key)).transpose()?)
        }
        "conversationCountBefore" => {
            let filter = Exclusions::from_args(args, 2)?.filter();
            let key = key_of(db, args.text(0)?, args.text(1)?)?;
            json(&key.map_or(Ok(0), |key| rows_before(db, args.text(0)?, &key, &filter).map(|(count, _)| count))?)
        }
        "conversationHasAfter" => {
            let filter = Exclusions::from_args(args, 2)?.filter();
            json(&has_after(db, args.text(0)?, args.text(1)?, &filter)?)
        }
        "supportedConversationCursor" => {
            let exclusions = Exclusions::from_args(args, 2)?;
            json(&supported_cursor(db, args.text(0)?, args.optional_text(1)?, &exclusions)?)
        }
        "markerFilter" => json(&Exclusions::from_args(args, 0)?.filter()),
        _ => Err(Failure::unknown(name)),
    }
}
