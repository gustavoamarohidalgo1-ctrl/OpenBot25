use crate::catalog::{mutation, placeholders, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::js_json;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

const RECEIPT: &str = "SELECT result_json FROM orchestration_command_receipts WHERE command_id = ?";
const HISTORY_CHUNK: usize = 500;

pub struct Event<'a, Payload = Value> {
    pub aggregate_type: &'a str,
    pub aggregate_id: &'a str,
    pub event_type: String,
    pub occurred_at: Option<String>,
    pub payload: Payload,
}

pub fn transaction<T>(db: &Connection, work: impl FnOnce(&Connection) -> Outcome<T>) -> Outcome<T> {
    if !db.is_autocommit() {
        return savepoint(db, work);
    }
    let transaction = db.unchecked_transaction()?;
    let result = work(&transaction)?;
    transaction.commit()?;
    Ok(result)
}

fn savepoint<T>(db: &Connection, work: impl FnOnce(&Connection) -> Outcome<T>) -> Outcome<T> {
    db.execute_batch("SAVEPOINT openbot_savepoint")?;
    let result = work(db);
    if result.is_ok() {
        db.execute_batch("RELEASE openbot_savepoint")?;
    } else if !db.is_autocommit() {
        db.execute_batch("ROLLBACK TO openbot_savepoint; RELEASE openbot_savepoint")?;
    }
    result
}

pub fn command_result(db: &Connection, command_id: &str) -> Outcome<Option<String>> {
    Ok(db.prepare_cached(RECEIPT)?.query_row([command_id], |row| row.get("result_json")).optional()?)
}

pub fn command_value(db: &Connection, command_id: &str) -> Outcome<Option<Value>> {
    Ok(command_result(db, command_id)?.map(|stored| serde_json::from_str(&stored)).transpose()?)
}

pub fn dispatch<T: Serialize + DeserializeOwned>(
    db: &Connection,
    command_id: &str,
    events: &[Event<'_, impl Serialize>],
    project: impl FnOnce(&Connection, &[i64]) -> Outcome<T>,
) -> Outcome<T> {
    if let Some(stored) = command_result(db, command_id)? {
        return Ok(serde_json::from_str(&stored)?);
    }
    transaction(db, |db| record(db, command_id, events, project))
}

pub fn dispatch_in_transaction<T: Serialize + DeserializeOwned>(
    db: &Connection,
    command_id: &str,
    events: &[Event<'_, impl Serialize>],
    project: impl FnOnce(&Connection, &[i64]) -> Outcome<T>,
) -> Outcome<T> {
    if let Some(stored) = command_result(db, command_id)? {
        return Ok(serde_json::from_str(&stored)?);
    }
    require_transaction(db)?;
    record(db, command_id, events, project)
}

pub fn require_transaction(db: &Connection) -> Outcome<()> {
    if db.is_autocommit() { Err(Failure::message("The operation needs an open transaction.")) } else { Ok(()) }
}

fn record<T: Serialize>(
    db: &Connection,
    command_id: &str,
    events: &[Event<'_, impl Serialize>],
    project: impl FnOnce(&Connection, &[i64]) -> Outcome<T>,
) -> Outcome<T> {
    let sequences = append_events(db, command_id, events)?;
    let result = project(db, &sequences)?;
    if has_events(db, command_id)? {
        db.prepare_cached(&mutation("databaseCore.insertOrchestrationCommandReceipts", &[]))?.execute(params![
            command_id,
            clock::now_iso(),
            sequences.first().copied().unwrap_or(0),
            sequences.last().copied().unwrap_or(0),
            js_json::text(&result)?,
        ])?;
    }
    Ok(result)
}

fn append_events(db: &Connection, command_id: &str, events: &[Event<'_, impl Serialize>]) -> Outcome<Vec<i64>> {
    let mut statement = db.prepare_cached(&mutation("databaseCore.insertOrchestrationEvents", &[]))?;
    events
        .iter()
        .map(|event| {
            statement
                .insert(params![
                    clock::uuid(),
                    command_id,
                    event.aggregate_type,
                    event.aggregate_id,
                    event.event_type,
                    event.occurred_at.clone().unwrap_or_else(clock::now_iso),
                    js_json::text(&event.payload)?,
                ])
                .map_err(Failure::from)
        })
        .collect()
}

fn has_events(db: &Connection, command_id: &str) -> Outcome<bool> {
    Ok(db.prepare_cached(&query("databaseCore.dispatch", &[]))?.exists([command_id])?)
}

pub fn delete_aggregate_history(db: &Connection, aggregate_type: &str, aggregate_ids: &[&str]) -> Outcome<()> {
    for ids in aggregate_ids.chunks(HISTORY_CHUNK) {
        let marks = placeholders(ids.len());
        for name in [
            "databaseCore.deleteOrchestrationCommandReceiptsForDeleteAggregateHistory",
            "databaseCore.deleteOrchestrationEventsForDeleteAggregateHistory",
        ] {
            let values = std::iter::once(aggregate_type).chain(ids.iter().copied());
            db.prepare(&mutation(name, &[&marks]))?.execute(params_from_iter(values))?;
        }
    }
    Ok(())
}

pub fn supersede_aggregate_events(
    db: &Connection,
    aggregate_type: &str,
    aggregate_id: &str,
    before: i64,
) -> Outcome<()> {
    let sql = mutation("databaseCore.deleteOrchestrationEventsForSupersedeAggregateEvents", &[]);
    let commands: Vec<String> = db
        .prepare_cached(&sql)?
        .query_map(params![aggregate_type, aggregate_id, before], |row| row.get("command_id"))?
        .collect::<rusqlite::Result<_>>()?;
    delete_receipts_of(db, &commands)
}

pub fn delete_receipts_of(db: &Connection, commands: &[String]) -> Outcome<()> {
    let sql = mutation("databaseCore.deleteOrchestrationCommandReceiptsForDeleteReceiptsOf", &[]);
    let mut statement = db.prepare_cached(&sql)?;
    for command in commands {
        statement.execute([command, command])?;
    }
    Ok(())
}
