use super::{UNAVAILABLE, current_messages};
use crate::args::Args;
use crate::catalog::{mutation, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::instances::Instances;
use crate::js_text::{number_value, replace_lone_surrogates, stored_json, utf16_len};
use crate::orchestration::{delete_receipts_of, transaction};
use openbot_provider_history_store::staging::encode_js_json;
use openbot_thread_message_fold as fold;
use regex::{Captures, Regex};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const BATCH_EVENTS: usize = 256;
const BATCH_BYTES: usize = 4 * 1024 * 1024;
const BATCH_TIME: Duration = Duration::from_millis(25);
const EVENTS_BEFORE_START: i64 = 1_000;
const MAX_RESTARTS: usize = 3;
const PAUSE_BETWEEN_RUNS_MS: i64 = 5 * 60 * 60 * 1_000;
const CONVERSATION_UPDATED: &str = "conversation.snapshot-updated";
const HALF_MARK: &str = "\u{10ffff}\u{10fffe}";

static RUNS: Instances<Run> = Instances::new();

type Record = Map<String, Value>;

#[derive(Default)]
struct Run {
    after_thread: String,
    progress: Option<Progress>,
}

struct Progress {
    thread_id: String,
    agent_id: String,
    cutoff: i64,
    latest: Value,
    through: i64,
    count: i64,
    sequence_sum: i64,
    last_sequence: i64,
    deleted_messages: i64,
    restarts: usize,
    updates: Updates,
}

#[derive(Default)]
struct Updates {
    last: HashMap<String, (i64, Vec<String>)>,
    open: HashMap<i64, usize>,
}

#[derive(Default)]
struct Batch {
    done: bool,
    events: usize,
    rewritten: usize,
    deleted: usize,
    bytes_before: usize,
    bytes_after: usize,
    completed_thread: bool,
    failed_thread: Option<&'static str>,
    leaves_thread: bool,
}

impl Batch {
    fn failed(name: &'static str) -> Batch {
        Batch { failed_thread: Some(name), leaves_thread: true, ..Batch::default() }
    }

    fn reply(&self) -> Value {
        json!({
            "done": self.done,
            "events": self.events,
            "rewritten": self.rewritten,
            "deleted": self.deleted,
            "bytesBefore": self.bytes_before,
            "bytesAfter": self.bytes_after,
            "completedThread": self.completed_thread,
            "failedThread": self.failed_thread,
        })
    }
}

struct Event {
    sequence: i64,
    event_id: String,
    command_id: String,
    aggregate_type: String,
    aggregate_id: String,
    event_type: String,
    occurred_at: String,
    payload: String,
}

pub fn next_batch(db: &Connection, args: &Args) -> Outcome {
    let id = if args.is_missing(0) { RUNS.create(Run::default()) } else { args.integer(0)? as u64 };
    let batch = RUNS.with(id as i64, |run| run.next(db))?;
    Ok(json!({ "run": id, "batch": batch.reply() }))
}

pub fn end(args: &Args) -> Outcome {
    RUNS.remove(args.integer(0)? as u64);
    Ok(Value::Null)
}

impl Run {
    fn next(&mut self, db: &Connection) -> Outcome<Batch> {
        let started = match self.progress.take() {
            Some(progress) => Some(progress),
            None => self.start_thread(db)?,
        };
        let Some(mut progress) = started else {
            self.after_thread.clear();
            return Ok(Batch { done: true, ..Batch::default() });
        };
        Ok(match transaction(db, |db| progress.compact(db)) {
            Ok(batch) => {
                self.progress = (!batch.leaves_thread).then_some(progress);
                batch
            }
            Err(_) => Batch::failed("Error"),
        })
    }

    fn start_thread(&mut self, db: &Connection) -> Outcome<Option<Progress>> {
        let now = clock::now_millis();
        let next = db
            .prepare_cached(&query("threadEventCompaction.startNextThread", &[]))?
            .query_row(
                params![
                    self.after_thread,
                    clock::iso_from_millis(now - PAUSE_BETWEEN_RUNS_MS),
                    clock::iso_from_millis(now),
                    EVENTS_BEFORE_START
                ],
                |row| Ok((row.get("thread_id")?, row.get("agent_id")?)),
            )
            .optional()?;
        let Some((thread_id, agent_id)) = next else {
            return Ok(None);
        };
        self.after_thread.clone_from(&thread_id);
        Ok(Some(Progress::new(db, thread_id, agent_id, 0)?))
    }
}

impl Progress {
    fn new(db: &Connection, thread_id: String, agent_id: String, restarts: usize) -> Outcome<Progress> {
        let last_sequence = last_sequence(db, &thread_id)?;
        Ok(Progress {
            cutoff: last_sequence,
            latest: Value::Null,
            through: 0,
            count: 0,
            sequence_sum: 0,
            last_sequence,
            deleted_messages: deleted_messages(db, &thread_id)?,
            restarts,
            updates: Updates::default(),
            thread_id,
            agent_id,
        })
    }

    fn compact(&mut self, db: &Connection) -> Outcome<Batch> {
        let started = Instant::now();
        let mut batch = Batch::default();
        let agent_id: Option<String> = db
            .prepare_cached(&query("threadEventCompaction.compactBatch", &[]))?
            .query_row([&self.thread_id], |row| row.get("agent_id"))
            .optional()?;
        let Some(agent_id) = agent_id else {
            return Ok(Batch { leaves_thread: true, ..batch });
        };
        if !self.earlier_events_unchanged(db)? {
            if self.restarts >= MAX_RESTARTS {
                return Ok(Batch::failed("RestartLimit"));
            }
            *self = Progress::new(db, std::mem::take(&mut self.thread_id), agent_id, self.restarts + 1)?;
        }
        let mut statement =
            db.prepare_cached(&query("threadEventCompaction.compactBatchOrchestrationEvents", &[]))?;
        let mut rows = statement.query(params![self.thread_id, self.through, self.cutoff])?;
        let mut rewritten = Vec::new();
        let mut superseded = Vec::new();
        let mut read = 0;
        let mut reached_end = true;
        while let Some(row) = rows.next()? {
            if batch.events >= BATCH_EVENTS
                || read >= BATCH_BYTES
                || (batch.events > 0 && started.elapsed() >= BATCH_TIME)
            {
                reached_end = false;
                break;
            }
            let mut event = Event {
                sequence: row.get("sequence")?,
                event_id: row.get("event_id")?,
                command_id: row.get("command_id")?,
                aggregate_type: row.get("aggregate_type")?,
                aggregate_id: row.get("aggregate_id")?,
                event_type: row.get("event_type")?,
                occurred_at: row.get("occurred_at")?,
                payload: row.get("payload_json")?,
            };
            read += utf16_len(&event.payload);
            batch.events += 1;
            if let Some(payload) = self.fold_event(db, &event, &mut superseded)? {
                batch.bytes_before += event.payload.len();
                batch.bytes_after += payload.len();
                event.payload = payload;
                rewritten.push(event);
            }
        }
        drop(rows);
        replace_events(db, &rewritten)?;
        batch.rewritten = rewritten.len();
        batch.deleted = self.delete_superseded(db, &superseded)?;
        self.last_sequence = last_sequence(db, &self.thread_id)?;
        self.deleted_messages = deleted_messages(db, &self.thread_id)?;
        if reached_end {
            db.prepare_cached(&mutation("threadEventCompaction.upsertThreadEventCompaction", &[]))?
                .execute(params![self.thread_id, self.cutoff, clock::now_iso()])?;
            batch.completed_thread = true;
            batch.leaves_thread = true;
        }
        Ok(batch)
    }

    fn earlier_events_unchanged(&self, db: &Connection) -> Outcome<bool> {
        if deleted_messages(db, &self.thread_id)? != self.deleted_messages {
            return Ok(false);
        }
        if last_sequence(db, &self.thread_id)? == self.last_sequence {
            return Ok(true);
        }
        let (count, sum): (i64, f64) = db
            .prepare_cached(&query("threadEventCompaction.earlierEventsUnchanged", &[]))?
            .query_row(params![self.thread_id, self.through], |row| Ok((row.get("events")?, row.get("sequences")?)))?;
        Ok(count == self.count && sum == self.sequence_sum as f64)
    }

    fn fold_event(&mut self, db: &Connection, event: &Event, superseded: &mut Vec<i64>) -> Outcome<Option<String>> {
        let payload = stored_payload(&event.payload)?;
        let record = payload.as_object();
        let messages = event_messages(db, record)?;
        let branch = fold::event_branch(!self.latest.is_null(), &messages)?;
        let shown = Shown::new(&self.latest, &messages);
        let needed = match record {
            Some(record) if branch == "changes" => kept_changes(&shown, record, &messages)?,
            _ => None,
        };
        let deletable = event.event_type == CONVERSATION_UPDATED && is_generated_update(&event.command_id);
        self.updates.track(&shown, &messages, needed.as_deref(), branch, event.sequence, deletable, superseded);
        drop(shown);
        self.apply(db, branch, &messages)?;
        self.through = event.sequence;
        self.count += 1;
        self.sequence_sum += event.sequence;
        needed.map(|needed| with_kept_changes(&event.payload, payload, &needed)).transpose()
    }

    fn apply(&mut self, db: &Connection, branch: &str, messages: &Record) -> Outcome<()> {
        if self.latest.is_null() && matches!(branch, "message" | "changes") {
            self.latest = json!({
                "agentId": self.agent_id,
                "threadId": self.thread_id,
                "activeTurnId": null,
                "revision": 0,
                "messages": [],
            });
        }
        let (latest, _) = fold::fold_event(branch, self.latest.take(), messages)?;
        self.latest = latest;
        let imported = messages.get("importedMessage").and_then(|message| message.get("id"));
        let replayed: Vec<Value> = match imported.filter(|_| branch == "message") {
            Some(id) => messages_of(&self.latest).iter().filter(|message| message.get("id") == Some(id)).cloned().collect(),
            None => Vec::new(),
        };
        if current_messages(db, replayed.clone())? != replayed {
            return Err(Failure::message(UNAVAILABLE));
        }
        Ok(())
    }

    fn delete_superseded(&mut self, db: &Connection, sequences: &[i64]) -> Outcome<usize> {
        let mut remove = db.prepare_cached(&mutation("threadEventCompaction.deleteOrchestrationEvents", &[]))?;
        let mut activities = db.prepare_cached(&mutation("threadEventCompaction.deleteThreadActivities", &[]))?;
        let mut commands: Vec<String> = Vec::new();
        for sequence in sequences {
            let command = remove
                .query_row(params![sequence, self.thread_id, CONVERSATION_UPDATED], |row| row.get("command_id"))
                .optional()?;
            let Some(command) = command else {
                continue;
            };
            commands.push(command);
            activities.execute(params![self.thread_id, sequence])?;
            self.count -= 1;
            self.sequence_sum -= sequence;
        }
        delete_receipts_of(db, &commands)?;
        Ok(commands.len())
    }
}

fn last_sequence(db: &Connection, thread_id: &str) -> Outcome<i64> {
    Ok(db
        .prepare_cached(&query("threadEventCompaction.threadLastSequence", &[]))?
        .query_row([thread_id], |row| row.get("last"))?)
}

fn deleted_messages(db: &Connection, thread_id: &str) -> Outcome<i64> {
    Ok(db
        .prepare_cached(&query("threadEventCompaction.deletedMessageCount", &[]))?
        .query_row([thread_id], |row| row.get("deleted"))?)
}

fn replace_events(db: &Connection, events: &[Event]) -> Outcome<()> {
    let mut remove = db.prepare_cached(&mutation("conversationWriter.deleteOrchestrationEvents", &[]))?;
    let mut insert = db.prepare_cached(&mutation("threadEventCompaction.insertOrchestrationEvents", &[]))?;
    for event in events {
        remove.execute([event.sequence])?;
        insert.execute(params![
            event.sequence,
            event.event_id,
            event.command_id,
            event.aggregate_type,
            event.aggregate_id,
            event.event_type,
            event.occurred_at,
            event.payload
        ])?;
    }
    Ok(())
}

fn is_generated_update(command_id: &str) -> bool {
    let id = command_id.strip_prefix("conversation:").and_then(|rest| rest.strip_prefix(CONVERSATION_UPDATED));
    id.and_then(|rest| rest.strip_prefix(':')).is_some_and(|id| {
        id.len() == 36
            && id.bytes().enumerate().all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => byte == b'-',
                _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
            })
    })
}

