use super::messages::{text, unavailable};
use crate::catalog::{mutation, query};
use crate::clock::{now_iso, uuid};
use crate::failure::{Failure, Outcome};
use crate::js_json::{parse, plain_input, plain_text};
use crate::js_text::js_number_text;
use crate::orchestration::{Event, dispatch, supersede_aggregate_events};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const QUEUE_ROW: &str = "__mailbox__";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    messages: Vec<Value>,
    deliveries: Vec<Value>,
    #[serde(default)]
    drafts: Vec<Value>,
    #[serde(default)]
    generated_attachments: Vec<Value>,
    #[serde(default)]
    paused_agent_ids: Vec<String>,
    #[serde(default)]
    idempotency: Map<String, Value>,
    #[serde(default)]
    reactions: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Changes {
    message_ids: Vec<String>,
    delivery_ids: Vec<String>,
    draft_ids: Vec<String>,
    generated_attachment_ids: Vec<String>,
    reaction_keys: Vec<String>,
    idempotency_upserts: Vec<(String, String)>,
    idempotency_deletes: Vec<String>,
}

#[derive(Deserialize)]
struct Counts {
    messages: usize,
    deliveries: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailboxInput {
    command_id: String,
    event_type: String,
    #[serde(deserialize_with = "plain_input")]
    state: State,
    #[serde(default, deserialize_with = "plain_input")]
    changes: Option<Changes>,
    counts: Option<Counts>,
    #[serde(default, deserialize_with = "plain_input")]
    file_deletions: Vec<String>,
}

pub fn write_mailbox(db: &Connection, input: &MailboxInput) -> Outcome<bool> {
    let state = &input.state;
    let counts = input
        .counts
        .as_ref()
        .map_or((state.messages.len(), state.deliveries.len()), |counts| (counts.messages, counts.deliveries));
    let event = Event {
        aggregate_type: "mailbox",
        aggregate_id: "mailbox",
        event_type: input.event_type.clone(),
        occurred_at: None,
        payload: json!({ "messages": counts.0, "deliveries": counts.1 }),
    };
    let mut written = false;
    dispatch(db, &input.command_id, &[event], |db, sequences| {
        let sequence = sequences.first().copied().unwrap_or(0);
        supersede_aggregate_events(db, "mailbox", "mailbox", sequence)?;
        let writer = Writer { db, sequence };
        match &input.changes {
            Some(changes) => writer.apply(state, changes)?,
            None => writer.replace(state)?,
        }
        writer.write_queue(&state.paused_agent_ids)?;
        for path in &input.file_deletions {
            writer.run("insertFileDeletionOutbox", &[&uuid(), path, &input.event_type, &now_iso()])?;
        }
        written = true;
        Ok(Value::Null)
    })?;
    Ok(written)
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.as_f64().map_or_else(|| number.to_string(), js_number_text),
        Some(Value::Array(items)) => {
            let texts: Vec<String> =
                items.iter().map(|item| if item.is_null() { String::new() } else { js_string(Some(item)) }).collect();
            texts.join(",")
        }
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn field(item: &Value, key: &str) -> String {
    js_string(item.get(key))
}

fn id(item: &Value) -> String {
    field(item, "id")
}

fn attachments(message: &Value) -> impl Iterator<Item = &Value> {
    message.get("attachments").and_then(Value::as_array).into_iter().flatten()
}

fn reaction_parts(reaction: &Value) -> [String; 4] {
    let actor = reaction.get("actor").unwrap_or(&Value::Null);
    let kind = text(actor, "kind").unwrap_or_default().to_string();
    let agent = if kind == "agent" { field(actor, "agentId") } else { String::new() };
    [field(reaction, "agentId"), field(reaction, "messageId"), kind, agent]
}

pub fn reaction_key(reaction: &Value) -> Outcome<String> {
    Ok(plain_text(&reaction_parts(reaction))?.into_string())
}

fn latest_by_key<'a>(
    rows: &'a [Value],
    wanted: &[String],
    key: impl Fn(&Value) -> Outcome<String>,
) -> Outcome<Vec<&'a Value>> {
    let wanted: HashSet<&str> = wanted.iter().map(String::as_str).collect();
    let mut positions = HashMap::new();
    let mut latest = Vec::new();
    if wanted.is_empty() {
        return Ok(latest);
    }
    for row in rows {
        let key = key(row)?;
        if !wanted.contains(key.as_str()) {
            continue;
        }
        let position = *positions.entry(key).or_insert(latest.len());
        if position < latest.len() {
            latest[position] = row;
        } else {
            latest.push(row);
        }
    }
    Ok(latest)
}

struct Rows<'a> {
    messages: Vec<&'a Value>,
    deliveries: Vec<&'a Value>,
    reactions: Vec<&'a Value>,
    drafts: Vec<&'a Value>,
    generated: Vec<&'a Value>,
}

struct Writer<'a> {
    db: &'a Connection,
    sequence: i64,
}

