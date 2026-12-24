pub mod deletions;
pub mod history;
mod mailbox;
mod maintenance;
pub mod messages;
pub mod order;
pub mod projection;
pub mod retention;
mod roster;
pub mod sessions;
pub mod writes;

use crate::clock::{iso_from_millis, now_millis};
use crate::failure::{Failure, Outcome};
use crate::js_json::repaired_input;
use crate::orchestration::transaction;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

const REMEMBERED_STREAMS: usize = 1024;

type StreamKey = [String; 3];

#[derive(Default)]
pub struct WriterState {
    streamed: HashMap<StreamKey, i64>,
    order: VecDeque<StreamKey>,
}

impl WriterState {
    fn streamed(&self, key: &StreamKey) -> Option<i64> {
        self.streamed.get(key).copied()
    }

    fn remember_streamed(&mut self, key: StreamKey, sequence: i64) {
        if self.streamed.insert(key.clone(), sequence).is_some() {
            self.order.retain(|known| *known != key);
        }
        self.order.push_back(key);
        if self.order.len() > REMEMBERED_STREAMS
            && let Some(oldest) = self.order.pop_front()
        {
            self.streamed.remove(&oldest);
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesAndMailbox {
    mailbox_input: mailbox::MailboxInput,
    changes_input: Option<writes::ChangesInput>,
}

#[derive(Deserialize)]
pub struct StageInput {
    staged: String,
    now: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", content = "input", rename_all = "camelCase")]
pub enum Command {
    PersistConversationChanges(writes::ChangesInput),
    AppendConversationMessage(writes::AppendInput),
    WriteStreamUpdates(Vec<writes::StreamInput>),
    StageHistory(StageInput),
    CompactHistory(i64),
    IndexMessages(usize),
    PruneRetention(retention::Cursor),
    SaveSnapshot(writes::SnapshotInput),
    UpsertProviderHistoryMessage(writes::UpsertInput),
    DeleteThreadHistory(writes::DeleteHistoryInput),
    ImportProviderHistoryMessages(writes::ImportInput),
    ReplaceMailboxState(mailbox::MailboxInput),
    ApplyMailboxChanges(mailbox::MailboxInput),
    PersistConversationChangesAndMailbox(ChangesAndMailbox),
    ReplaceAgents(roster::ReplaceAgentsInput),
    #[serde(deserialize_with = "repaired_input")]
    BindProviderSession(sessions::BindInput),
    DeactivateProviderSessions(sessions::DeactivateInput),
    UpdateProviderSessionConfig(sessions::ConfigInput),
    ChangedMessages(writes::ChangedInput),
}

pub fn run(db: &mut Connection, state: &mut WriterState, command: Command) -> Outcome {
    match command {
        Command::PersistConversationChanges(input) => reply(writes::persist_changes(db, input)?),
        Command::AppendConversationMessage(input) => reply(writes::append_message(db, input)?),
        Command::WriteStreamUpdates(inputs) => reply(writes::stream_batch(db, state, inputs)?),
        Command::StageHistory(StageInput { staged, now }) => {
            let staged = history::Stage::parse(&staged)?;
            transaction(db, |db| Ok(history::stage(db, &staged, None, &now)?))
        }
        Command::CompactHistory(after) => transaction(db, |db| Ok(history::compact_batch(db, after)?)),
        Command::IndexMessages(limit) => Ok(maintenance::index_batch(db, limit)?),
        Command::PruneRetention(cursor) => Ok(retention::prune_batch(db, cursor)?),
        Command::SaveSnapshot(mut input) => transaction(db, |db| {
            if let Some(mailbox) = input.mailbox.take() {
                mailbox::write_mailbox(db, &mailbox)?;
            }
            reply(writes::save_snapshot(db, input)?)
        }),
        Command::UpsertProviderHistoryMessage(input) => reply(writes::upsert_history_message(db, &input)?),
        Command::DeleteThreadHistory(input) => reply(writes::delete_history(db, &input)?),
        Command::ImportProviderHistoryMessages(input) => reply(writes::import_history(db, input)?),
        Command::ReplaceMailboxState(input) | Command::ApplyMailboxChanges(input) => {
            reply(mailbox::write_mailbox(db, &input)?)
        }
        Command::PersistConversationChangesAndMailbox(input) => transaction(db, |db| {
            mailbox::write_mailbox(db, &input.mailbox_input)?;
            match input.changes_input {
                Some(changes) => reply(writes::persist_changes(db, changes)?),
                None => Ok(Value::Null),
            }
        }),
        Command::ReplaceAgents(input) => reply(roster::replace_agents(db, &input)?),
        Command::BindProviderSession(input) => reply(sessions::bind(db, input)?),
        Command::DeactivateProviderSessions(input) => reply(sessions::deactivate(db, &input)?),
        Command::UpdateProviderSessionConfig(input) => reply(sessions::configure(db, &input)?),
        Command::ChangedMessages(input) => reply(writes::changed_messages(db, &input)?),
    }
}

impl From<history::HistoryError> for Failure {
    fn from(error: history::HistoryError) -> Failure {
        match error {
            history::HistoryError::Sql(error) => error.into(),
            history::HistoryError::Text(message) => message.into(),
        }
    }
}

fn reply(value: impl Serialize) -> Outcome {
    Ok(serde_json::to_value(value)?)
}