fn messages_of(snapshot: &Value) -> &[Value] {
    list(snapshot.get("messages"))
}

fn list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn id_of(message: &Value) -> &str {
    message.get("id").and_then(Value::as_str).unwrap_or("")
}

fn event_messages(db: &Connection, record: Option<&Record>) -> Outcome<Record> {
    const SINGLE: [&str; 3] = ["appendedMessage", "streamedMessage", "importedMessage"];
    let field = |key: &str| record.and_then(|record| record.get(key));
    let snapshot = field("snapshot").filter(|snapshot| snapshot.is_object());
    let shown = snapshot.map(messages_of).unwrap_or_default();
    let single: Vec<&Value> = SINGLE.iter().filter_map(|key| field(key)).collect();
    let changed = list(field("changedMessages"));
    let raw = shown.iter().chain(single.iter().copied()).chain(changed).cloned().collect();
    let mut current = current_messages(db, raw)?;
    let mut entries = current.split_off(shown.len());
    let changed = entries.split_off(single.len());
    let mut request = Map::new();
    let snapshot = match snapshot {
        Some(value) => fold::snapshot_value_record(&json!({ "value": value, "messages": current }))
            .map_err(|_| Failure::message(UNAVAILABLE))?["snapshot"]
            .take(),
        None => Value::Null,
    };
    let mut entries = entries.into_iter();
    request.insert("snapshot".to_string(), snapshot);
    for key in SINGLE {
        let message = field(key).and_then(|_| entries.next()).unwrap_or(Value::Null);
        request.insert(key.to_string(), message);
    }
    request.insert("changedEntries".to_string(), Value::Array(changed));
    let kept: Option<Record> = record.map(|record| {
        let keys = ["activeTurnId", "removedMessageIds"];
        keys.iter().filter_map(|key| Some((key.to_string(), record.get(*key)?.clone()))).collect()
    });
    request.insert("record".to_string(), kept.map_or(Value::Null, Value::Object));
    match fold::assemble_event_from_record(&Value::Object(request)) {
        Ok(Value::Object(messages)) => Ok(messages),
        _ => Err(Failure::message(UNAVAILABLE)),
    }
}