impl Writer<'_> {
    fn run(&self, name: &str, values: &[&str]) -> Outcome<()> {
        let sql = mutation(&format!("mailboxProjection.{name}"), &[]);
        self.db.prepare_cached(&sql)?.execute(params_from_iter(values))?;
        Ok(())
    }

    fn stored_keys<const N: usize>(&self, table: &str, columns: [&str; N], filter: &str) -> Outcome<Vec<[String; N]>> {
        let sql = query("mailboxProjection.deleteRowsNotIn", &[&columns.join(", "), table, filter]);
        let mut statement = self.db.prepare_cached(&sql)?;
        let rows = statement.query_map((), |row| {
            let mut key = [const { String::new() }; N];
            for (index, part) in key.iter_mut().enumerate() {
                *part = row.get(index)?;
            }
            Ok(key)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn replace(&self, state: &State) -> Outcome<()> {
        let ids = |rows: &[Value]| rows.iter().map(id).collect::<HashSet<_>>();
        let (messages, deliveries) = (ids(&state.messages), ids(&state.deliveries));
        for [key] in self.stored_keys("projection_deliveries", ["delivery_id"], "1")? {
            if !deliveries.contains(&key) {
                self.run("deleteDeliveries", &[&key])?;
            }
        }
        for [key] in self.stored_keys("projection_mailbox_messages", ["message_id"], "1")? {
            if !messages.contains(&key) {
                self.run("deleteMailboxMessages", &[&key])?;
            }
        }
        let reactions: HashSet<_> = state.reactions.iter().map(reaction_parts).collect();
        let columns = ["agent_id", "message_id", "actor_kind", "actor_agent_id"];
        for key in self.stored_keys("projection_reactions", columns, "1")? {
            if !reactions.contains(&key) {
                self.run("deleteReactions", &key.each_ref().map(String::as_str))?;
            }
        }
        let owned = state.drafts.iter().chain(&state.generated_attachments);
        let kept: HashSet<_> = state.messages.iter().flat_map(attachments).chain(owned).map(id).collect();
        let filter = "owner_kind IN ('mailbox-message', 'draft', 'generated')";
        for key in self.stored_keys("projection_attachments", ["attachment_id", "owner_kind", "owner_id"], filter)? {
            if !kept.contains(&key[0]) {
                self.run("deleteAttachments", &key.each_ref().map(String::as_str))?;
            }
        }
        self.write_rows(&Rows {
            messages: state.messages.iter().collect(),
            deliveries: state.deliveries.iter().collect(),
            reactions: state.reactions.iter().collect(),
            drafts: state.drafts.iter().collect(),
            generated: state.generated_attachments.iter().collect(),
        })?;
        for [key] in self.stored_keys("projection_mailbox_idempotency", ["idempotency_key"], "1")? {
            if !state.idempotency.contains_key(&key) {
                self.run("deleteMailboxIdempotency", &[&key])?;
            }
        }
        for (key, message) in &state.idempotency {
            self.run("upsertMailboxIdempotency", &[key, message.as_str().ok_or_else(unavailable)?])?;
        }
        Ok(())
    }

    fn apply(&self, state: &State, changes: &Changes) -> Outcome<()> {
        let by_id = |rows, wanted| latest_by_key(rows, wanted, |row| Ok(id(row)));
        let rows = Rows {
            messages: by_id(&state.messages, &changes.message_ids)?,
            deliveries: by_id(&state.deliveries, &changes.delivery_ids)?,
            reactions: latest_by_key(&state.reactions, &changes.reaction_keys, reaction_key)?,
            drafts: by_id(&state.drafts, &changes.draft_ids)?,
            generated: by_id(&state.generated_attachments, &changes.generated_attachment_ids)?,
        };
        let deliveries: HashSet<String> = rows.deliveries.iter().map(|row| id(row)).collect();
        for key in changes.delivery_ids.iter().filter(|key| !deliveries.contains(*key)) {
            self.run("deleteDeliveries", &[key])?;
        }
        self.delete_replaced_attachments(&rows.messages, &changes.message_ids)?;
        let reactions = rows.reactions.iter().map(|row| reaction_key(row)).collect::<Outcome<HashSet<_>>>()?;
        for key in changes.reaction_keys.iter().filter(|key| !reactions.contains(*key)) {
            let parts: Vec<String> = serde_json::from_str(key).map_err(|_| unavailable())?;
            let [agent, message, kind, actor, ..] = parts.as_slice() else {
                return Err(unavailable());
            };
            self.run("deleteReactions", &[agent, message, kind, actor])?;
        }
        for (keys, kept, kind) in [
            (&changes.draft_ids, &rows.drafts, "draft"),
            (&changes.generated_attachment_ids, &rows.generated, "generated"),
        ] {
            for key in keys.iter().filter(|key| !kept.iter().any(|row| id(row) == **key)) {
                self.run("deleteAttachments", &[key, kind, key])?;
            }
        }
        self.write_rows(&rows)?;
        for key in &changes.idempotency_deletes {
            self.run("deleteMailboxIdempotency", &[key])?;
        }
        for (key, message) in &changes.idempotency_upserts {
            self.run("upsertMailboxIdempotency", &[key, message])?;
        }
        Ok(())
    }

    fn delete_replaced_attachments(&self, messages: &[&Value], changed: &[String]) -> Outcome<()> {
        let by_id: HashMap<String, &Value> = messages.iter().map(|message| (id(message), *message)).collect();
        for key in changed {
            let message = by_id.get(key);
            let kept: HashSet<String> = message.into_iter().flat_map(|message| attachments(message)).map(id).collect();
            for attachment in self.stored_attachments(key)?.iter().filter(|attachment| !kept.contains(*attachment)) {
                self.run("deleteAttachments", &[attachment, "mailbox-message", key])?;
            }
            if message.is_none() {
                self.run("deleteMailboxMessages", &[key])?;
            }
        }
        Ok(())
    }

    fn stored_attachments(&self, message: &str) -> Outcome<Vec<String>> {
        let stored: Option<String> = self
            .db
            .prepare_cached("SELECT message_json FROM projection_mailbox_messages WHERE message_id = ?")?
            .query_row([message], |row| row.get("message_json"))
            .optional()?;
        let message = stored.map(|json| parse::<Value>(&json)).transpose()?.unwrap_or(Value::Null);
        Ok(attachments(&message).filter_map(|attachment| text(attachment, "id")).map(str::to_string).collect())
    }

    fn write_rows(&self, rows: &Rows) -> Outcome<()> {
        for message in &rows.messages {
            self.write_message(message).map_err(hidden_error)?;
        }
        for delivery in &rows.deliveries {
            self.write_delivery(delivery).map_err(hidden_error)?;
        }
        for reaction in &rows.reactions {
            let [agent, message, kind, actor] = reaction_parts(reaction);
            let sql = mutation("mailboxProjection.upsertReactions", &[]);
            let (emoji, updated_at) = (field(reaction, "emoji"), field(reaction, "updatedAt"));
            self.db.prepare_cached(&sql)?.execute(params![
                agent,
                message,
                kind,
                actor,
                emoji,
                updated_at,
                self.sequence
            ])?;
        }
        for message in &rows.messages {
            for attachment in attachments(message) {
                self.write_attachment(attachment, "mailbox-message", &id(message), &owner_time(message))?;
            }
        }
        for draft in &rows.drafts {
            self.write_attachment(draft, "draft", &id(draft), &owner_time(draft))?;
        }
        let now = now_iso();
        for item in &rows.generated {
            self.write_attachment(item, "generated", &id(item), &now)?;
        }
        Ok(())
    }

    fn write_message(&self, message: &Value) -> Outcome<()> {
        let sender = message.get("sender").unwrap_or(&Value::Null);
        let given = |key: &str| sender.get(key).map(|value| js_string(Some(value)));
        self.db.prepare_cached(&mutation("mailboxProjection.upsertMailboxMessages", &[]))?.execute(params![
            id(message),
            given("kind"),
            given("agentId").filter(|_| !sender["agentId"].is_null()),
            field(message, "text"),
            text(message, "replyToMessageId"),
            field(message, "createdAt"),
            plain_text(message)?,
            self.sequence,
        ])?;
        Ok(())
    }

    fn write_delivery(&self, delivery: &Value) -> Outcome<()> {
        self.db.prepare_cached(&mutation("mailboxProjection.upsertDeliveries", &[]))?.execute(params![
            id(delivery),
            field(delivery, "messageId"),
            field(delivery, "recipientAgentId"),
            field(delivery, "status"),
            text(delivery, "turnId"),
            text(delivery, "error"),
            field(delivery, "createdAt"),
            plain_text(delivery)?,
            self.sequence,
        ])?;
        Ok(())
    }

    fn write_attachment(&self, item: &Value, kind: &str, owner: &str, created_at: &str) -> Outcome<()> {
        self.db.prepare_cached(&mutation("mailboxProjection.upsertAttachments", &[]))?.execute(params![
            id(item),
            kind,
            owner,
            field(item, "name"),
            field(item, "path"),
            plain_text(item)?,
            created_at,
            self.sequence,
        ])?;
        Ok(())
    }

    fn write_queue(&self, paused: &[String]) -> Outcome<()> {
        let agents: Vec<&str> = std::iter::once(QUEUE_ROW).chain(paused.iter().map(String::as_str)).collect();
        self.run("deleteQueueState", &[plain_text(&agents)?.as_str()])?;
        let mut statement = self.db.prepare_cached(&mutation("mailboxProjection.upsertQueueState", &[]))?;
        for agent in agents {
            statement.execute(params![agent, agent != QUEUE_ROW, "{}", self.sequence])?;
        }
        Ok(())
    }
}

fn owner_time(owner: &Value) -> String {
    js_string(Some(owner.get("createdAt").unwrap_or(&Value::Null)))
}

fn hidden_error(_: Failure) -> Failure {
    unavailable()
}
