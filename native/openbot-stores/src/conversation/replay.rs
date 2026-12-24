use super::writer::deletions::deleted_ids;
use super::writer::messages::{current_messages, json_text, text, unavailable};
use super::writer::order::refresh_thread;
use super::writer::projection::{EventFacts, Projection, thread_owner};
use super::writer::sessions::ProviderSession;
use super::writer::writes::delete_thread_attachments;
use crate::catalog::{mutation, query};
use crate::clock::{now_iso, uuid};
use crate::failure::{Failure, Outcome};
use crate::js_json::{columns, parse, repaired};
use crate::orchestration::transaction;
use crate::rows::sql_value;
use openbot_conversation_queries::is_conversation_message;
use openbot_thread_message_fold::{assemble_event_from_record, event_branch, fold_event, snapshot_value_record};
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const EVENT_MESSAGES: [&str; 3] = ["appendedMessage", "streamedMessage", "importedMessage"];

struct StoredEvent {
    sequence: i64,
    event_type: String,
    occurred_at: String,
    payload: Value,
    messages: Map<String, Value>,
}

impl StoredEvent {
    fn field(&self, key: &str) -> &Value {
        self.payload.get(key).unwrap_or(&Value::Null)
    }

    fn message(&self, key: &str) -> Option<&Value> {
        self.messages.get(key).filter(|message| !message.is_null())
    }
}

fn read_events(db: &Connection, thread: &str) -> Outcome<Vec<StoredEvent>> {
    let mut statement = db.prepare_cached(&query("threadReplay.rebuildThreadProjection", &[]))?;
    let rows = statement.query_map([thread], |row| {
        let payload: String = row.get("payload_json")?;
        Ok((row.get("sequence")?, row.get("event_type")?, row.get("occurred_at")?, payload))
    })?;
    rows.map(|row| {
        let (sequence, event_type, occurred_at, payload) = row?;
        let payload = parse(&payload)?;
        let messages = event_messages(db, &payload)?;
        Ok(StoredEvent { sequence, event_type, occurred_at, payload, messages })
    })
    .collect()
}

fn event_messages(db: &Connection, payload: &Value) -> Outcome<Map<String, Value>> {
    let items = |list: &Value| list.as_array().cloned().unwrap_or_default();
    let mut messages: Vec<Value> = EVENT_MESSAGES.iter().map(|key| payload[*key].clone()).collect();
    messages.extend(items(&payload["changedMessages"]));
    let changed_end = messages.len();
    messages.extend(items(&payload["snapshot"]["messages"]));
    let mut messages = current_messages(db, messages)?;
    let in_snapshot = messages.split_off(changed_end);
    let changed = messages.split_off(EVENT_MESSAGES.len());
    let mut request = json!({
        "record": payload.as_object(),
        "snapshot": current_snapshot(&payload["snapshot"], in_snapshot)?,
        "changedEntries": changed,
    });
    for (key, message) in EVENT_MESSAGES.iter().zip(messages) {
        request[*key] = message;
    }
    match assemble_event_from_record(&request) {
        Ok(messages) => repaired(messages).as_object_mut().map(std::mem::take).ok_or_else(unavailable),
        Err(_) => Err(unavailable()),
    }
}

fn current_snapshot(snapshot: &Value, messages: Vec<Value>) -> Outcome<Value> {
    if !snapshot.is_object() {
        return Ok(Value::Null);
    }
    let request = json!({ "value": snapshot, "messages": messages });
    Ok(snapshot_value_record(&request).map_err(|_| unavailable())?["snapshot"].take())
}

struct ReplayedSession {
    session: ProviderSession,
    sequence: i64,
}

#[derive(Default)]
struct Sessions {
    items: Vec<ReplayedSession>,
    current: Option<usize>,
    by_turn: HashMap<String, Option<String>>,
}

impl Sessions {
    fn find(&mut self, id: &str) -> Option<&mut ReplayedSession> {
        self.items.iter_mut().find(|item| item.session.id == id)
    }

    fn bind(&mut self, event: &StoredEvent, providers: &[&str]) {
        let has_cursor = event.payload.get("resumeCursor").is_some();
        let session = serde_json::from_value::<ProviderSession>(event.payload.clone()).ok();
        let known = |session: &ProviderSession| {
            has_cursor && providers.contains(&session.provider.as_str()) && session.has_known_state()
        };
        let Some(session) = session.filter(known) else {
            return;
        };
        if let Some(current) = self.current {
            self.items[current].session.state = "inactive".to_string();
        }
        let position = self.items.iter().position(|item| item.session.id == session.id);
        let replayed = ReplayedSession { session, sequence: event.sequence };
        match position {
            Some(position) => self.items[position] = replayed,
            None => self.items.push(replayed),
        }
        self.current = position.or(Some(self.items.len() - 1));
    }

