use super::records::{
    compare_queue, date_millis, files_of, held_task_of, is_answer, is_false, is_from_agent, is_open, is_queued,
    optional_text, queue_order, sender_agent_id, sender_kind, source_turn_of_key, text, texts,
};
use super::stored::js_date_millis;
use super::table::{Listing, Table, Taken};
use crate::conversation::writer::messages::unavailable;
use crate::failure::{Failure, Outcome};
use crate::js_json::array_index;
use indexmap::{IndexMap, IndexSet};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub type Row = Arc<Value>;
type RowTable = Table<Row>;

const BY_MESSAGE: &str = "deliveriesByMessage";
const BY_AGENT: &str = "deliveriesByAgent";
const BY_TURN: &str = "deliveriesByTurn";
const OPEN: &str = "openDeliveries";
const OPEN_BY_AGENT: &str = "openDeliveriesByAgent";
const BY_SENDER: &str = "messagesBySender";
const BY_REPLY: &str = "messagesByReply";
const BY_TASK: &str = "messagesByTask";
const BY_SENDER_TASK: &str = "messagesBySenderTask";
const BY_HELD_REQUEST: &str = "messagesByHeldRequest";
const KEYS_BY_MESSAGE: &str = "keysByMessage";

pub struct Rows {
    messages: RowTable,
    deliveries: RowTable,
    reactions: Vec<Row>,
    drafts: Vec<Row>,
    generated: Vec<Row>,
    paused: Vec<String>,
    keys: Table<String>,
    unusual_dates: HashMap<String, i64>,
    version: u64,
}

pub struct Replaced {
    id: String,
    old: Option<Row>,
}

#[derive(Default)]
pub struct Removal {
    pub messages: HashSet<String>,
    pub deliveries: HashSet<String>,
    pub keys: HashSet<String>,
    pub paused: HashSet<String>,
    pub reactions: HashSet<usize>,
    pub generated: HashSet<usize>,
}

pub struct Removed {
    messages: Taken<Row>,
    deliveries: Taken<Row>,
    keys: Taken<String>,
    paused: Vec<(usize, String)>,
    reactions: Vec<(usize, Row)>,
    generated: Vec<(usize, Row)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    messages: Vec<Value>,
    deliveries: Vec<Value>,
    drafts: Vec<Value>,
    #[serde(default)]
    generated_attachments: Vec<Value>,
    paused_agent_ids: Vec<String>,
    idempotency: IndexMap<String, String>,
    reactions: Vec<Value>,
}

fn value_of<'a>(row: &'a Row, key: &str) -> Vec<&'a str> {
    optional_text(row, key).into_iter().collect()
}

fn held_requests(message: &Row) -> Vec<&str> {
    if sender_kind(message) != "agent" || held_task_of(message).is_empty() {
        return Vec::new();
    }
    texts(message, "heldRequestIds").collect::<IndexSet<_>>().into_iter().collect()
}

fn message_table() -> RowTable {
    Table::new(vec![
        Listing::new(BY_SENDER, |message| sender_agent_id(message).into_iter().collect()),
        Listing::new(BY_REPLY, |message| value_of(message, "replyToMessageId")),
        Listing::new(BY_TASK, |message| value_of(message, "taskId")),
        Listing::new(BY_SENDER_TASK, |message| value_of(message, "senderTaskId")),
        Listing::new(BY_HELD_REQUEST, held_requests),
    ])
}

fn delivery_table() -> RowTable {
    Table::new(vec![
        Listing::new(BY_MESSAGE, |delivery| value_of(delivery, "messageId")),
        Listing::new(BY_AGENT, |delivery| vec![text(delivery, "recipientAgentId")]),
        Listing::new(BY_TURN, |delivery| value_of(delivery, "turnId")),
        Listing::new(OPEN, |delivery| is_open(delivery).then_some("").into_iter().collect()),
        Listing::new(OPEN_BY_AGENT, |delivery| {
            is_open(delivery).then(|| text(delivery, "recipientAgentId")).into_iter().collect()
        }),
    ])
}

fn key_table() -> Table<String> {
    Table::new(vec![Listing::new(KEYS_BY_MESSAGE, |message_id| vec![message_id.as_str()])])
}

fn by_id(rows: Vec<Value>) -> IndexMap<String, Row> {
    rows.into_iter().map(|row| (text(&row, "id").to_string(), Arc::new(row))).collect()
}

fn arcs(rows: Vec<Value>) -> Vec<Row> {
    rows.into_iter().map(Arc::new).collect()
}

fn position(rows: &[Row], id: &str) -> Option<usize> {
    rows.iter().position(|row| text(row, "id") == id)
}

