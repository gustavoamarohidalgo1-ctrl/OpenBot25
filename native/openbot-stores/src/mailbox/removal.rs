use super::Mailbox;
use super::persist::Write;
use super::records::{files_of, filled_text, is_open, is_truthy, optional_text, sender_agent_id, sender_kind, text};
use super::rows::{Removal, Row, Rows};
use crate::args::{Args, reply};
use crate::clock::uuid;
use crate::failure::{Failure, Outcome};
use indexmap::IndexSet;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

type Ids = HashSet<String>;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Target {
    Task { agent_id: String, task_id: String },
    Shown { agent_id: String, ids: Ids },
    Copies { channel_id: String, ids: Option<Ids> },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum OwnerTarget {
    Agent { agent_id: String, thread_ids: Ids },
    Channel { channel_id: String, thread_ids: Ids },
}

#[derive(Default)]
struct Plan<'a> {
    messages: Vec<&'a Row>,
    deliveries: Vec<&'a Row>,
    reactions: Vec<usize>,
    generated: Vec<usize>,
    paused: Option<&'a str>,
}

pub struct ManagedPaths(HashMap<String, Option<String>>);

impl ManagedPaths {
    pub fn read(args: &Args, index: usize) -> Outcome<ManagedPaths> {
        let pairs: Vec<(String, Option<String>)> = args.parse(index)?;
        Ok(ManagedPaths(pairs.into_iter().collect()))
    }

    pub fn of<'p>(&self, paths: impl IntoIterator<Item = &'p str>) -> Vec<String> {
        let managed = |path: &str| self.0.get(path).cloned().flatten().filter(|path| !path.is_empty());
        paths.into_iter().filter_map(managed).collect()
    }
}

pub fn is_deleted(file: &Value) -> bool {
    is_truthy(file, "deletedAt")
}

fn stored_paths(message: &Value) -> impl Iterator<Item = &str> {
    files_of(message).filter(|file| !is_deleted(file)).map(|file| text(file, "path"))
}

fn message_ids<'a>(messages: &[&'a Row]) -> HashSet<&'a str> {
    messages.iter().map(|message| text(message, "id")).collect()
}

fn owned(rows: &[&Row]) -> Ids {
    rows.iter().map(|row| text(row, "id").to_string()).collect()
}

fn places<T>(items: &[T], matches: impl Fn(&T) -> bool) -> Vec<usize> {
    items.iter().enumerate().filter(|(_, item)| matches(item)).map(|(index, _)| index).collect()
}

fn has_thread(file: &Value, threads: &Ids) -> bool {
    optional_text(file, "ownerThreadId").is_some_and(|thread| threads.contains(thread))
}

impl Target {
    fn event(&self) -> &'static str {
        match self {
            Target::Task { .. } => "mailbox.thread-deleted",
            Target::Shown { .. } => "mailbox.message-deleted",
            Target::Copies { .. } => "mailbox.channel-message-deleted",
        }
    }

    fn select<'a>(&self, rows: &'a Rows) -> Outcome<Option<Plan<'a>>> {
        let plan = match self {
            Target::Task { agent_id, task_id } => match task_plan(rows, agent_id, task_id) {
                None => return Err(Failure::text("error.backend.threadStillRunning")),
                plan => plan,
            },
            Target::Shown { agent_id, ids } => shown_plan(rows, agent_id, ids),
            Target::Copies { channel_id, ids } => Some(copies_plan(rows, channel_id, ids.as_ref())),
        };
        Ok(plan.map(|plan| self.with_reactions(rows, plan)))
    }

    fn with_reactions<'a>(&self, rows: &'a Rows, plan: Plan<'a>) -> Plan<'a> {
        let removed = message_ids(&plan.messages);
        let is_shown = |reaction: &Value| match self {
            Target::Shown { agent_id, ids } => {
                text(reaction, "agentId") == agent_id && ids.contains(text(reaction, "messageId"))
            }
            _ => false,
        };
        let goes = |reaction: &Row| removed.contains(text(reaction, "messageId")) || is_shown(reaction);
        Plan { reactions: places(rows.reactions(), goes), ..plan }
    }
}

impl OwnerTarget {
    fn event(&self) -> &'static str {
        match self {
            OwnerTarget::Agent { .. } => "mailbox.agent-data-deleted",
            OwnerTarget::Channel { .. } => "mailbox.channel-data-deleted",
        }
    }

    fn command(&self) -> String {
        match self {
            OwnerTarget::Agent { .. } => format!("mailbox:hard-delete:{}", uuid()),
            OwnerTarget::Channel { .. } => format!("mailbox:channel-delete:{}", uuid()),
        }
    }

    fn select<'a>(&'a self, rows: &'a Rows) -> Plan<'a> {
        match self {
            OwnerTarget::Agent { agent_id, thread_ids } => agent_plan(rows, agent_id, thread_ids),
            OwnerTarget::Channel { channel_id, thread_ids } => channel_plan(rows, channel_id, thread_ids),
        }
    }
}

