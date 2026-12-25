use super::Mailbox;
use super::files::is_expired_draft;
use super::persist::Write;
use super::records::{filled_text, is_queued, is_truthy, optional_text, remove_field, set_field, text};
use super::rows::Rows;
use super::stored::{js_date_millis, read_state};
use crate::args::Args;
use crate::conversation::writer::messages::unavailable;
use crate::failure::{Failure, Outcome};
use crate::js_json::marked_text;
use crate::js_text::utf16_len;
use crate::limits::ROUTINE_NAME;
use rusqlite::Connection;
use serde_json::{Map, Number, Value, json};
use std::collections::{HashMap, HashSet};

const IDENTIFIER: usize = 128;
const ACCOUNT_NAME: usize = 120;
const MAX_WHOLE_ORDER: f64 = 9.0e15;

fn rename_fields(record: &mut Value, names: &[(&str, &str)]) {
    let Some(fields) = record.as_object_mut().filter(|fields| names.iter().any(|(old, _)| fields.contains_key(*old)))
    else {
        return;
    };
    let has_new: HashSet<&str> = names.iter().map(|(_, new)| *new).filter(|new| fields.contains_key(*new)).collect();
    let mut renamed = Map::new();
    for (key, value) in std::mem::take(fields) {
        match names.iter().find(|(old, _)| *old == key) {
            None => {
                renamed.insert(key, value);
            }
            Some((_, new)) if !has_new.contains(new) => {
                renamed.insert(new.to_string(), value);
            }
            Some(_) => {}
        }
    }
    *fields = renamed;
}

fn object_or_null(value: &mut Value) -> bool {
    if !value.is_object() {
        *value = Value::Null;
    }
    value.is_object()
}

fn make_actor_current(actor: &mut Value) {
    if !object_or_null(actor) {
        return;
    }
    rename_fields(actor, &[("botId", "agentId")]);
    if text(actor, "kind") == "bot" {
        set_field(actor, "kind", json!("agent"));
    }
}

fn shorten_routine_name(sender: &mut Value) {
    let name = optional_text(sender, "routineName").filter(|_| text(sender, "kind") == "routine");
    if let Some(name) = name.filter(|name| name.chars().count() > ROUTINE_NAME) {
        let name: String = name.chars().take(ROUTINE_NAME).collect();
        set_field(sender, "routineName", json!(name));
    }
}

fn is_member_in_limits(member: &Value, length: impl Fn(&str) -> usize) -> bool {
    filled_text(member, "id").is_some_and(|id| length(id) <= IDENTIFIER)
        && optional_text(member, "name").is_some_and(|name| length(name) <= ACCOUNT_NAME)
}

fn make_message_current(message: &mut Value) {
    if !object_or_null(message) {
        return;
    }
    let member = remove_field(message, "senderMember");
    let mut sender = message.get_mut("sender").map(Value::take).unwrap_or_default();
    make_actor_current(&mut sender);
    shorten_routine_name(&mut sender);
    set_field(message, "sender", sender);
    if let Some(member) = member.filter(|member| is_member_in_limits(member, |text| text.chars().count())) {
        set_field(message, "senderMember", member);
    }
    if optional_text(message, "replyToMessageId") == Some("") {
        set_field(message, "replyToMessageId", Value::Null);
    }
}

fn make_reaction_current(reaction: &mut Value) {
    if !object_or_null(reaction) {
        return;
    }
    rename_fields(reaction, &[("botId", "agentId")]);
    if let Some(actor) = reaction.get_mut("actor") {
        make_actor_current(actor);
    }
}

fn rows_of<'a>(state: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
    state.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten()
}