fn put(rows: &mut RowTable, row: Value) -> Replaced {
    let id = text(&row, "id").to_string();
    let old = rows.put(&id, Arc::new(row));
    Replaced { id, old }
}

fn undo(rows: &mut RowTable, replaced: Replaced) {
    match replaced.old {
        Some(old) => rows.put(&replaced.id, old),
        None => rows.take(&replaced.id),
    };
}

fn take_items<T: Clone>(items: &mut Vec<T>, goes: impl Fn(usize, &T) -> bool) -> Vec<(usize, T)> {
    let mut taken = Vec::new();
    let mut index = 0;
    items.retain(|item| {
        let goes = goes(index, item);
        if goes {
            taken.push((index, item.clone()));
        }
        index += 1;
        !goes
    });
    taken
}

fn return_items<T>(items: &mut Vec<T>, taken: Vec<(usize, T)>) {
    for (index, item) in taken {
        items.insert(index.min(items.len()), item);
    }
}

impl Replaced {
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl Default for Rows {
    fn default() -> Rows {
        Rows {
            messages: message_table(),
            deliveries: delivery_table(),
            reactions: Vec::new(),
            drafts: Vec::new(),
            generated: Vec::new(),
            paused: Vec::new(),
            keys: key_table(),
            unusual_dates: HashMap::new(),
            version: 0,
        }
    }
}

impl Rows {
    pub fn from_state(state: Value) -> Outcome<Rows> {
        let state: State = serde_json::from_value(state).map_err(|_| unavailable())?;
        let mut rows = Rows {
            messages: message_table().filled_with(by_id(state.messages)),
            deliveries: delivery_table().filled_with(by_id(state.deliveries)),
            reactions: arcs(state.reactions),
            drafts: arcs(state.drafts),
            generated: arcs(state.generated_attachments),
            paused: state.paused_agent_ids,
            ..Rows::default()
        };
        for (key, message_id) in state.idempotency {
            rows.put_key(&key, &message_id);
        }
        Ok(rows)
    }

    pub fn learn_dates(&mut self, db: &Connection) -> Outcome<()> {
        let mut dates = HashMap::new();
        for message in self.messages() {
            let created = text(message, "createdAt");
            if date_millis(created).is_none()
                && let Some(millis) = js_date_millis(db, created)?
            {
                dates.insert(created.to_string(), millis);
            }
        }
        self.unusual_dates = dates;
        Ok(())
    }

    pub fn created_millis(&self, message: &Value) -> Option<i64> {
        let created = text(message, "createdAt");
        date_millis(created).or_else(|| self.unusual_dates.get(created).copied())
    }