type ById<'a> = HashMap<&'a str, (usize, &'a Value)>;

struct Shown<'a> {
    changed: ById<'a>,
    existing: ById<'a>,
}

fn by_id<'a>(messages: impl Iterator<Item = &'a Value>) -> ById<'a> {
    let mut found = ById::new();
    for message in messages {
        let entry = found.entry(id_of(message)).or_insert((0, message));
        *entry = (entry.0 + 1, message);
    }
    found
}

impl<'a> Shown<'a> {
    fn new(latest: &'a Value, messages: &'a Record) -> Shown<'a> {
        let changed = by_id(list(messages.get("changedMessages")).iter());
        let existing = by_id(messages_of(latest).iter().filter(|message| changed.contains_key(id_of(message))));
        Shown { changed, existing }
    }

    fn single(&self, id: &str) -> Option<(&'a Value, &'a Value)> {
        match (self.existing.get(id), self.changed.get(id)) {
            (Some((1, existing)), Some((1, changed))) => Some((existing, changed)),
            _ => None,
        }
    }
}

fn same_value(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len() && left.iter().zip(right).all(|(left, right)| same_value(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left.iter().zip(right).all(|((left_key, left), (right_key, right))| {
                    left_key == right_key && same_value(left, right)
                })
        }
        _ => left == right,
    }
}

