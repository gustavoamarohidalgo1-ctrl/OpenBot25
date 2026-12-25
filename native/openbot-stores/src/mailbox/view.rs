use super::Mailbox;
use super::facts::Facts;
use super::media::{attachment_summaries, attachment_summary};
use super::persist::Write;
use super::records::{
    filled_text, has_place_in_queue, is_false, is_from_agent, is_open, is_present, is_truthy, optional_text,
    reaction_actors_equal, sender_kind, status, text, waits_plan,
};
use super::requests::outgoing_request_status;
use super::rows::{Row, Rows};
use super::shapes::Positions;
use super::work::Work;
use crate::args::{Args, reply};
use crate::clock::now_iso;
use crate::failure::{Failure, Outcome};
use indexmap::IndexMap;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::sync::Arc;

struct Entry<'a> {
    agent_id: &'a str,
    message: &'a Value,
    deliveries: Vec<&'a Row>,
}

struct Conversation<'a> {
    agent_id: &'a str,
    work: Work<'a>,
    positions: Positions<'a>,
}

fn position(reactions: &[Row], wanted: &Value) -> Option<usize> {
    reactions.iter().position(|reaction| {
        text(reaction, "agentId") == text(wanted, "agentId")
            && text(reaction, "messageId") == text(wanted, "messageId")
            && reaction
                .get("actor")
                .zip(wanted.get("actor"))
                .is_some_and(|(left, right)| reaction_actors_equal(left, right))
    })
}

fn with_reaction(reactions: &[Row], reaction: &Value) -> Option<Vec<Row>> {
    let index = position(reactions, reaction);
    let mut reactions = reactions.to_vec();
    let is_removal = reaction["emoji"].is_null();
    match index.map(|index| (index, reactions.get_mut(index))) {
        Some((index, _)) if is_removal => {
            reactions.remove(index);
        }
        Some((_, Some(place))) => *place = Arc::new(reaction.clone()),
        _ if is_removal => return None,
        _ => reactions.push(Arc::new(reaction.clone())),
    }
    Some(reactions)
}

fn set_reaction(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let reaction = json!({
        "agentId": args.text(1)?,
        "messageId": args.text(2)?,
        "emoji": args.value(4),
        "actor": args.value(3),
        "updatedAt": now_iso(),
    });
    let Some(reactions) = with_reaction(mailbox.rows.reactions(), &reaction) else {
        return Ok(Value::Null);
    };
    let key = mailbox.changes.add_reaction(&reaction)?;
    let before = mailbox.rows.set_reactions(reactions);
    let written = mailbox.persist(db, Write::new("reaction.updated"));
    if written.is_err() {
        mailbox.rows.set_reactions(before);
        mailbox.changes.reactions.shift_remove(&key);
    }
    written.map(|()| Value::Null)
}

fn reaction_for(rows: &Rows, agent_id: &str, message_id: &str, actor: &Value) -> Value {
    let wanted = json!({ "agentId": agent_id, "messageId": message_id, "actor": actor });
    let reaction = position(rows.reactions(), &wanted).and_then(|index| rows.reactions().get(index));
    json!(reaction.and_then(|reaction| reaction.get("emoji")))
}

fn actor_order(reaction: &Value) -> (bool, &str) {
    let actor = reaction.get("actor").unwrap_or(&Value::Null);
    let is_user = text(actor, "kind") == "user";
    (!is_user, if is_user { "" } else { text(actor, "agentId") })
}

fn reactions_for(rows: &Rows, agent_id: &str) -> Outcome {
    let mut groups: IndexMap<&str, Vec<&Value>> = IndexMap::new();
    for reaction in rows.reactions().iter().filter(|reaction| text(reaction, "agentId") == agent_id) {
        groups.entry(text(reaction, "messageId")).or_default().push(reaction);
    }
    let public = |reaction: &Value| json!({ "emoji": reaction.get("emoji"), "actor": reaction.get("actor") });
    let groups = groups.into_iter().map(|(message_id, mut reactions)| {
        reactions.sort_by_key(|reaction| actor_order(reaction));
        (message_id, reactions.into_iter().map(public).collect::<Vec<_>>())
    });
    reply(groups.collect::<Vec<_>>())
}

fn is_for(delivery: &Value, agent_id: &str) -> bool {
    text(delivery, "recipientAgentId") == agent_id
}

fn shown_status(delivery: &Value) -> &str {
    if waits_plan(delivery) { "running" } else { status(delivery) }
}

fn first_text<'a>(delivery: &'a Value, key: &str, list: &str) -> Option<&'a str> {
    delivery.get(key)?.get(list)?.as_array()?.first()?.as_str()
}