    pub fn replace(&mut self, rows: Rows) {
        let version = self.version + 1;
        *self = Rows { version, ..rows };
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn message_count(&self) -> usize {
        self.messages.entries().len()
    }

    pub fn delivery_count(&self) -> usize {
        self.deliveries.entries().len()
    }

    pub fn messages(&self) -> impl DoubleEndedIterator<Item = &Row> + ExactSizeIterator {
        self.messages.entries().values()
    }

    pub fn deliveries(&self) -> impl DoubleEndedIterator<Item = &Row> + ExactSizeIterator {
        self.deliveries.entries().values()
    }

    pub fn reactions(&self) -> &[Row] {
        &self.reactions
    }

    pub fn drafts(&self) -> &[Row] {
        &self.drafts
    }

    pub fn generated(&self) -> &[Row] {
        &self.generated
    }

    pub fn paused(&self) -> &[String] {
        &self.paused
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = (&str, &str)> {
        self.keys.entries().iter().map(|(key, message_id)| (key.as_str(), message_id.as_str()))
    }

    pub fn message(&self, id: &str) -> Option<&Row> {
        self.messages.get(id)
    }

    pub fn required_message(&self, id: &str) -> Outcome<&Row> {
        self.message(id).ok_or_else(|| Failure::message(format!("Mailbox message is missing: {id}")))
    }

    pub fn delivery(&self, id: &str) -> Option<&Row> {
        self.deliveries.get(id)
    }

    pub fn required_delivery(&self, id: &str) -> Outcome<&Row> {
        self.delivery(id).ok_or_else(|| Failure::message(format!("Unknown delivery: {id}")))
    }

    pub fn delivery_to(&self, agent_id: &str, delivery_id: &str) -> Option<&Row> {
        self.delivery(delivery_id).filter(|delivery| text(delivery, "recipientAgentId") == agent_id)
    }

    pub fn message_of(&self, delivery: &Value) -> Option<&Row> {
        self.message(text(delivery, "messageId"))
    }

    pub fn required_message_of(&self, delivery: &Value) -> Outcome<&Row> {
        self.required_message(text(delivery, "messageId"))
    }

    pub fn draft(&self, id: &str) -> Option<&Row> {
        self.drafts.iter().find(|draft| text(draft, "id") == id)
    }

    pub fn key(&self, key: &str) -> Option<&str> {
        self.keys.get(key).map(String::as_str)
    }

    pub fn message_id_of_key(&self, key: &str) -> Option<&str> {
        self.key(key).filter(|message_id| !message_id.is_empty())
    }

    pub fn deliveries_for(&self, agent_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.deliveries.listed(BY_AGENT, agent_id)
    }

    pub fn open_deliveries(&self) -> impl DoubleEndedIterator<Item = &Row> {
        self.deliveries.listed(OPEN, "")
    }

    pub fn open_deliveries_for(&self, agent_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.deliveries.listed(OPEN_BY_AGENT, agent_id)
    }

    pub fn queued_for(&self, agent_id: &str) -> Vec<&Row> {
        let mut queued: Vec<_> = self.open_deliveries_for(agent_id).filter(|delivery| is_queued(delivery)).collect();
        queued.sort_by(|left, right| compare_queue(left, right));
        queued
    }

    pub fn deliveries_of_message(&self, message_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.deliveries.listed(BY_MESSAGE, message_id)
    }

    pub fn deliveries_in_order<'a>(&'a self, deliveries: impl IntoIterator<Item = &'a Row>) -> Vec<&'a Row> {
        self.deliveries.in_order(deliveries.into_iter().map(|delivery| text(delivery, "id")))
    }

    pub fn deliveries_with_ids(&self, ids: &IndexSet<String>) -> Vec<&Row> {
        self.deliveries.in_order(ids.iter().map(String::as_str))
    }

    pub fn messages_with_ids(&self, ids: &IndexSet<String>) -> Vec<&Row> {
        self.messages.in_order(ids.iter().map(String::as_str))
    }

    pub fn deliveries_in_turn(&self, turn_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.deliveries.listed(BY_TURN, turn_id)
    }

    pub fn deliveries_of_turn<'a>(
        &'a self,
        agent_id: &'a str,
        turn_id: &'a str,
    ) -> impl DoubleEndedIterator<Item = &'a Row> {
        self.deliveries_in_turn(turn_id).filter(move |delivery| text(delivery, "recipientAgentId") == agent_id)
    }

    pub fn is_sent_to(&self, message_id: &str, agent_id: &str) -> bool {
        self.deliveries_of_message(message_id).any(|delivery| text(delivery, "recipientAgentId") == agent_id)
    }

    pub fn next_queue_order(&self, agent_id: &str) -> f64 {
        self.deliveries_for(agent_id).filter_map(|delivery| queue_order(delivery)).fold(-1.0, f64::max) + 1.0
    }

    pub fn messages_from(&self, agent_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.messages.listed(BY_SENDER, agent_id)
    }

    pub fn replies_to(&self, message_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.messages.listed(BY_REPLY, message_id)
    }

    pub fn messages_of_task(&self, task_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.messages.listed(BY_TASK, task_id)
    }

    pub fn messages_from_task(&self, task_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.messages.listed(BY_SENDER_TASK, task_id)
    }

    pub fn messages_holding(&self, request_id: &str) -> impl DoubleEndedIterator<Item = &Row> + use<'_> {
        self.messages.listed(BY_HELD_REQUEST, request_id)
    }

    pub fn held_request_ids(&self) -> impl Iterator<Item = &str> {
        self.messages.keys(BY_HELD_REQUEST)
    }

    pub fn messages_with(&self, agent_id: &str) -> Vec<&Row> {
        let sent = self.messages.ids(BY_SENDER, agent_id).iter().map(String::as_str);
        let received = self.deliveries_for(agent_id).map(|delivery| text(delivery, "messageId"));
        self.messages.in_order(sent.chain(received))
    }