    fn deactivate(&mut self, event: &StoredEvent) {
        for id in event.field("sessionIds").as_array().into_iter().flatten().filter_map(Value::as_str) {
            if let Some(item) = self.find(id) {
                item.session.state = "inactive".to_string();
            }
        }
    }

    fn configure(&mut self, event: &StoredEvent) {
        let Some(item) = text(&event.payload, "sessionId").and_then(|id| self.find(id)) else {
            return;
        };
        if let Some(model) = text(&event.payload, "model") {
            item.session.model = model.to_string();
        }
        if let Some(effort) = text(&event.payload, "effort") {
            item.session.effort = effort.to_string();
        }
        item.sequence = event.sequence;
    }

    fn remember_turns(&mut self, event: &StoredEvent, active_turn: Option<&str>) {
        for (turn, session) in event.field("recovery")["turnProviderSessionIds"].as_object().into_iter().flatten() {
            if session.is_null() || session.is_string() {
                self.by_turn.insert(turn.clone(), session.as_str().map(str::to_string));
            }
        }
        if let Some(turn) = active_turn.filter(|turn| !turn.is_empty()) {
            let current = self.current.map(|index| &self.items[index].session);
            let active = current.filter(|session| session.state == "active").map(|session| session.id.clone());
            self.by_turn.entry(turn.to_string()).or_insert(active);
        }
    }
}

struct Replay {
    latest: Value,
    sequence: i64,
    sessions: Sessions,
}

fn replay_events(agent: &str, thread: &str, events: &[StoredEvent], providers: &[&str]) -> Outcome<Replay> {
    let mut replay = Replay { latest: Value::Null, sequence: 0, sessions: Sessions::default() };
    for event in events {
        match event.event_type.as_str() {
            "provider-session.bound" => replay.sessions.bind(event, providers),
            "provider-session.deactivated" => replay.sessions.deactivate(event),
            "provider-session.config-updated" => replay.sessions.configure(event),
            _ => {}
        }
        let messages = &event.messages;
        let branch = event_branch(!replay.latest.is_null(), messages).map_err(|_| unavailable())?;
        if replay.latest.is_null() && matches!(branch, "message" | "changes") {
            replay.latest = json!({
                "agentId": agent,
                "threadId": thread,
                "activeTurnId": null,
                "revision": 0,
                "messages": [],
            });
        }
        let (latest, applied) = fold_event(branch, replay.latest.take(), messages).map_err(|_| unavailable())?;
        if !latest["messages"].as_array().is_none_or(|items| items.iter().all(is_conversation_message)) {
            return Err(unavailable());
        }
        if applied && !latest.is_null() {
            replay.sequence = event.sequence;
        }
        replay.latest = latest;
        if branch == "snapshot" {
            replay.sessions.remember_turns(event, text(&messages["snapshot"], "activeTurnId"));
        }
    }
    Ok(replay)
}

struct Turn<'a> {
    id: &'a str,
    first: &'a Value,
    last: &'a Value,
    status: &'static str,
}

fn turns_of<'a>(messages: &'a [Value], active_turn: Option<&str>) -> Vec<Turn<'a>> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut positions = HashMap::new();
    for message in messages {
        let Some(id) = text(message, "turnId").filter(|id| !id.is_empty()) else {
            continue;
        };
        let position = *positions.entry(id).or_insert_with(|| {
            let status = if active_turn == Some(id) { "running" } else { "completed" };
            turns.push(Turn { id, first: message, last: message, status });
            turns.len() - 1
        });
        let turn = &mut turns[position];
        turn.last = message;
        turn.status = match (turn.status, text(message, "status")) {
            ("running", _) => "running",
            (_, Some("failed")) => "failed",
            ("completed", Some("interrupted")) => "interrupted",
            (status, _) => status,
        };
    }
    turns
}

fn is_summary(summary: &Value) -> bool {
    ["id", "threadId", "text", "createdAt"].iter().all(|key| summary[key].is_string())
        && summary.get("throughMessageId").is_some_and(|id| id.is_string() || id.is_null())
        && summary["estimatedTokens"].is_number()
}

