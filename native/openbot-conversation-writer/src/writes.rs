use super::deletions::{deleted_ids, is_deleted, record_history, record_message, thread_revision};
use super::mailbox::MailboxInput;
use super::messages::{
    CONVERSATION_UPDATED, in_js_order, is_generated_update_command, json_text, merge_imported, merge_live, optional_text,
    raw_json, replaces_update, required, stored_message, text, unavailable, without_queue_positions,
};
use super::order::{NewTime, ThreadOrder, keep_new_after_stored, next_ordinal, refresh_thread};
use super::projection::{
    EventFacts, Projection, StoredRow, attachments_of, ensure_agent_thread, find_agent, thread_owner, update_activity,
};
use super::{WriterState, history};
use crate::catalog::{mutation, query};
use crate::clock::{now_iso, uuid};
use crate::failure::{Failure, Outcome};
use crate::js_json::{columns, parse, repaired};
use crate::orchestration::{Event, delete_receipts_of, dispatch, transaction};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const PROVIDER_IMPORT: &str = "provider-history.message-imported";
const HISTORY_DELETED: &str = "conversation.history-deleted";
const SUMMARY_EVENTS: &str = "FROM orchestration_events WHERE aggregate_type = 'thread' AND aggregate_id = ? AND event_type = 'thread.summary-created'";
const SNAPSHOT_EVENTS: &str = "aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ?
         AND (json_type(payload_json, '$.snapshot') = 'object' OR json_type(payload_json, '$.streamedMessage') = 'object')";

#[derive(Serialize, Deserialize)]
struct Revision {
    revision: i64,
}

#[derive(Serialize)]
pub struct Written {
    pub revision: i64,
    pub times: Vec<NewTime>,
}

impl From<i64> for Written {
    fn from(revision: i64) -> Written {
        Written { revision, times: Vec::new() }
    }
}

fn after_moving(times: &[NewTime], cause: Failure) -> Failure {
    if times.is_empty() {
        return cause;
    }
    Failure::AfterMoving { times: json!(times), cause: Box::new(cause) }
}

fn empty_detail() -> Value {
    Value::Object(Map::new())
}

fn detail_of(detail: Option<Value>) -> Value {
    detail.unwrap_or_else(empty_detail)
}

fn command_of(command_id: &Option<String>, event_type: &str) -> String {
    command_id.clone().unwrap_or_else(|| format!("conversation:{event_type}:{}", uuid()))
}

fn thread_event<'a>(
    thread: &'a str,
    event_type: &str,
    occurred_at: Option<&str>,
    payload: &impl Serialize,
) -> Outcome<Event<'a, Box<RawValue>>> {
    Ok(Event {
        aggregate_type: "thread",
        aggregate_id: thread,
        event_type: event_type.to_string(),
        occurred_at: occurred_at.map(str::to_string),
        payload: raw_json(payload)?,
    })
}