fn task_plan<'a>(rows: &'a Rows, agent_id: &str, task_id: &str) -> Option<Plan<'a>> {
    let lane: Vec<&Row> = rows.messages_of_task(task_id).collect();
    let is_busy = deliveries_of(rows, &lane)
        .into_iter()
        .any(|delivery| text(delivery, "recipientAgentId") != agent_id || is_open(delivery));
    if is_busy {
        return None;
    }
    let is_own = |message: &&Row| sender_kind(message) != "agent" || sender_agent_id(message) == Some(agent_id);
    let messages: Vec<&Row> = lane.into_iter().filter(is_own).collect();
    let deliveries = deliveries_of(rows, &messages);
    Some(Plan { messages, deliveries, ..Plan::default() })
}

fn deliveries_of<'a>(rows: &'a Rows, messages: &[&Row]) -> Vec<&'a Row> {
    let deliveries = messages.iter().flat_map(|message| rows.deliveries_of_message(text(message, "id")));
    rows.deliveries_in_order(deliveries)
}

fn shown_plan<'a>(rows: &'a Rows, agent_id: &str, ids: &Ids) -> Option<Plan<'a>> {
    let mut deliveries = Vec::new();
    let mut candidates = Vec::new();
    for delivery in rows.deliveries() {
        if text(delivery, "recipientAgentId") != agent_id || !ids.contains(text(delivery, "id")) {
            continue;
        }
        if is_open(delivery) {
            return None;
        }
        if let Some(message) = rows.message_of(delivery).filter(|message| sender_kind(message) == "user") {
            deliveries.push(delivery);
            candidates.push(message);
        }
    }
    let personal = message_ids(&deliveries);
    let mut retained: HashSet<&str> = rows
        .deliveries()
        .filter(|delivery| !personal.contains(text(delivery, "id")))
        .map(|delivery| text(delivery, "messageId"))
        .collect();
    candidates.retain(|message| retained.insert(text(message, "id")));
    Some(Plan { messages: candidates, deliveries, ..Plan::default() })
}

fn copies_plan<'a>(rows: &'a Rows, channel_id: &str, ids: Option<&Ids>) -> Plan<'a> {
    let delivered: HashSet<&str> = rows.deliveries().map(|delivery| text(delivery, "messageId")).collect();
    let is_copy = |message: &&Row| {
        let id = text(message, "id");
        optional_text(message, "channelId") == Some(channel_id)
            && ids.is_none_or(|ids| ids.contains(id))
            && !delivered.contains(id)
    };
    Plan { messages: rows.messages().filter(is_copy).collect(), ..Plan::default() }
}

fn agent_plan<'a>(rows: &'a Rows, agent_id: &'a str, threads: &Ids) -> Plan<'a> {
    let (deliveries, others): (Vec<&Row>, Vec<&Row>) =
        rows.deliveries().partition(|delivery| text(delivery, "recipientAgentId") == agent_id);
    let retained: HashSet<&str> = others.into_iter().map(|delivery| text(delivery, "messageId")).collect();
    let messages: Vec<&Row> = rows
        .messages()
        .filter(|message| !retained.contains(text(message, "id")) && optional_text(message, "channelId").is_none())
        .collect();
    let removed = message_ids(&messages);
    let is_generated_by_agent = |file: &Row| {
        let is_kept = filled_text(file, "ownerThreadId").is_some() && has_thread(file, threads);
        optional_text(file, "ownerAgentId") == Some(agent_id) && !is_kept
    };
    let goes = |reaction: &Row| removed.contains(text(reaction, "messageId")) || text(reaction, "agentId") == agent_id;
    Plan {
        reactions: places(rows.reactions(), goes),
        generated: places(rows.generated(), is_generated_by_agent),
        paused: Some(agent_id),
        messages,
        deliveries,
    }
}

fn channel_plan<'a>(rows: &'a Rows, channel_id: &str, threads: &Ids) -> Plan<'a> {
    let messages: Vec<&Row> =
        rows.messages().filter(|message| optional_text(message, "channelId") == Some(channel_id)).collect();
    let removed = message_ids(&messages);
    let goes = |reaction: &Row| removed.contains(text(reaction, "messageId"));
    Plan {
        reactions: places(rows.reactions(), goes),
        generated: places(rows.generated(), |file| has_thread(file, threads)),
        deliveries: deliveries_of(rows, &messages),
        paused: None,
        messages,
    }
}