fn make_state_current(state: &mut Value) {
    rename_fields(state, &[("pausedBotIds", "pausedAgentIds")]);
    rows_of(state, "messages").for_each(make_message_current);
    for delivery in rows_of(state, "deliveries").filter_map(|row| object_or_null(row).then_some(row)) {
        rename_fields(delivery, &[("recipientBotId", "recipientAgentId")]);
    }
    for file in rows_of(state, "generatedAttachments").filter_map(|row| object_or_null(row).then_some(row)) {
        rename_fields(file, &[("ownerBotId", "ownerAgentId")]);
    }
    rows_of(state, "reactions").for_each(make_reaction_current);
}

fn has_text(record: &Value, key: &str) -> bool {
    record.get(key).is_some_and(Value::is_string)
}

fn has_texts(record: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|key| has_text(record, key))
}

fn has_nullable_text(record: &Value, key: &str) -> bool {
    record.get(key).is_some_and(|value| value.is_string() || value.is_null())
}

fn is_absent_or(record: &Value, key: &str, is_valid: impl Fn(&Value) -> bool) -> bool {
    record.get(key).is_none_or(is_valid)
}

fn are_optional_texts(record: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|key| is_absent_or(record, key, Value::is_string))
}

fn is_text_list(value: &Value) -> bool {
    value.as_array().is_some_and(|items| items.iter().all(Value::is_string))
}

fn is_one_of(record: &Value, key: &str, known: &[&str]) -> bool {
    optional_text(record, key).is_some_and(|text| known.contains(&text))
}

fn is_file(file: &Value) -> bool {
    has_texts(file, &["id", "name", "mimeType", "path", "sha256"])
        && file.get("size").and_then(Value::as_f64).is_some_and(f64::is_finite)
        && is_one_of(file, "kind", &["image", "file"])
        && is_one_of(file, "previewKind", &["image", "pdf", "text", "none"])
        && are_optional_texts(file, &["previewUrl", "deletedAt"])
}

fn is_draft(draft: &Value) -> bool {
    is_file(draft)
        && has_text(draft, "createdAt")
        && are_optional_texts(draft, &["ownerEditId"])
        && is_absent_or(draft, "preserveOnRestart", Value::is_boolean)
}

fn is_generated(file: &Value) -> bool {
    is_file(file)
        && are_optional_texts(file, &["ownerAgentId"])
        && is_absent_or(file, "ownerThreadId", |thread| thread.is_string() || thread.is_null())
}

fn is_origin(origin: &Value) -> bool {
    has_texts(origin, &["linkId", "authorId", "authorName", "platformMessageId"])
        && is_absent_or(origin, "mentioned", Value::is_boolean)
        && is_absent_or(origin, "replyTo", |reply| has_texts(reply, &["authorName", "text", "sentAt"]))
}

fn is_sender(sender: &Value) -> bool {
    match text(sender, "kind") {
        "user" => true,
        "agent" => has_text(sender, "agentId"),
        "routine" => has_texts(sender, &["routineId", "runId", "routineName", "scheduledFor"]),
        _ => false,
    }
}

fn is_message(message: &Value) -> bool {
    has_texts(message, &["id", "text", "createdAt"])
        && message.get("sender").is_some_and(is_sender)
        && message.get("attachments").and_then(Value::as_array).is_some_and(|files| files.iter().all(is_file))
        && has_nullable_text(message, "replyToMessageId")
        && are_optional_texts(message, &["channelId", "taskId", "senderTaskId"])
        && ["messaging", "messagingReturn"].iter().all(|key| is_absent_or(message, key, is_origin))
        && ["heldRequestIds", "requesterIds"].iter().all(|key| is_absent_or(message, key, is_text_list))
        && is_absent_or(message, "senderMember", |member| is_member_in_limits(member, utf16_len))
        && is_absent_or(message, "voiceRecording", is_file)
        && is_absent_or(message, "expectsReply", |value| *value == json!(false))
        && ["welcome", "agentSetup"].iter().all(|key| is_absent_or(message, key, |value| *value == json!(true)))
}