fn write_thread_event<'a>(
    db: &Connection,
    command: &str,
    event: Event<'a, Box<RawValue>>,
    project: impl FnOnce(&Projection) -> Outcome<()>,
) -> Outcome<i64> {
    let thread = event.aggregate_id;
    let written = dispatch(db, command, &[event], |db, sequences| {
        let sequence = sequences.first().copied().unwrap_or(0);
        project(&Projection { db, thread, sequence })?;
        Ok(Revision { revision: sequence })
    })?;
    Ok(written.revision)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInput {
    snapshot: Value,
    event_type: String,
    #[serde(default = "empty_detail")]
    detail: Value,
    command_id: Option<String>,
    pub mailbox: Option<MailboxInput>,
}

#[derive(Serialize)]
pub struct SavedSnapshot {
    revision: Value,
    omitted: Vec<usize>,
}

fn turn_sessions(db: &Connection, thread: &str, active_turn: Option<&str>) -> Outcome<Value> {
    let mut sessions: Vec<(String, Option<String>)> = db
        .prepare_cached(&query("conversationWriter.conversationRecoveryState", &[]))?
        .query_map([thread], |row| Ok((row.get("turn_id")?, row.get("provider_session_id")?)))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some(turn) = active_turn.filter(|turn| !turn.is_empty() && !sessions.iter().any(|(known, _)| known == turn))
    {
        let sql = query("conversationWriter.conversationRecoveryStateProjectionProviderSessions", &[]);
        let session = db.prepare_cached(&sql)?.query_row([thread], |row| row.get("id")).optional()?;
        sessions.push((turn.to_string(), session));
    }
    let sessions = in_js_order(sessions.into_iter().map(|(turn, session)| (turn, json!(session))).collect());
    Ok(json!({ "turnProviderSessionIds": sessions }))
}

fn omit_deleted(messages: &mut Vec<Value>, deleted: &HashSet<String>) -> Vec<usize> {
    let hidden = |message: &Value| text(message, "id").is_some_and(|id| deleted.contains(id));
    let omitted: Vec<usize> =
        messages.iter().enumerate().filter(|(_, message)| hidden(message)).map(|(index, _)| index).collect();
    if !omitted.is_empty() {
        messages.retain(|message| !hidden(message));
    }
    omitted
}

pub fn save_snapshot(db: &Connection, mut input: SnapshotInput) -> Outcome<SavedSnapshot> {
    let Some(thread) = optional_text(&input.snapshot, "threadId")?.filter(|thread| !thread.is_empty()).map(str::to_string) else {
        return Ok(SavedSnapshot { revision: input.snapshot["revision"].take(), omitted: Vec::new() });
    };
    let deleted = deleted_ids(db, &thread)?;
    let messages = input.snapshot.get_mut("messages").and_then(Value::as_array_mut).ok_or_else(unavailable)?;
    let omitted = omit_deleted(messages, &deleted);
    let snapshot = &input.snapshot;
    let active_turn = text(snapshot, "activeTurnId");
    let recovery = turn_sessions(db, &thread, active_turn)?;
    let payload = SnapshotPayload { detail: &input.detail, snapshot, recovery };
    let event = thread_event(&thread, &input.event_type, None, &payload)?;
    let revision = write_thread_event(db, &command_of(&input.command_id, &input.event_type), event, |projection| {
        let facts = EventFacts { event_type: &input.event_type, active_turn, detail: &input.detail };
        project_snapshot(projection, snapshot, &facts)
    })?;
    Ok(SavedSnapshot { revision: Value::from(revision), omitted })
}

#[derive(Serialize)]
struct SnapshotPayload<'a> {
    detail: &'a Value,
    snapshot: &'a Value,
    recovery: Value,
}

fn project_snapshot(projection: &Projection, snapshot: &Value, facts: &EventFacts) -> Outcome<()> {
    let &Projection { db, thread, sequence } = projection;
    let agent_id = text(snapshot, "agentId").unwrap_or_default();
    let agent = find_agent(db, agent_id)?
        .ok_or_else(|| Failure::message(format!("Unknown agent for conversation: {agent_id}")))?;
    ensure_agent_thread(db, &agent, sequence)?;
    projection.update_thread(facts.active_turn, &now_iso())?;
    let messages = snapshot["messages"].as_array().ok_or_else(unavailable)?;
    let ids: HashSet<&str> = messages.iter().map(|message| required(message, "id")).collect::<Outcome<_>>()?;
    let stored: Vec<String> = db
        .prepare_cached(&query("conversationWriter.persistConversation", &[]))?
        .query_map([thread], |row| row.get("message_id"))?
        .collect::<rusqlite::Result<_>>()?;
    for id in stored.iter().filter(|id| !ids.contains(id.as_str())) {
        projection.delete_message(id)?;
    }
    for (ordinal, message) in (0..).zip(messages) {
        projection.count_message(&agent, message)?;
        projection.write_message("conversationWriter.upsertThreadMessages", message, ordinal)?;
        projection.write_attachments("conversationWriter.insertAttachments", message)?;
    }
    projection.write_snapshot_activity(facts)?;
    projection.write_turns(facts)?;
    refresh_thread(db, thread)?;
    prune_snapshots(db, thread, sequence)
}