fn removed_ids(messages: &Record) -> HashSet<&str> {
    list(messages.get("removedMessageIds")).iter().filter_map(Value::as_str).collect()
}

fn kept_changes(shown: &Shown<'_>, record: &Record, messages: &Record) -> Outcome<Option<Vec<bool>>> {
    if !record.get("changedMessages").is_some_and(Value::is_array) {
        return Ok(None);
    }
    let removed = removed_ids(messages);
    let mut unneeded = HashSet::new();
    for id in shown.changed.keys().filter(|id| !removed.contains(*id)) {
        if let Some((existing, changed)) = shown.single(id)
            && same_value(&fold::merge_live(existing, changed)?, existing)
        {
            unneeded.insert(*id);
        }
    }
    if unneeded.is_empty() {
        return Ok(None);
    }
    let entries = list(messages.get("changedEntries"));
    let mut needed: Vec<bool> =
        entries.iter().map(|entry| entry.is_null() || !unneeded.contains(id_of(entry))).collect();
    let keeps_message = entries.iter().zip(&needed).any(|(entry, needed)| *needed && !entry.is_null());
    let changes_turn = messages.get("hasActiveTurnChange") == Some(&Value::Bool(true));
    if !keeps_message
        && removed.is_empty()
        && !changes_turn
        && let Some(position) = entries.iter().position(|entry| !entry.is_null())
    {
        needed[position] = true;
    }
    Ok(needed.contains(&false).then_some(needed))
}