fn are_outcomes(outcomes: &Value) -> bool {
    let is_outcome = |outcome: &Value| {
        is_one_of(outcome, "action", &["save", "cancel"]) && are_optional_texts(outcome, &["saveHash"])
    };
    outcomes.as_object().is_some_and(|outcomes| outcomes.values().all(is_outcome))
}

fn is_resume(resume: &Value) -> bool {
    has_texts(resume, &["turnId", "workSteps"]) && resume.get("previousTurnIds").is_some_and(is_text_list)
}

fn is_plan(plan: &Value) -> bool {
    plan.get("turnIds").is_some_and(is_text_list) && is_absent_or(plan, "queued", |queued| *queued == json!(true))
}

fn is_delivery(db: &Connection, delivery: &Value) -> Outcome<bool> {
    let statuses = ["queued", "starting", "running", "completed", "failed", "interrupted", "cancelled"];
    let is_valid = has_texts(delivery, &["id", "messageId", "recipientAgentId", "createdAt"])
        && is_one_of(delivery, "status", &statuses)
        && ["turnId", "error"].iter().all(|key| has_nullable_text(delivery, key))
        && are_optional_texts(delivery, &["editId", "steeredAt"])
        && is_absent_or(delivery, "finishedEditOutcomes", are_outcomes)
        && is_absent_or(delivery, "queueOrder", |order| order.as_f64().is_some_and(f64::is_finite))
        && (delivery.get("steerFallback").is_none()
            || is_one_of(delivery, "steerFallback", &["provider-unsupported", "steer-failed"]))
        && is_absent_or(delivery, "resumeAfterUsageLimit", is_resume)
        && is_absent_or(delivery, "planContinuation", is_plan);
    match optional_text(delivery, "steeredAt").filter(|_| is_valid) {
        Some(steered_at) => Ok(js_date_millis(db, steered_at)?.is_some()),
        None => Ok(is_valid),
    }
}

fn is_actor(actor: &Value) -> bool {
    match text(actor, "kind") {
        "user" => true,
        "agent" => filled_text(actor, "agentId").is_some(),
        _ => false,
    }
}

fn is_reaction(db: &Connection, reaction: &Value) -> Outcome<bool> {
    let is_valid =
        has_texts(reaction, &["agentId", "messageId", "updatedAt"]) && is_absent_or(reaction, "actor", is_actor);
    match optional_text(reaction, "emoji").filter(|_| is_valid) {
        Some(emoji) => is_emoji(db, emoji),
        None => Ok(false),
    }
}

fn is_emoji(db: &Connection, emoji: &str) -> Outcome<bool> {
    Ok(db.prepare_cached("SELECT openbot_is_message_reaction(?1) = 1")?.query_row([emoji], |row| row.get(0))?)
}