impl<'a> Plan<'a> {
    fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.deliveries.is_empty() && self.reactions.is_empty()
    }

    fn paths(&self) -> IndexSet<&'a str> {
        self.messages.iter().flat_map(|message| stored_paths(message)).collect()
    }

    fn unused_paths(&self, rows: &'a Rows) -> Vec<&'a str> {
        let mut paths = self.paths();
        if paths.is_empty() {
            return Vec::new();
        }
        let removed = message_ids(&self.messages);
        let kept = rows.messages().filter(|message| !removed.contains(text(message, "id")));
        let mut used: HashSet<&str> = kept.flat_map(|message| stored_paths(message)).collect();
        used.extend(rows.generated().iter().filter(|file| !is_deleted(file)).map(|file| text(file, "path")));
        paths.retain(|path| !used.contains(path));
        paths.into_iter().collect()
    }

    fn keys(&self, rows: &Rows) -> Vec<String> {
        let removed = message_ids(&self.messages);
        let goes = |(key, message_id): (&str, &str)| removed.contains(message_id).then(|| key.to_string());
        rows.keys().filter_map(goes).collect()
    }

    fn removal(&self, keys: &[String]) -> Removal {
        Removal {
            messages: owned(&self.messages),
            deliveries: owned(&self.deliveries),
            keys: keys.iter().cloned().collect(),
            paused: self.paused.iter().map(|agent| agent.to_string()).collect(),
            reactions: self.reactions.iter().copied().collect(),
            generated: self.generated.iter().copied().collect(),
        }
    }
}

fn plan_removal(rows: &Rows, args: &Args) -> Outcome {
    let target: Target = args.parse(1)?;
    let Some(plan) = target.select(rows)? else {
        return Ok(json!({ "state": "busy", "paths": [] }));
    };
    if plan.messages.is_empty() && !matches!(target, Target::Shown { .. }) {
        return Ok(json!({ "state": "nothing", "paths": [] }));
    }
    Ok(json!({ "state": "found", "paths": plan.paths() }))
}

fn commit_removal(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let target: Target = args.parse(1)?;
    let command = format!("{}:{}", args.text(2)?, uuid());
    let managed = ManagedPaths::read(args, 3)?;
    let rows = &mailbox.rows;
    let Some(plan) = target.select(rows)? else {
        return Ok(json!({ "result": "busy", "written": false }));
    };
    if plan.is_empty() && !matches!(target, Target::Task { .. }) {
        return Ok(json!({ "result": "deleted", "written": false }));
    }
    let deletions = managed.of(plan.unused_paths(rows));
    let keys = plan.keys(rows);
    let removal = plan.removal(&keys);
    let mut changes = mailbox.changes.clone();
    changes.messages.extend(plan.messages.iter().map(|message| text(message, "id").to_string()));
    changes.deliveries.extend(plan.deliveries.iter().map(|delivery| text(delivery, "id").to_string()));
    for reaction in plan.reactions.iter().filter_map(|index| rows.reactions().get(*index)) {
        changes.add_reaction(reaction)?;
    }
    for key in &keys {
        changes.delete_key(key);
    }
    let previous = std::mem::replace(&mut mailbox.changes, changes);
    let removed = mailbox.rows.remove(&removal);
    let write = Write::new(target.event()).command(command).deleting(&deletions);
    if let Err(failure) = mailbox.persist(db, write) {
        mailbox.rows.undo_remove(removed);
        mailbox.changes = previous;
        return Err(failure);
    }
    Ok(json!({ "result": "deleted", "written": true }))
}

fn plan_owner_removal(rows: &Rows, args: &Args) -> Outcome {
    let target: OwnerTarget = args.parse(1)?;
    let plan = target.select(rows);
    let files = |message: &&Row| {
        let paths: Vec<&str> = files_of(message).map(|file| text(file, "path")).collect();
        json!({ "id": text(message, "id"), "paths": paths })
    };
    let generated = plan.generated.iter().filter_map(|index| rows.generated().get(*index));
    reply(json!({
        "messages": plan.messages.iter().map(files).collect::<Value>(),
        "generated": generated.map(|file| text(file, "path")).collect::<Vec<_>>(),
    }))
}

fn commit_owner_removal(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let target: OwnerTarget = args.parse(1)?;
    let deletions: Vec<String> = args.parse(2)?;
    let plan = target.select(&mailbox.rows);
    let removal = plan.removal(&plan.keys(&mailbox.rows));
    let changes = mailbox.changes.clone();
    let removed = mailbox.rows.remove(&removal);
    let write = Write::new(target.event()).command(target.command()).deleting(&deletions).everything();
    if let Err(failure) = mailbox.persist(db, write) {
        mailbox.rows.undo_remove(removed);
        mailbox.changes = changes;
        return Err(failure);
    }
    Ok(Value::Null)
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "planRemoval" => plan_removal(&mailbox.rows, args),
        "planOwnerRemoval" => plan_owner_removal(&mailbox.rows, args),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "commitRemoval" => commit_removal(mailbox, db, args),
        "commitOwnerRemoval" => commit_owner_removal(mailbox, db, args),
        _ => Err(Failure::unknown(name)),
    }
}