fn finite_numbers(text: &str) -> Cow<'_, str> {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)"(?:[^"\\]|\\.)*"|-?\d[\d.eE+-]*"#).expect("The token pattern is valid.")
    });
    TOKENS.replace_all(text, |token: &Captures<'_>| {
        let is_infinite = token[0].parse::<f64>().is_ok_and(f64::is_infinite);
        if is_infinite { "null".to_string() } else { token[0].to_string() }
    })
}

fn stored_payload(text: &str) -> serde_json::Result<Value> {
    let listed = format!("[{text}]");
    let mut payload = stored_json(&listed).or_else(|_| stored_json(&finite_numbers(&listed)))?;
    Ok(payload[0].take())
}

fn array_index(key: &str) -> Option<u32> {
    key.parse().ok().filter(|index: &u32| *index < u32::MAX && index.to_string() == key)
}

fn js_value(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(js_value).collect(),
        Value::Object(fields) => {
            let (mut indexes, names): (Vec<_>, Vec<_>) = fields
                .into_iter()
                .map(|(key, field)| (key, js_value(field)))
                .partition(|(key, _)| array_index(key).is_some());
            indexes.sort_by_key(|(key, _)| array_index(key));
            indexes.into_iter().chain(names).collect()
        }
        Value::Number(number) => number_value(number.as_f64().unwrap_or_default()),
        other => other,
    }
}

fn with_kept_changes(text: &str, mut payload: Value, needed: &[bool]) -> Outcome<String> {
    let mut kept = payload["changedMessages"].take();
    let mut needed = needed.iter();
    if let Some(entries) = kept.as_array_mut() {
        entries.retain(|_| needed.next() == Some(&true));
    }
    let marked = replace_lone_surrogates(text, |unit| HALF_MARK.to_string() + &unit.to_ascii_lowercase());
    if marked != text {
        payload = stored_payload(&marked)?;
    }
    payload["changedMessages"] = kept;
    Ok(encode_js_json(&js_value(payload))?.replace(HALF_MARK, "\\u"))
}

impl Updates {
    #[expect(clippy::too_many_arguments, reason = "One event has these parts.")]
    fn track(
        &mut self,
        shown: &Shown<'_>,
        messages: &Record,
        needed: Option<&[bool]>,
        branch: &str,
        sequence: i64,
        deletable: bool,
        superseded: &mut Vec<i64>,
    ) {
        if branch == "snapshot" {
            self.last.clear();
            return;
        }
        if branch != "changes" {
            let single = ["streamedMessage", "appendedMessage", "importedMessage"];
            if let Some(message) = single.iter().filter_map(|key| messages.get(*key)).find(|entry| !entry.is_null()) {
                self.last.remove(id_of(message));
            }
            return;
        }
        let removed = removed_ids(messages);
        self.last.retain(|id, _| !removed.contains(id.as_str()));
        let entries = list(messages.get("changedEntries"));
        let entries: Vec<&Value> = entries
            .iter()
            .enumerate()
            .filter(|(index, _)| needed.is_none_or(|needed| needed.get(*index) == Some(&true)))
            .map(|(_, entry)| entry)
            .collect();
        let changed: Vec<&Value> = entries.iter().copied().filter(|entry| !entry.is_null()).collect();
        let is_single = |id: &str| shown.single(id).is_some() && !removed.contains(id);
        let sets_turn = messages.get("activeTurnId").is_some_and(|turn| turn.is_string() || turn.is_null());
        let tracked = deletable
            && removed.is_empty()
            && !changed.is_empty()
            && changed.len() == entries.len()
            && changed.iter().all(|message| is_single(id_of(message)));
        for message in &changed {
            let id = id_of(message);
            let previous = self.last.remove(id);
            if !is_single(id) {
                continue;
            }
            let keys: Vec<String> = message.as_object().into_iter().flat_map(Map::keys).cloned().collect();
            if let Some((previous, previous_keys)) = previous
                && sets_turn
                && previous_keys.iter().all(|key| keys.contains(key))
            {
                self.supersede(previous, superseded);
            }
            if tracked {
                self.last.insert(id.to_string(), (sequence, keys));
            }
        }
        if tracked {
            self.open.insert(sequence, changed.len());
        }
    }

    fn supersede(&mut self, sequence: i64, superseded: &mut Vec<i64>) {
        if let Some(open) = self.open.get_mut(&sequence) {
            *open -= 1;
            if *open == 0 {
                self.open.remove(&sequence);
                superseded.push(sequence);
            }
        }
    }
}