fn all_valid(state: &Value, key: &str, is_valid: impl Fn(&Value) -> Outcome<bool>) -> Outcome<bool> {
    let Some(rows) = state.get(key).and_then(Value::as_array) else {
        return Ok(false);
    };
    for row in rows {
        if !is_valid(row)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_state(db: &Connection, state: &Value) -> Outcome<bool> {
    let has_version = matches!(state.get("version").and_then(Value::as_i64), Some(1..=3));
    let has_keys =
        state.get("idempotency").and_then(Value::as_object).is_some_and(|keys| keys.values().all(Value::is_string));
    Ok(has_version
        && has_keys
        && state.get("pausedAgentIds").is_some_and(is_text_list)
        && all_valid(state, "messages", |message| Ok(is_message(message)))?
        && all_valid(state, "deliveries", |delivery| is_delivery(db, delivery))?
        && all_valid(state, "drafts", |draft| Ok(is_draft(draft)))?
        && (state.get("generatedAttachments").is_none()
            || all_valid(state, "generatedAttachments", |file| Ok(is_generated(file)))?)
        && all_valid(state, "reactions", |reaction| is_reaction(db, reaction))?)
}

fn row_id(row: &Value) -> Value {
    json!(optional_text(row, "id").or_else(|| optional_text(row, "messageId")))
}

struct Reader<'a> {
    db: &'a Connection,
    skipped: Vec<Value>,
}

impl Reader<'_> {
    fn keep(&mut self, rows: &mut Value, kind: &str, is_readable: impl Fn(&Value) -> Outcome<bool>) -> Outcome<()> {
        let mut kept = Vec::new();
        for row in rows.as_array_mut().map(std::mem::take).unwrap_or_default() {
            if is_readable(&row)? {
                kept.push(row);
            } else {
                self.skipped.push(json!({ "kind": kind, "id": row_id(&row) }));
            }
        }
        *rows = Value::Array(kept);
        Ok(())
    }

    fn keep_keys(&mut self, keys: &mut Value, skipped_messages: &HashSet<String>) {
        let mut kept = Map::new();
        for (key, message_id) in keys.as_object_mut().map(std::mem::take).unwrap_or_default() {
            if message_id.as_str().is_some_and(|id| !skipped_messages.contains(id)) {
                kept.insert(key, message_id);
            } else {
                self.skipped.push(json!({ "kind": "idempotency", "id": message_id }));
            }
        }
        *keys = Value::Object(kept);
    }

    fn keep_readable(&mut self, state: &mut Value) -> Outcome<()> {
        let db = self.db;
        self.keep(&mut state["messages"], "message", |message| Ok(is_message(message)))?;
        let skipped: HashSet<String> =
            self.skipped.iter().filter_map(|row| optional_text(row, "id")).map(str::to_string).collect();
        let kept: HashSet<String> = rows_of(state, "messages").map(|message| text(message, "id").to_string()).collect();
        self.keep(&mut state["deliveries"], "delivery", |delivery| {
            let message_id = text(delivery, "messageId");
            Ok(!skipped.contains(message_id) && kept.contains(message_id) && is_delivery(db, delivery)?)
        })?;
        self.keep(&mut state["drafts"], "draft", |draft| Ok(is_draft(draft)))?;
        self.keep(&mut state["generatedAttachments"], "generated-attachment", |file| Ok(is_generated(file)))?;
        self.keep(&mut state["pausedAgentIds"], "paused-agent", |agent| Ok(agent.is_string()))?;
        self.keep_keys(&mut state["idempotency"], &skipped);
        self.keep(&mut state["reactions"], "reaction", |reaction| is_reaction(db, reaction))
    }
}

fn order_value(order: f64) -> Value {
    if order.fract() == 0.0 && order.abs() < MAX_WHOLE_ORDER {
        return Value::from(order as i64);
    }
    Number::from_f64(order).map_or(Value::Null, Value::Number)
}

fn normalize(state: &mut Value) {
    set_field(state, "version", json!(3));
    if state.get("generatedAttachments").is_none() {
        set_field(state, "generatedAttachments", json!([]));
    }
    let mut next_orders: HashMap<String, f64> = HashMap::new();
    for delivery in rows_of(state, "deliveries") {
        let next = next_orders.entry(text(delivery, "recipientAgentId").to_string()).or_insert(0.0);
        let order = delivery.get("queueOrder").and_then(Value::as_f64).unwrap_or(*next);
        *next = next.max(order + 1.0);
        set_field(delivery, "queueOrder", order_value(order));
    }
    for reaction in rows_of(state, "reactions").filter(|reaction| reaction.get("actor").is_none()) {
        set_field(reaction, "actor", json!({ "kind": "user" }));
    }
}

struct Stored {
    rows: Rows,
    skipped: Vec<Value>,
    is_changed: bool,
}

fn read_stored(db: &Connection) -> Outcome<Option<Stored>> {
    let Some(mut state) = read_state(db)? else {
        return Ok(None);
    };
    let before = marked_text(&state)?;
    let mut reader = Reader { db, skipped: Vec::new() };
    make_state_current(&mut state);
    reader.keep_readable(&mut state)?;
    normalize(&mut state);
    let is_changed = marked_text(&state)? != before;
    let mut rows = Rows::from_state(state)?;
    rows.learn_dates(db)?;
    Ok(Some(Stored { rows, skipped: reader.skipped, is_changed }))
}