fn prune_snapshots(db: &Connection, thread: &str, sequence: i64) -> Outcome<()> {
    let sql = mutation("conversationWriter.deleteThreadActivitiesForPruneStatementsDecision", &[SNAPSHOT_EVENTS]);
    db.prepare_cached(&sql)?.execute(columns![thread, thread, sequence])?;
    let sql = mutation("conversationWriter.deleteOrchestrationEventsForPruneStatementsDecision", &[SNAPSHOT_EVENTS]);
    let commands: Vec<String> = db
        .prepare_cached(&sql)?
        .query_map(columns![thread, sequence], |row| row.get("command_id"))?
        .collect::<rusqlite::Result<_>>()?;
    delete_receipts_of(db, &commands)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendInput {
    agent_id: String,
    thread_id: String,
    active_turn_id: Option<String>,
    message: Value,
    event_type: String,
    detail: Option<Value>,
    command_id: Option<String>,
}

pub fn append_message(db: &Connection, mut input: AppendInput) -> Outcome<Written> {
    let thread = input.thread_id.as_str();
    if is_deleted(db, thread, text(&input.message, "id").unwrap_or_default())? {
        return Ok(thread_revision(db, thread)?.into());
    }
    let times = keep_new_after_stored(db, thread, std::slice::from_mut(&mut input.message))?;
    let message = &input.message;
    let detail = detail_of(input.detail);
    let active_turn = input.active_turn_id.as_deref();
    let payload = json!({ "detail": detail, "appendedMessage": message, "activeTurnId": active_turn });
    let created_at = required(message, "createdAt")?;
    let event = thread_event(thread, &input.event_type, Some(created_at), &payload)?;
    let command = command_of(&input.command_id, &input.event_type);
    let revision = write_thread_event(db, &command, event, |projection| {
        let agent =
            find_agent(db, &input.agent_id)?.filter(|agent| text(agent, "threadId") == Some(thread)).ok_or_else(
                || Failure::message(format!("Unknown agent thread for conversation append: {}", input.agent_id)),
            )?;
        ensure_agent_thread(db, &agent, projection.sequence)?;
        let ordinal = next_ordinal(db, thread)?;
        projection.write_message("conversationWriter.insertThreadMessages", message, ordinal)?;
        ThreadOrder::of_new_messages(db, thread, text(message, "id")).refresh()?;
        projection.count_message(&agent, message)?;
        projection.write_attachments("conversationWriter.insertAttachmentsForAppendConversationMessage", message)?;
        projection.update_thread(active_turn, created_at)?;
        let facts = EventFacts { event_type: &input.event_type, active_turn, detail: &detail };
        projection.write_message_activity(message, &facts, created_at)
    })
    .map_err(|failure| after_moving(&times, failure))?;
    Ok(Written { revision, times })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamInput {
    #[serde(default)]
    snapshot_revision: Value,
    agent_id: String,
    #[serde(default)]
    thread_id: Option<String>,
    active_turn_id: Option<String>,
    message: Option<Value>,
    event_type: String,
    detail: Option<Value>,
    command_id: Option<String>,
}

impl StreamInput {
    fn target(&self) -> (Option<&str>, Option<&str>) {
        (self.thread_id.as_deref(), self.message.as_ref().and_then(|message| text(message, "id")))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamReply {
    revision: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<String>,
}

enum StreamPlan {
    Unchanged(Value),
    Write(Vec<NewTime>),
}

fn plan_stream(db: &Connection, input: &mut StreamInput) -> Outcome<StreamPlan> {
    let Some(thread) = input.thread_id.as_deref().filter(|thread| !thread.is_empty()) else {
        return Ok(StreamPlan::Unchanged(input.snapshot_revision.clone()));
    };
    let hidden = match &input.message {
        Some(message) => is_deleted(db, thread, required(message, "id")?)?,
        None => true,
    };
    if hidden {
        return Ok(StreamPlan::Unchanged(thread_revision(db, thread)?.into()));
    }
    Ok(StreamPlan::Write(keep_new_after_stored(db, thread, input.message.as_mut_slice())?))
}

fn write_stream(
    db: &Connection,
    state: &mut WriterState,
    input: &mut StreamInput,
    plan: StreamPlan,
) -> Outcome<StreamReply> {
    let times = match plan {
        StreamPlan::Unchanged(revision) => return Ok(StreamReply { revision, created_at: None }),
        StreamPlan::Write(times) => times,
    };
    let thread = input.thread_id.as_deref().unwrap_or_default();
    let message = input.message.as_ref().unwrap_or(&Value::Null);
    let message_id = required(message, "id")?;
    let active_turn = input.active_turn_id.as_deref();
    let detail = detail_of(input.detail.take());
    let payload = json!({ "detail": detail, "streamedMessage": message, "activeTurnId": active_turn });
    let event = thread_event(thread, &input.event_type, None, &payload)?;
    let command = command_of(&input.command_id, &input.event_type);
    let revision = write_thread_event(db, &command, event, |projection| {
        let agent = find_agent(db, &input.agent_id)?
            .ok_or_else(|| Failure::message(format!("Unknown agent for conversation: {}", input.agent_id)))?;
        ensure_agent_thread(db, &agent, projection.sequence)?;
        supersede_streamed(projection, state, &input.event_type, message_id)?;
        project_streamed(projection, &agent, message, message_id)?;
        projection.update_thread(active_turn, &now_iso())
    })
    .map_err(|failure| after_moving(&times, failure))?;
    Ok(StreamReply { revision: revision.into(), created_at: times.into_iter().next().map(|time| time.created_at) })
}

fn supersede_streamed(
    projection: &Projection,
    state: &mut WriterState,
    event_type: &str,
    message: &str,
) -> Outcome<()> {
    let &Projection { db, thread, sequence } = projection;
    let key = [thread, event_type, message].map(str::to_string);
    let found = |row: &rusqlite::Row| Ok((row.get::<_, i64>("sequence")?, row.get::<_, String>("command_id")?));
    let by_row: Option<(i64, String)> = db
        .prepare_cached(&query("conversationWriter.supersedeStreamedMessageEvents", &[]))?
        .query_row(columns![thread, message, thread, event_type, sequence, message], found)
        .optional()?;
    let previous = match (by_row, state.streamed(&key)) {
        (None, Some(remembered)) => db
            .prepare_cached(&query("conversationWriter.supersedeStreamedMessageEventsOrchestrationEvents", &[]))?
            .query_row(columns![remembered, thread, event_type, sequence, message], found)
            .optional()?,
        (by_row, _) => by_row,
    };
    if let Some((previous, command)) = previous {
        delete_event(db, previous, command)?;
    }
    state.remember_streamed(key, sequence);
    Ok(())
}

fn delete_event(db: &Connection, sequence: i64, command: String) -> Outcome<()> {
    db.prepare_cached(&mutation("conversationWriter.deleteOrchestrationEvents", &[]))?.execute([sequence])?;
    delete_receipts_of(db, &[command])
}

fn project_streamed(projection: &Projection, agent: &Value, message: &Value, id: &str) -> Outcome<()> {
    let &Projection { db, thread, .. } = projection;
    let order = ThreadOrder::read(db, thread, [id])?;
    let (turn, item_type) = (optional_text(message, "turnId")?, optional_text(message, "itemType")?);
    attachments_of(message)?;
    let stored: Option<(i64, bool)> = db
        .prepare_cached(&query("conversationWriter.storedMessageKey", &[]))?
        .query_row(columns![thread, id], |row| {
            let column = |name: &str| row.get::<_, Option<String>>(name);
            let same_key = column("turn_id")?.as_deref() == turn
                && column("author")?.as_deref() == text(message, "author")
                && column("item_type")?.as_deref() == item_type
                && column("created_at")?.as_deref() == text(message, "createdAt");
            Ok((row.get("ordinal")?, same_key))
        })
        .optional()?;
    match stored {
        Some((_, true)) => projection.update_message(message)?,
        Some((ordinal, false)) => {
            projection.write_message("conversationWriter.upsertThreadMessages", message, ordinal)?;
        }
        None => {
            let ordinal = next_ordinal(db, thread)?;
            projection.write_message("conversationWriter.upsertThreadMessages", message, ordinal)?;
        }
    }
    order.refresh()?;
    projection.count_message(agent, message)
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum StreamResult {
    Written(StreamReply),
    Failed { error: Value, retry: bool },
}

pub fn stream_batch(
    db: &Connection,
    state: &mut WriterState,
    mut inputs: Vec<StreamInput>,
) -> Outcome<Vec<StreamResult>> {
    transaction(db, |db| {
        let plans = inputs.iter_mut().map(|input| plan_stream(db, input)).collect::<Outcome<Vec<_>>>()?;
        let mut results = Vec::with_capacity(inputs.len());
        for (input, plan) in inputs.iter_mut().zip(plans) {
            results.push(match write_stream(db, state, input, plan) {
                Ok(reply) => StreamResult::Written(reply),
                Err(failure) if db.is_autocommit() => return Err(failure),
                Err(failure) => StreamResult::Failed { error: failure.to_value(), retry: true },
            });
        }
        let mut written = HashSet::new();
        for (input, result) in inputs.iter().zip(&mut results).rev() {
            match result {
                StreamResult::Written(_) => {
                    written.insert(input.target());
                }
                StreamResult::Failed { retry, .. } => *retry = !written.contains(&input.target()),
            }
        }
        Ok(results)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesInput {
    agent_id: String,
    thread_id: String,
    active_turn_id: Option<String>,
    changed_messages: Vec<Value>,
    removed_message_ids: Option<Vec<String>>,
    deleted_message_ids: Option<Vec<String>>,
    event_type: String,
    detail: Option<Value>,
    command_id: Option<String>,
    #[serde(default)]
    command_id_generated: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangesPayload<'a> {
    detail: &'a Value,
    changed_messages: &'a [Value],
    removed_message_ids: &'a [String],
    active_turn_id: Option<&'a str>,
}

pub fn persist_changes(db: &Connection, mut input: ChangesInput) -> Outcome<Written> {
    let thread = input.thread_id.as_str();
    let deleted = input.deleted_message_ids.unwrap_or_default();
    let mut hidden = deleted_ids(db, thread)?;
    hidden.extend(deleted.iter().cloned());
    let mut seen = HashSet::new();
    let mut removed = input.removed_message_ids.unwrap_or_default();
    removed.extend(deleted.iter().cloned());
    removed.retain(|id| seen.insert(id.clone()));
    let omitted = omit_deleted(&mut input.changed_messages, &hidden);
    let mut times = keep_new_after_stored(db, thread, &mut input.changed_messages)?;
    for time in &mut times {
        for index in &omitted {
            time.index += usize::from(*index <= time.index);
        }
    }
    let changed = &input.changed_messages;
    let active_turn = input.active_turn_id.as_deref();
    let detail = detail_of(input.detail);
    let payload = ChangesPayload {
        detail: &detail,
        changed_messages: changed,
        removed_message_ids: &removed,
        active_turn_id: active_turn,
    };
    let event = thread_event(thread, &input.event_type, None, &payload)?;
    let command = command_of(&input.command_id, &input.event_type);
    let revision = write_thread_event(db, &command, event, |projection| {
        let agent = find_agent(db, &input.agent_id)?;
        let owner = thread_owner(db, thread)?;
        let agent = agent
            .filter(|agent| match &owner {
                Some(owner) => text(agent, "id") == Some(owner),
                None => text(agent, "threadId") == Some(thread),
            })
            .ok_or_else(|| Failure::message(format!("Unknown agent for conversation changes: {}", input.agent_id)))?;
        if owner.is_none() {
            ensure_agent_thread(db, &agent, projection.sequence)?;
        }
        let written = changed.iter().filter_map(|message| text(message, "id"));
        let order = ThreadOrder::read(db, thread, written.chain(removed.iter().map(String::as_str)))?;
        project_changed(projection, &agent, changed)?;
        let deleted_at = now_iso();
        for id in &deleted {
            record_message(db, thread, id, &deleted_at)?;
        }
        for id in &removed {
            projection.delete_message(id)?;
        }
        order.refresh()?;
        projection.update_thread(active_turn, &now_iso())?;
        let facts = EventFacts { event_type: &input.event_type, active_turn, detail: &detail };
        projection.write_turns(&facts)?;
        projection.interrupt_running_turns(&facts)?;
        projection.write_changes_activity(&facts)?;
        if input.event_type == CONVERSATION_UPDATED && (input.command_id.is_none() || input.command_id_generated) {
            supersede_previous_update(projection, changed, active_turn)?;
        }
        Ok(())
    })
    .map_err(|failure| after_moving(&times, failure))?;
    Ok(Written { revision, times })
}

fn project_changed(projection: &Projection, agent: &Value, changed: &[Value]) -> Outcome<()> {
    let mut appended = None;
    for imported in changed {
        let stored = projection.stored_row(required(imported, "id")?)?;
        let ordinal = match (&stored, appended) {
            (Some(row), _) => row.ordinal,
            (None, Some(ordinal)) => ordinal,
            (None, None) => next_ordinal(projection.db, projection.thread)?,
        };
        if stored.is_none() {
            appended = Some(ordinal + 1);
        }
        let merged = match stored.and_then(|row| row.message) {
            Some(existing) => merge_live(&existing, imported)?,
            None => imported.clone(),
        };
        projection.write_message("conversationWriter.upsertThreadMessages", &merged, ordinal)?;
        projection.count_message(agent, &merged)?;
        projection.delete_attachments(required(&merged, "id")?)?;
        projection.write_attachments("conversationWriter.insertAttachments", &merged)?;
    }
    Ok(())
}

fn supersede_previous_update(projection: &Projection, changed: &[Value], active_turn: Option<&str>) -> Outcome<()> {
    let &Projection { db, thread, sequence } = projection;
    let previous: Option<(i64, String, String)> = db
        .prepare_cached(&query("conversationWriter.supersedePreviousConversationUpdate", &[]))?
        .query_row(columns![thread, sequence], |row| {
            Ok((row.get("sequence")?, row.get("command_id")?, row.get("event_type")?))
        })
        .optional()?;
    let Some((previous, command, _)) = previous
        .filter(|(_, command, event_type)| event_type == CONVERSATION_UPDATED && is_generated_update_command(command))
    else {
        return Ok(());
    };
    let payload: String = db
        .prepare_cached(&query("conversationWriter.supersedePreviousConversationUpdateOrchestrationEvents", &[]))?
        .query_row([previous], |row| row.get("payload_json"))?;
    if !replaces_update(&parse(&payload)?, changed, active_turn) {
        return Ok(());
    }
    db.prepare_cached(&mutation(
        "conversationWriter.deleteThreadActivitiesForSupersedePreviousConversationUpdate",
        &[],
    ))?
    .execute([update_activity(previous)])?;
    delete_event(db, previous, command)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteHistoryInput {
    agent_id: String,
    thread_id: String,
    command_id: Option<String>,
}

pub fn delete_history(db: &Connection, input: &DeleteHistoryInput) -> Outcome<i64> {
    let thread = input.thread_id.as_str();
    let payload = json!({ "detail": {}, "changedMessages": [], "removedMessageIds": [], "activeTurnId": null });
    let event = thread_event(thread, HISTORY_DELETED, None, &payload)?;
    dispatch(db, &command_of(&input.command_id, HISTORY_DELETED), &[event], |db, sequences| {
        let sequence = sequences.first().copied().unwrap_or(0);
        if thread_owner(db, thread)?.as_deref() != Some(&input.agent_id) {
            return Err(Failure::message(format!("Unknown agent for conversation changes: {}", input.agent_id)));
        }
        record_history(db, thread, &now_iso())?;
        delete_thread_attachments(db, thread)?;
        let commands: Vec<String> = db
            .prepare_cached(&query("conversationWriter.deleteThreadHistory", &[SUMMARY_EVENTS]))?
            .query_map([thread], |row| row.get("command_id"))?
            .collect::<rusqlite::Result<_>>()?;
        let run = |name: &str, fragments: &[&str], values: &[&str]| -> Outcome<usize> {
            Ok(db.prepare_cached(&mutation(name, fragments))?.execute(rusqlite::params_from_iter(values))?)
        };
        run("conversationWriter.deleteThreadMessagesForDeleteThreadHistory", &[], &[thread])?;
        run("conversationWriter.deleteThreadSummaries", &[], &[thread])?;
        run("conversationWriter.deleteThreadActivities", &[SUMMARY_EVENTS], &[thread, thread])?;
        run("conversationWriter.deleteSummaryEvents", &[SUMMARY_EVENTS], &[thread])?;
        Projection { db, thread, sequence }.touch_thread()?;
        delete_receipts_of(db, &commands)?;
        Ok(sequence)
    })
}

pub fn delete_thread_attachments(db: &Connection, thread: &str) -> Outcome<()> {
    let range = [format!("{thread}:"), format!("{thread};")];
    db.prepare_cached(&mutation("databaseCore.deleteAttachments", &[]))?.execute([&range[0], &range[1]])?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertInput {
    agent_id: String,
    thread_id: String,
    active_turn_id: Option<String>,
    #[serde(default)]
    has_active_turn_id: bool,
    message: Value,
    event_type: Option<String>,
    detail: Option<Value>,
    command_id: Option<String>,
}

pub fn upsert_history_message(db: &Connection, input: &UpsertInput) -> Outcome<i64> {
    let thread = input.thread_id.as_str();
    let event_type = input.event_type.as_deref().unwrap_or(PROVIDER_IMPORT);
    let message_id = required(&input.message, "id")?;
    let row = Projection { db, thread, sequence: 0 }.stored_row(message_id)?;
    if is_deleted(db, thread, message_id)? || (!input.has_active_turn_id && changes_nothing(row, &input.message)?) {
        return thread_revision(db, thread);
    }
    let detail = detail_of(input.detail.clone());
    let active_turn = input.active_turn_id.as_deref();
    let mut payload = json!({ "detail": detail, "importedMessage": input.message });
    if input.has_active_turn_id {
        payload["activeTurnId"] = json!(active_turn);
    }
    let imported_at = required(&input.message, "createdAt")?;
    let event = thread_event(thread, event_type, Some(imported_at), &payload)?;
    write_thread_event(db, &command_of(&input.command_id, event_type), event, |projection| {
        let agent = import_agent(projection, input)?;
        let stored = projection.stored_row(message_id)?;
        let ordinal = stored.as_ref().map_or_else(|| next_ordinal(db, thread), |row| Ok(row.ordinal))?;
        let message = match stored.and_then(|row| row.message) {
            Some(existing) => merge_imported(&existing, &input.message)?,
            None => input.message.clone(),
        };
        let order = ThreadOrder::read(db, thread, text(&message, "id"))?;
        let upsert = "conversationWriter.upsertThreadMessagesForUpsertProviderHistoryMessage";
        projection.write_message(upsert, &message, ordinal)?;
        order.refresh()?;
        projection.count_message(&agent, &message)?;
        projection
            .write_attachments("conversationWriter.insertAttachmentsForUpsertProviderHistoryMessage", &message)?;
        if input.has_active_turn_id {
            projection.update_thread(active_turn, &now_iso())?;
        } else {
            projection.touch_thread()?;
        }
        projection.write_message_activity(
            &message,
            &EventFacts { event_type, active_turn, detail: &detail },
            imported_at,
        )
    })
}

fn changes_nothing(row: Option<StoredRow>, message: &Value) -> Outcome<bool> {
    let Some(existing) = row.and_then(|row| row.message) else {
        return Ok(false);
    };
    Ok(json_text(&merge_imported(&existing, message)?)? == json_text(&existing)?)
}

fn import_agent(projection: &Projection, input: &UpsertInput) -> Outcome<Value> {
    let &Projection { db, thread, sequence } = projection;
    let agent = find_agent(db, &input.agent_id)?
        .ok_or_else(|| Failure::message(format!("Unknown agent thread for provider history: {}", input.agent_id)))?;
    match thread_owner(db, thread)? {
        Some(owner) if text(&agent, "id") != Some(&owner) => {
            return Err(Failure::message(format!("Provider history thread belongs to another agent: {thread}")));
        }
        Some(_) => {}
        None if text(&agent, "threadId") != Some(thread) => {
            return Err(Failure::message(format!("Unknown provider history thread: {thread}")));
        }
        None => ensure_agent_thread(db, &agent, sequence)?,
    }
    Ok(agent)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportInput {
    session_id: String,
    turn_id: String,
    agent_id: String,
    thread_id: String,
    messages: Vec<Value>,
    through_item_index: Option<f64>,
    #[serde(default)]
    complete: bool,
    compact: Option<bool>,
    detail: Option<Value>,
}

pub fn import_history(db: &Connection, input: ImportInput) -> Outcome<()> {
    let turn = [input.session_id.as_str(), input.turn_id.as_str()];
    transaction(db, |db| {
        for message in input.messages {
            let message = UpsertInput {
                agent_id: input.agent_id.clone(),
                thread_id: input.thread_id.clone(),
                active_turn_id: None,
                has_active_turn_id: false,
                message,
                event_type: None,
                detail: input.detail.clone(),
                command_id: None,
            };
            upsert_history_message(db, &message)?;
        }
        if let Some(through) = input.through_item_index {
            if through.fract() != 0.0 || !(0.0..=MAX_SAFE_INTEGER).contains(&through) {
                return Err(Failure::message("Invalid provider history item progress."));
            }
            db.prepare_cached(&mutation("providerHistoryStore.updateProviderHistoryStaging", &[]))?
                .execute(params![turn[0], turn[1], through as i64])?;
        }
        if input.complete {
            mark_imported(db, turn)?;
            if input.compact == Some(true) {
                history::compact_turn(db, turn[0], turn[1])?;
            }
        }
        Ok(())
    })
}

fn mark_imported(db: &Connection, [session, turn]: [&str; 2]) -> Outcome<()> {
    db.prepare_cached(&mutation("providerHistoryStore.updateProviderHistoryTurnsForMarkTurnImported", &[]))?
        .execute([&now_iso(), session, turn])?;
    db.prepare_cached(&mutation("providerHistoryStore.updateProviderHistoryStagingForMarkTurnImported", &[]))?
        .execute([session, turn])?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedInput {
    thread_id: String,
    messages: Vec<Value>,
    known: Vec<Value>,
}

pub fn changed_messages(db: &Connection, input: &ChangedInput) -> Outcome<Vec<usize>> {
    let ChangedInput { thread_id: thread, messages, known } = input;
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    let deleted = deleted_ids(db, thread)?;
    let mut stored = db.prepare_cached(&query("conversationWriter.upsertProviderHistoryMessage", &[]))?;
    let mut changed = Vec::new();
    for (index, (message, known)) in messages.iter().zip(known).enumerate() {
        let id = required(message, "id")?;
        if deleted.contains(id) {
            continue;
        }
        let fetched = if known.is_null() {
            let json: Option<String> =
                stored.query_row(columns![thread, id], |row| row.get("message_json")).optional()?;
            json.map(|json| stored_message(db, &json)).transpose()?.flatten()
        } else {
            Some(repaired(known.clone()))
        };
        let same = match fetched {
            Some(existing) => {
                without_queue_positions(&merge_live(&existing, message)?) == without_queue_positions(&existing)
            }
            None => false,
        };
        if !same {
            changed.push(index);
        }
    }
    Ok(changed)
}
