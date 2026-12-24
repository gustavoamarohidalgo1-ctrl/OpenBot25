use super::{iso_from_millis, now_millis};
use rusqlite::{Connection, OptionalExtension, Result, Transaction, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const RETENTION_MS: i64 = 30 * 86_400_000;
const ACTIVITIES_PER_THREAD: i64 = 500;
const SYNC_OFFSET: i64 = 1_001;
const OWNERS_PER_BATCH: usize = 25;
const ROWS_PER_DELETE: usize = 2_000;
const BATCH_TIME: Duration = Duration::from_millis(15);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    scope: Scope,
    after_owner_id: Option<String>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Scope {
    Thread,
    Channel,
}

impl Scope {
    fn name(self) -> &'static str {
        match self {
            Self::Thread => "thread",
            Self::Channel => "channel",
        }
    }

    fn next(self, after: Option<&str>) -> Value {
        json!({"scope": self.name(), "afterOwnerId": after})
    }

    fn owners(self, db: &Connection, after: Option<&str>) -> Result<Vec<String>> {
        let (table, column) = match self {
            Self::Thread => ("projection_threads", "thread_id"),
            Self::Channel => ("projection_channels", "channel_id"),
        };
        let filter = if after.is_some() {
            format!(" WHERE {column} > ?2")
        } else {
            String::new()
        };
        let mut statement = db.prepare_cached(&format!(
            "SELECT {column} FROM {table}{filter} ORDER BY {column} LIMIT ?1"
        ))?;
        let args = match after.as_ref() {
            Some(_) => params![OWNERS_PER_BATCH, after],
            None => params![OWNERS_PER_BATCH],
        };
        statement.query_map(args, |row| row.get(0))?.collect()
    }
}

fn prune_activities(tx: &Transaction, owner: &str, cutoff: &str) -> Result<usize> {
    let boundary: Option<i64> = tx
        .prepare_cached(
            "SELECT last_event_sequence FROM projection_thread_activities
         WHERE thread_id = ? ORDER BY last_event_sequence DESC LIMIT 1 OFFSET ?",
        )?
        .query_row(params![owner, ACTIVITIES_PER_THREAD - 1], |row| row.get(0))
        .optional()?;
    let Some(sequence) = boundary else {
        return Ok(0);
    };
    tx.prepare_cached(
        "DELETE FROM projection_thread_activities WHERE rowid IN (
           SELECT rowid FROM projection_thread_activities
           WHERE thread_id = ? AND last_event_sequence < ? AND created_at < ? LIMIT ?
        )",
    )?
    .execute(params![owner, sequence, cutoff, ROWS_PER_DELETE])
}

fn prune_tombstones(tx: &Transaction, scope: Scope, owner: &str) -> Result<usize> {
    let boundary: Option<i64> = tx
        .prepare_cached(
            "SELECT sequence FROM sync_message_changes WHERE scope = ? AND owner_id = ?
         ORDER BY sequence DESC LIMIT 1 OFFSET ?",
        )?
        .query_row(params![scope.name(), owner, SYNC_OFFSET], |row| row.get(0))
        .optional()?;
    let Some(sequence) = boundary else {
        return Ok(0);
    };
    tx.prepare_cached(
        "DELETE FROM sync_message_changes WHERE sequence IN (
           SELECT sequence FROM sync_message_changes
           WHERE scope = ? AND owner_id = ? AND sequence < ? AND deleted = 1 LIMIT ?
        )",
    )?
    .execute(params![scope.name(), owner, sequence, ROWS_PER_DELETE])
}

pub fn prune_batch(connection: &mut Connection, cursor: Cursor) -> Result<Value> {
    let scope = cursor.scope;
    let mut previous = cursor.after_owner_id.as_deref();
    let owners = scope.owners(connection, previous)?;
    let cutoff = iso_from_millis(now_millis() - RETENTION_MS);
    let mut activities = 0;
    let mut tombstones = 0;
    let mut next = match scope {
        Scope::Thread => Scope::Channel.next(None),
        Scope::Channel => Value::Null,
    };
    let started = Instant::now();
    for (index, owner) in owners.iter().enumerate() {
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let removed = match scope {
            Scope::Thread => prune_activities(&tx, owner, &cutoff)?,
            Scope::Channel => 0,
        };
        let deleted = prune_tombstones(&tx, scope, owner)?;
        tx.commit()?;
        activities += removed;
        tombstones += deleted;
        if removed >= ROWS_PER_DELETE || deleted >= ROWS_PER_DELETE {
            next = scope.next(previous);
            break;
        }
        if started.elapsed() >= BATCH_TIME || index + 1 == OWNERS_PER_BATCH {
            next = scope.next(Some(owner));
            break;
        }
        previous = Some(owner);
    }
    Ok(json!({
        "threadActivitiesRemoved":activities,
        "syncTombstonesRemoved":tombstones,"next":next
    }))
}