fn load(mailbox: &mut Mailbox, db: &Connection) -> Outcome {
    let Some(stored) = read_stored(db)? else {
        return Ok(json!({ "stored": false, "skippedRows": [] }));
    };
    mailbox.rows.replace(stored.rows);
    if stored.skipped.is_empty() && stored.is_changed {
        mailbox.persist(db, Write::new("mailbox.normalized").everything())?;
    }
    Ok(json!({ "stored": true, "skippedRows": stored.skipped }))
}

fn read_legacy(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let mut rows = Rows::default();
    if !args.is_missing(1) {
        let mut state = args.value(1).clone();
        make_state_current(&mut state);
        if !is_state(db, &state)? {
            return Err(Failure::text("error.backend.mailboxStateCorrupt"));
        }
        normalize(&mut state);
        rows = Rows::from_state(state)?;
        rows.learn_dates(db)?;
    }
    mailbox.rows.replace(rows);
    Ok(Value::Null)
}

fn import_legacy(mailbox: &mut Mailbox, db: &Connection) -> Outcome {
    let command = "legacy-import:mailbox:v1".to_string();
    mailbox.persist(db, Write::new("mailbox.legacy-imported").command(command).everything())?;
    Ok(Value::Null)
}

fn hold_stored_edits(mailbox: &mut Mailbox, now: f64) {
    let edits: Vec<(String, String)> = mailbox
        .rows
        .open_deliveries()
        .filter(|delivery| is_queued(delivery))
        .filter_map(|delivery| Some((text(delivery, "id").to_string(), filled_text(delivery, "editId")?.to_string())))
        .collect();
    for (delivery_id, edit_id) in edits {
        mailbox.hold_edit(&delivery_id, &edit_id, now);
    }
}

fn is_kept_draft(mailbox: &Mailbox, draft: &Value, now: f64) -> bool {
    (is_truthy(draft, "preserveOnRestart") && !is_expired_draft(draft, now))
        || filled_text(draft, "ownerEditId").is_some_and(|edit_id| mailbox.has_edit(edit_id))
}

fn clear_drafts(mailbox: &mut Mailbox, db: &Connection, now: f64) -> Outcome {
    hold_stored_edits(mailbox, now);
    let ids = |keeps: bool| -> Vec<String> {
        let drafts = mailbox.rows.drafts().iter().filter(|draft| is_kept_draft(mailbox, draft, now) == keeps);
        drafts.map(|draft| text(draft, "id").to_string()).collect()
    };
    let (kept, gone) = (ids(true), ids(false));
    if !gone.is_empty() {
        let all = mailbox.rows.drafts().iter().map(|draft| text(draft, "id").to_string());
        mailbox.changes.drafts.extend(all);
        mailbox.rows.take_drafts(&gone.iter().map(String::as_str).collect());
        mailbox.persist(db, Write::new("mailbox.drafts-cleared"))?;
    }
    Ok(json!({ "keptDraftIds": kept }))
}

fn restore(mailbox: &mut Mailbox, db: &Connection) -> Outcome {
    let stored = read_stored(db)?.ok_or_else(unavailable)?;
    mailbox.rows.replace(stored.rows);
    mailbox.generation += 1;
    if db.is_autocommit() {
        mailbox.forget_changes();
    }
    Ok(Value::Null)
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "load" => load(mailbox, db),
        "readLegacy" => read_legacy(mailbox, db, args),
        "importLegacy" => import_legacy(mailbox, db),
        "clearDrafts" => clear_drafts(mailbox, db, args.number(1)?),
        "restore" => restore(mailbox, db),
        _ => Err(Failure::unknown(name)),
    }
}