fn write_activity(db: &Connection, thread: &str, event: &StoredEvent) -> Outcome<()> {
    let snapshot = event.messages.get("snapshot").unwrap_or(&Value::Null);
    let message = event.message("appendedMessage").or_else(|| event.message("importedMessage"));
    let has_messages = snapshot.is_object()
        || message.is_some()
        || event.field("changedMessages").is_array()
        || event.field("removedMessageIds").is_array();
    let empty = json!({});
    let detail = event.payload.get("detail").filter(|detail| !detail.is_null()).unwrap_or(&empty);
    let active_turn = text(snapshot, "activeTurnId").or_else(|| text(&event.payload, "activeTurnId"));
    let facts = EventFacts { event_type: &event.event_type, active_turn, detail };
    let message = message.or_else(|| event.message("streamedMessage"));
    let turn = message.and_then(|message| text(message, "turnId")).or(facts.activity_turn());
    db.prepare_cached(&mutation("threadReplay.insertThreadActivities", &[]))?.execute(columns![
        uuid(),
        thread,
        turn,
        event.event_type,
        json_text(if has_messages { detail } else { &event.payload })?,
        event.occurred_at,
        event.sequence,
    ])?;
    Ok(())
}

pub fn rebuild_thread(db: &Connection, thread: &str, providers: &[&str]) -> Outcome<String> {
    let agent =
        thread_owner(db, thread)?.ok_or_else(|| Failure::message(format!("Unknown OpenBot thread: {thread}")))?;
    let events = read_events(db, thread)?;
    let Replay { mut latest, sequence, sessions } = replay_events(&agent, thread, &events, providers)?;
    if latest.is_null() {
        return Err(Failure::message(format!("Thread {thread} has no conversation events to replay.")));
    }
    let deleted = deleted_ids(db, thread)?;
    let messages: Vec<Value> = latest["messages"].as_array_mut().map(std::mem::take).unwrap_or_default();
    let mut messages = current_messages(db, messages)?;
    if messages.iter().any(Value::is_null) {
        return Err(unavailable());
    }
    messages.retain(|message| text(message, "id").is_none_or(|id| !deleted.contains(id)));
    let active_turn = text(&latest, "activeTurnId");
    transaction(db, |db| {
        for name in [
            "threadReplay.deleteThreadActivities",
            "threadReplay.deleteTurns",
            "conversationWriter.deleteThreadMessagesForDeleteThreadHistory",
            "conversationWriter.deleteThreadSummaries",
            "threadReplay.deleteProviderSessions",
        ] {
            db.prepare_cached(&mutation(name, &[]))?.execute([thread])?;
        }
        delete_thread_attachments(db, thread)?;
        for replayed in &sessions.items {
            let session = ProviderSession { thread_id: thread.to_string(), ..replayed.session.clone() };
            session.insert(db, "threadReplay.insertProviderSessions", replayed.sequence)?;
        }
        let projection = Projection { db, thread, sequence };
        for (ordinal, message) in (0..).zip(&messages) {
            projection.write_message("threadReplay.insertThreadMessages", message, ordinal)?;
            projection.write_attachments("threadReplay.insertAttachments", message)?;
        }
        refresh_thread(db, thread)?;
        for turn in turns_of(&messages, active_turn) {
            let completed_at = text(turn.last, "createdAt").filter(|_| turn.status != "running");
            db.prepare_cached(&mutation("threadReplay.insertTurns", &[]))?.execute(columns![
                turn.id,
                thread,
                sessions.by_turn.get(turn.id).cloned().flatten(),
                turn.status,
                text(turn.first, "createdAt"),
                completed_at,
                sequence,
            ])?;
        }
        for event in events.iter().filter(|event| event.event_type == "thread.summary-created") {
            let summary = &event.payload;
            if is_summary(summary) {
                db.prepare_cached(&mutation("threadReplay.insertThreadSummaries", &[]))?.execute(columns![
                    text(summary, "id"),
                    thread,
                    text(summary, "throughMessageId"),
                    text(summary, "text"),
                    sql_value(&summary["estimatedTokens"]),
                    text(summary, "createdAt"),
                    event.sequence,
                ])?;
            }
        }
        for event in &events {
            write_activity(db, thread, event)?;
        }
        let sql = mutation("threadReplay.updateThreads", &[]);
        db.prepare_cached(&sql)?.execute(columns![active_turn, now_iso(), sequence, thread])?;
        Ok(())
    })?;
    Ok(agent)
}