fn first_turn(delivery: &Value) -> Option<&str> {
    first_text(delivery, "planContinuation", "turnIds")
        .or_else(|| first_text(delivery, "resumeAfterUsageLimit", "previousTurnIds"))
        .or_else(|| optional_text(delivery, "turnId"))
}

fn record<const N: usize>(fields: [(&str, Option<Value>); N]) -> Value {
    let given = fields.into_iter().filter_map(|(key, value)| Some((key.to_string(), value?)));
    Value::Object(given.collect())
}

fn truthy(message: &Value, key: &str) -> Option<Value> {
    message.get(key).filter(|_| is_truthy(message, key)).cloned()
}

impl<'a> Entry<'a> {
    fn is_own(&self) -> bool {
        is_from_agent(self.message, self.agent_id)
    }

    fn is_outgoing(&self) -> bool {
        self.is_own() && (self.deliveries.is_empty() || self.reaches_another_agent())
    }

    fn reaches_another_agent(&self) -> bool {
        self.deliveries.iter().any(|delivery| !is_for(delivery, self.agent_id))
    }

    fn counted(&self) -> impl Iterator<Item = &'a Row> {
        let is_own = self.is_own();
        self.deliveries.iter().copied().filter(move |delivery| is_own || is_for(delivery, self.agent_id))
    }

    fn is_shown(&self) -> bool {
        if is_truthy(self.message, "channelId") || is_present(self.message, "messaging") {
            return false;
        }
        if filled_text(self.message, "taskId").is_some() && !(self.is_own() && self.reaches_another_agent()) {
            return false;
        }
        if self.is_own() {
            return !is_present(self.message, "messagingReturn") && !is_present(self.message, "senderTaskId");
        }
        self.counted().next().is_some()
    }

    fn is_active(&self) -> bool {
        self.counted().any(|delivery| is_open(delivery))
    }

    fn shown_at(&self) -> &str {
        let steered = self.counted().next().filter(|_| !self.is_own());
        steered.and_then(|delivery| optional_text(delivery, "steeredAt")).unwrap_or(text(self.message, "createdAt"))
    }
}

fn shown_entries<'a>(rows: &'a Rows, agent_id: &'a str) -> Vec<Entry<'a>> {
    let entries = rows.messages_with(agent_id).into_iter().map(|message| {
        let deliveries = rows.deliveries_of_message(text(message, "id")).collect();
        Entry { agent_id, message, deliveries }
    });
    entries.filter(Entry::is_shown).collect()
}

fn newest_entries<'a>(entries: Vec<Entry<'a>>, limit: f64, from_created_at: Option<&str>) -> Vec<Entry<'a>> {
    let mut finished = 0.0;
    let mut newest: Vec<Entry> = entries
        .into_iter()
        .rev()
        .filter(|entry| {
            if entry.is_active() {
                return true;
            }
            let fits = finished < limit && from_created_at.is_none_or(|from| entry.shown_at() >= from);
            if fits {
                finished += 1.0;
            }
            fits
        })
        .collect();
    newest.reverse();
    newest
}