    pub fn keys_of(&self, message_id: &str) -> impl Iterator<Item = &str> + use<'_> {
        self.keys.ids(KEYS_BY_MESSAGE, message_id).iter().map(String::as_str)
    }

    pub fn source_turn(&self, message_id: &str) -> Option<&str> {
        self.keys_of(message_id).next().and_then(source_turn_of_key)
    }

    pub fn has_reply_from(&self, agent_id: &str, message_id: &str) -> bool {
        self.replies_to(message_id).any(|message| is_from_agent(message, agent_id))
    }

    pub fn has_answer_from(&self, agent_id: &str, request_id: &str) -> bool {
        self.replies_to(request_id).any(|message| is_answer(message) && is_from_agent(message, agent_id))
    }

    pub fn stale_indexes(&self) -> Vec<&'static str> {
        let stale = [self.messages.stale_listings(), self.deliveries.stale_listings(), self.keys.stale_listings()];
        stale.concat()
    }

    pub fn own_request(&self, agent_id: &str, request_id: &str) -> Option<&Row> {
        self.message(request_id)
            .filter(|request| is_from_agent(request, agent_id) && !is_false(request, "expectsReply"))
    }

    pub fn message_files(&self) -> impl Iterator<Item = (&Row, &Value)> {
        self.messages().flat_map(|message| files_of(message).map(move |file| (message, file)))
    }

    pub fn put_message(&mut self, message: Value) -> Replaced {
        self.version += 1;
        put(&mut self.messages, message)
    }

    pub fn undo_message(&mut self, replaced: Replaced) {
        self.version += 1;
        undo(&mut self.messages, replaced);
    }

    pub fn put_delivery(&mut self, delivery: Value) -> Replaced {
        self.version += 1;
        put(&mut self.deliveries, delivery)
    }

    pub fn undo_delivery(&mut self, replaced: Replaced) {
        self.version += 1;
        undo(&mut self.deliveries, replaced);
    }

    pub fn put_key(&mut self, key: &str, message_id: &str) {
        self.version += 1;
        let place = array_index(key).filter(|_| self.keys.get(key).is_none());
        match place {
            Some(index) => {
                let keys = self.keys.entries().keys();
                let before = keys.filter_map(|key| array_index(key)).filter(|known| *known < index).count();
                self.keys.put_at(before, key, message_id.to_string());
            }
            None => {
                self.keys.put(key, message_id.to_string());
            }
        }
    }

    pub fn drop_key(&mut self, key: &str) -> Option<String> {
        self.version += 1;
        self.keys.take(key)
    }

    pub fn drop_keys(&mut self, keys: &HashSet<String>) {
        self.version += 1;
        self.keys.take_all(keys);
    }

    pub fn add_draft(&mut self, draft: Value) {
        self.drafts.push(Arc::new(draft));
    }

    pub fn put_draft(&mut self, draft: Value) -> Option<Row> {
        let index = position(&self.drafts, text(&draft, "id"))?;
        let place = self.drafts.get_mut(index)?;
        Some(std::mem::replace(place, Arc::new(draft)))
    }

    pub fn undo_draft(&mut self, old: Row) {
        let place = position(&self.drafts, text(&old, "id")).and_then(|index| self.drafts.get_mut(index));
        if let Some(place) = place {
            *place = old;
        }
    }

    pub fn take_drafts(&mut self, ids: &HashSet<&str>) -> Vec<(usize, Row)> {
        take_items(&mut self.drafts, |_, draft| ids.contains(text(draft, "id")))
    }

    pub fn undo_take_drafts(&mut self, taken: Vec<(usize, Row)>) {
        return_items(&mut self.drafts, taken);
    }

    pub fn return_drafts_at_end(&mut self, drafts: impl IntoIterator<Item = Row>) {
        for draft in drafts {
            if self.draft(text(&draft, "id")).is_none() {
                self.drafts.push(draft);
            }
        }
    }

    pub fn add_generated(&mut self, file: Row) {
        self.generated.push(file);
    }

    pub fn put_generated(&mut self, index: usize, file: Row) -> Option<Row> {
        self.generated.get_mut(index).map(|place| std::mem::replace(place, file))
    }

    pub fn drop_generated(&mut self, id: &str) -> Vec<(usize, Row)> {
        take_items(&mut self.generated, |_, file| text(file, "id") == id)
    }

    pub fn set_reactions(&mut self, reactions: Vec<Row>) -> Vec<Row> {
        std::mem::replace(&mut self.reactions, reactions)
    }

    pub fn remove(&mut self, removal: &Removal) -> Removed {
        self.version += 1;
        Removed {
            messages: self.messages.take_all(&removal.messages),
            deliveries: self.deliveries.take_all(&removal.deliveries),
            keys: self.keys.take_all(&removal.keys),
            paused: take_items(&mut self.paused, |_, agent| removal.paused.contains(agent)),
            reactions: take_items(&mut self.reactions, |index, _| removal.reactions.contains(&index)),
            generated: take_items(&mut self.generated, |index, _| removal.generated.contains(&index)),
        }
    }

    pub fn undo_remove(&mut self, removed: Removed) {
        self.version += 1;
        self.messages.return_all(removed.messages);
        self.deliveries.return_all(removed.deliveries);
        self.keys.return_all(removed.keys);
        return_items(&mut self.paused, removed.paused);
        return_items(&mut self.reactions, removed.reactions);
        return_items(&mut self.generated, removed.generated);
    }
}
