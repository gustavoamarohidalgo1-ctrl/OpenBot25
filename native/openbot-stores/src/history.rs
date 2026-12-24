mod compaction;
mod imports;
mod mcp_servers;
mod messaging;
#[path = "../../openbot-provider-history-read/src/read.rs"]
mod read;

use crate::args::Args;
use crate::conversation::writer::{history as provider, retention};
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;
use serde_json::{Value, json};

const UNAVAILABLE: &str = "Native operation is unavailable.";

impl From<provider::HistoryError> for Failure {
    fn from(error: provider::HistoryError) -> Failure {
        match error {
            provider::HistoryError::Sql(error) => error.into(),
            provider::HistoryError::Text(message) => message.into(),
        }
    }
}

fn current_messages(db: &Connection, messages: Vec<Value>) -> Outcome<Vec<Value>> {
    if messages.is_empty() {
        return Ok(messages);
    }
    let changed: Option<String> = db
        .prepare_cached("SELECT openbot_current_messages(?)")?
        .query_row([serde_json::to_string(&messages)?], |row| row.get(0))?;
    match changed.map(|text| serde_json::from_str(&text)).transpose()? {
        None => Ok(messages),
        Some(Value::Array(current)) if current.len() == messages.len() => Ok(current),
        Some(_) => Err(Failure::message(UNAVAILABLE)),
    }
}

fn prune_all(db: &mut Connection) -> Outcome {
    let mut cursor = json!({ "scope": "thread", "afterOwnerId": null });
    let (mut activities, mut tombstones) = (0, 0);
    while !cursor.is_null() {
        let mut batch = retention::prune_batch(db, serde_json::from_value(cursor)?)?;
        activities += batch["threadActivitiesRemoved"].as_i64().unwrap_or(0);
        tombstones += batch["syncTombstonesRemoved"].as_i64().unwrap_or(0);
        cursor = batch["next"].take();
    }
    Ok(json!({ "threadActivitiesRemoved": activities, "syncTombstonesRemoved": tombstones }))
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    let (part, operation) = name.split_once('.').unwrap_or((name, ""));
    match part {
        "imports" => imports::run(db, operation, args),
        "mcpServers" => mcp_servers::run(db, operation, args),
        "messaging" => messaging::run(db, operation, args),
        "compactThreadEvents" => compaction::next_batch(db, args),
        "endThreadEventCompaction" => compaction::end(args),
        "pruneRetention" => prune_all(db),
        "pruneRetentionBatch" => Ok(retention::prune_batch(db, args.parse(0)?)?),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run_files(name: &str, _args: &Args) -> Outcome {
    Err(Failure::unknown(name))
}
