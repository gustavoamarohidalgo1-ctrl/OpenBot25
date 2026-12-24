use super::{active_delivery, invalid};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Target<'a> {
    Task { agent_id: &'a str, task_id: &'a str },
    Shown { agent_id: &'a str, #[serde(borrow)] ids: HashSet<&'a str> },
    Copies { channel_id: &'a str, #[serde(borrow)] ids: Option<HashSet<&'a str>> },
    Agent { agent_id: &'a str, #[serde(borrow)] thread_ids: HashSet<&'a str> },
    Channel { channel_id: &'a str, #[serde(borrow)] thread_ids: HashSet<&'a str> },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message<'a> {
    id: &'a str,
    sender: &'a str,
    sender_id: Option<&'a str>,
    task_id: Option<&'a str>,
    channel_id: Option<&'a str>,
    paths: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivery<'a> {
    id: &'a str,
    message_id: &'a str,
    recipient_agent_id: &'a str,
    status: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Generated<'a> {
    #[serde(borrow)]
    owner_agent_id: Option<&'a str>,
    owner_thread_id: Option<&'a str>,
    path: Option<usize>,
}

#[derive(Deserialize)]
struct Mailbox<'a> {
    #[serde(borrow)]
    target: Target<'a>,
    #[serde(borrow)]
    messages: Vec<Message<'a>>,
    #[serde(borrow)]
    deliveries: Vec<Delivery<'a>>,
    #[serde(borrow)]
    reactions: Vec<(&'a str, &'a str)>,
    #[serde(borrow)]
    generated: Vec<Generated<'a>>,
    #[serde(borrow)]
    paused: Vec<&'a str>,
    #[serde(borrow)]
    idempotency: Vec<&'a str>,
}

#[derive(Default, Serialize)]
struct Removal {
    busy: bool,
    messages: Vec<usize>,
    deliveries: Vec<usize>,
    reactions: Vec<usize>,
    generated: Vec<usize>,
    paused: Vec<usize>,
    keys: Vec<usize>,
    paths: Vec<usize>,
    unused: Vec<usize>,
}

fn indices<T>(items: &[T], mut matches: impl FnMut(&T) -> bool) -> Vec<usize> {
    items.iter().enumerate().filter_map(|(index, item)| matches(item).then_some(index)).collect()
}

impl Mailbox<'_> {
    fn task(&self, plan: &mut Removal, agent: &str, task: &str) {
        let lane: HashSet<_> = self.messages.iter().filter(|m| m.task_id == Some(task)).map(|m| m.id).collect();
        plan.busy = self.deliveries.iter().any(|d| {
            lane.contains(d.message_id) && (d.recipient_agent_id != agent || active_delivery(d.status))
        });
        if plan.busy {
            return;
        }
        let selected: HashSet<_> = self.messages.iter()
            .filter(|m| m.task_id == Some(task) && (m.sender != "agent" || m.sender_id == Some(agent)))
            .map(|m| m.id)
            .collect();
        plan.messages = indices(&self.messages, |m| selected.contains(m.id));
        plan.deliveries = indices(&self.deliveries, |d| selected.contains(d.message_id));
    }

    fn shown(&self, plan: &mut Removal, agent: &str, ids: &HashSet<&str>) {
        let messages: HashMap<_, _> = self.messages.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
        let mut personal = HashSet::new();
        let mut candidates = Vec::new();
        for delivery in &self.deliveries {
            if delivery.recipient_agent_id != agent || !ids.contains(delivery.id) {
                continue;
            }
            if active_delivery(delivery.status) {
                plan.busy = true;
                return;
            }
            if let Some(&i) = messages.get(delivery.message_id)
                && self.messages[i].sender == "user"
            {
                personal.insert(delivery.id);
                candidates.push(i);
            }
        }
        plan.deliveries = indices(&self.deliveries, |d| personal.contains(d.id));
        let mut retained: HashSet<_> = self.deliveries.iter()
            .filter(|d| !personal.contains(d.id)).map(|d| d.message_id).collect();
        plan.messages = candidates.into_iter().filter(|&i| retained.insert(self.messages[i].id)).collect();
    }

    fn agent(&self, plan: &mut Removal, agent: &str, threads: &HashSet<&str>) {
        let retained: HashSet<_> = self.deliveries.iter().filter(|d| d.recipient_agent_id != agent)
            .map(|d| d.message_id).collect();
        plan.deliveries = indices(&self.deliveries, |d| d.recipient_agent_id == agent);
        plan.messages = indices(&self.messages, |m| !retained.contains(m.id) && m.channel_id.is_none());
        plan.paused = indices(&self.paused, |id| *id == agent);
        plan.generated = indices(&self.generated, |file| {
            file.owner_agent_id == Some(agent)
                && !file.owner_thread_id.is_some_and(|id| !id.is_empty() && threads.contains(id))
        });
    }

    fn select(&self) -> Removal {
        let mut plan = Removal::default();
        match &self.target {
            Target::Task { agent_id, task_id } => self.task(&mut plan, agent_id, task_id),
            Target::Shown { agent_id, ids } => self.shown(&mut plan, agent_id, ids),
            Target::Copies { channel_id, ids } => {
                let delivered: HashSet<_> = self.deliveries.iter().map(|d| d.message_id).collect();
                plan.messages = indices(&self.messages, |m| {
                    m.channel_id == Some(*channel_id) && ids.as_ref().is_none_or(|ids| ids.contains(m.id))
                        && !delivered.contains(m.id)
                });
            }
            Target::Agent { agent_id, thread_ids } => self.agent(&mut plan, agent_id, thread_ids),
            Target::Channel { channel_id, thread_ids } => {
                plan.messages = indices(&self.messages, |m| m.channel_id == Some(*channel_id));
                plan.generated = indices(&self.generated, |f| f.owner_thread_id.is_some_and(|id| thread_ids.contains(id)));
            }
        }
        if plan.busy {
            return plan;
        }
        let removed: HashSet<_> = plan.messages.iter().map(|&i| self.messages[i].id).collect();
        if matches!(self.target, Target::Channel { .. }) {
            plan.deliveries = indices(&self.deliveries, |d| removed.contains(d.message_id));
        }
        plan.reactions = indices(&self.reactions, |(agent, message)| {
            removed.contains(message) || match &self.target {
                Target::Agent { agent_id, .. } => agent == agent_id,
                Target::Shown { agent_id, ids } => agent == agent_id && ids.contains(message),
                _ => false,
            }
        });
        plan.keys = indices(&self.idempotency, |message| removed.contains(message));
        if !removed.is_empty() && !matches!(self.target, Target::Agent { .. } | Target::Channel { .. }) {
            let mut seen = HashSet::new();
            for &index in &plan.messages {
                for &path in &self.messages[index].paths {
                    if seen.insert(path) {
                        plan.paths.push(path);
                    }
                }
            }
            if !plan.paths.is_empty() {
                let removed_rows: HashSet<_> = plan.messages.iter().copied().collect();
                let mut used: HashSet<_> = self.generated.iter().filter_map(|file| file.path).collect();
                for (index, message) in self.messages.iter().enumerate() {
                    if !removed_rows.contains(&index) {
                        used.extend(&message.paths);
                    }
                }
                plan.unused = plan.paths.iter().copied().filter(|path| !used.contains(path)).collect();
            }
        }
        plan
    }
}

pub(super) fn plan(value: &Value) -> Result<Value, String> {
    let mailbox = Mailbox::deserialize(value).map_err(|_| invalid())?;
    serde_json::to_value(mailbox.select()).map_err(|_| invalid())
}