impl Conversation<'_> {
    fn position(&self, delivery: &Value) -> Value {
        json!(self.positions.get(text(delivery, "id")).filter(|_| has_place_in_queue(delivery)))
    }

    fn exchange(&self, entry: &Entry, direction: &str, status_of: impl Fn(&Value) -> String) -> Value {
        let message = entry.message;
        let deliveries = entry.deliveries.iter().map(|delivery| {
            json!({
                "id": delivery.get("id"),
                "recipientAgentId": delivery.get("recipientAgentId"),
                "status": status_of(delivery),
                "position": self.position(delivery),
                "error": delivery.get("error"),
            })
        });
        let recipients = entry.deliveries.iter().map(|delivery| text(delivery, "recipientAgentId"));
        let is_incoming = direction == "incoming";
        record([
            ("direction", Some(json!(direction))),
            ("messageId", Some(json!(message.get("id")))),
            ("senderAgentId", Some(json!(message.get("sender").and_then(|sender| sender.get("agentId"))))),
            ("recipientAgentIds", Some(recipients.collect())),
            ("replyToMessageId", Some(json!(message.get("replyToMessageId")))),
            ("expectsReply", is_false(message, "expectsReply").then_some(Value::Bool(false))),
            ("senderTaskId", truthy(message, "senderTaskId").filter(|_| is_incoming)),
            ("deliveries", Some(deliveries.collect())),
        ])
    }

    fn outgoing(&self, entry: &Entry) -> Value {
        let message = entry.message;
        let message_id = text(message, "id");
        let expects_reply = !is_false(message, "expectsReply");
        let exchange = self.exchange(entry, "outgoing", |delivery| {
            outgoing_request_status(&self.work, delivery, shown_status(delivery), expects_reply).to_string()
        });
        record([
            ("id", Some(json!(format!("outbox-{message_id}")))),
            ("turnId", self.work.rows.source_turn(message_id).map(Value::from)),
            ("author", Some(json!("system"))),
            ("source", Some(json!("system"))),
            ("text", Some(json!(message.get("text")))),
            ("attachments", Some(attachment_summaries(message))),
            ("replyToMessageId", Some(json!(message.get("replyToMessageId")))),
            ("exchange", Some(exchange)),
            ("createdAt", Some(json!(message.get("createdAt")))),
            ("status", Some(json!("completed"))),
            ("itemType", Some(json!("agent-exchange"))),
        ])
    }

    fn received(&self, entry: &Entry, delivery: &Value) -> Value {
        let message = entry.message;
        let kind = sender_kind(message);
        let is_agent = kind == "agent";
        let sender = message.get("sender").unwrap_or(&Value::Null);
        let voice = message
            .get("voiceRecording")
            .filter(|voice| is_truthy(message, "voiceRecording") && !is_truthy(voice, "deletedAt"));
        let steered_at = delivery.get("steeredAt").filter(|steered_at| !steered_at.is_null());
        let item_type = match kind {
            "agent" => Some("agent-exchange"),
            "routine" => Some("routine"),
            _ => is_truthy(message, "welcome").then_some("agent_welcome"),
        };
        let place = json!({
            "id": delivery.get("id"),
            "status": shown_status(delivery),
            "position": self.position(delivery),
        });
        let routine = || {
            json!({
                "routineId": sender.get("routineId"),
                "runId": sender.get("runId"),
                "name": sender.get("routineName"),
                "scheduledFor": sender.get("scheduledFor"),
            })
        };
        record([
            ("id", Some(json!(delivery.get("id")))),
            ("turnId", first_turn(delivery).map(Value::from)),
            ("author", Some(json!(if is_agent { "agent" } else { "user" }))),
            ("source", Some(json!(if matches!(kind, "agent" | "routine") { kind } else { "user" }))),
            ("text", Some(json!(message.get("text")))),
            ("senderAgentId", is_agent.then(|| json!(sender.get("agentId")))),
            ("senderMember", truthy(message, "senderMember")),
            ("attachments", Some(attachment_summaries(message))),
            ("voiceRecording", voice.map(attachment_summary)),
            ("replyToMessageId", Some(json!(message.get("replyToMessageId")))),
            ("delivery", Some(place)),
            ("exchange", is_agent.then(|| self.exchange(entry, "incoming", |other| shown_status(other).to_string()))),
            ("routine", (kind == "routine").then(routine)),
            ("createdAt", Some(json!(steered_at.or_else(|| message.get("createdAt"))))),
            ("steered", delivery.get("steeredAt").map(|_| Value::Bool(true))),
            ("status", Some(json!(if status(delivery) == "failed" { "failed" } else { "completed" }))),
            ("itemType", item_type.map(Value::from)),
        ])
    }

    fn messages_of(&self, entry: &Entry) -> Vec<Value> {
        let outgoing = entry.is_outgoing().then(|| self.outgoing(entry));
        let received = entry.deliveries.iter().filter(|delivery| is_for(delivery, self.agent_id));
        outgoing.into_iter().chain(received.map(|delivery| self.received(entry, delivery))).collect()
    }
}

fn conversation_messages<'a>(work: Work<'a>, agent_id: &'a str, options: &Value) -> Value {
    let limit = options.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
    let entries = newest_entries(shown_entries(work.rows, agent_id), limit, optional_text(options, "fromCreatedAt"));
    let positions = work.rows.queued_positions();
    let conversation = Conversation { agent_id, work, positions };
    entries.iter().flat_map(|entry| conversation.messages_of(entry)).collect()
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "reactionFor" => Ok(reaction_for(&mailbox.rows, args.text(1)?, args.text(2)?, args.value(3))),
        "reactionsFor" => reactions_for(&mailbox.rows, args.text(1)?),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run_with_facts(mailbox: &mut Mailbox, name: &str, args: &Args, facts: &Facts) -> Outcome {
    match name {
        "conversationMessages" => Ok(conversation_messages(mailbox.work(facts), args.text(2)?, args.value(3))),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "setReaction" => set_reaction(mailbox, db, args),
        _ => Err(Failure::unknown(name)),
    }
}
