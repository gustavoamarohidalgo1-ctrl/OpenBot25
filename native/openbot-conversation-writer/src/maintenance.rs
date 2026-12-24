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
pub(super) struct Cursor {
    scope: Scope,
    after_owner_id: Option<String>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Scope {
    Thread,
    Channel,
}

pub(super) fn index_batch(connection: &mut Connection, limit: usize) -> Result<Value> {
    let limit = limit.max(1);
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (complete, mut after) = tx
        .query_row(
            "SELECT backfilled, after_rowid FROM thread_message_search_state WHERE id = 1",
            [],
            |row| Ok((row.get::<_, i64>(0)? == 1, row.get::<_, i64>(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    if complete {
        tx.commit()?;
        return Ok(json!({"indexed":0,"ready":true}));
    }
    let batch = tx
        .prepare_cached(
            "SELECT message.rowid, message.thread_id, message.message_id
         FROM projection_thread_messages message
         WHERE message.rowid > ? AND NOT EXISTS (
           SELECT 1 FROM thread_message_search_map fts_map
           WHERE fts_map.thread_id = message.thread_id AND fts_map.message_id = message.message_id
         ) ORDER BY message.rowid ASC LIMIT ?",
        )?
        .query_map(params![after, limit], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>>>()?;
    let ready = batch.len() < limit;
    let mut indexed = 0;
    if !batch.is_empty() {
        let before: i64 = tx.query_row(
            "SELECT COALESCE(MAX(search_rowid), 0) FROM thread_message_search_map",
            [],
            |row| row.get(0),
        )?;
        let mut insert = tx.prepare_cached(
            "INSERT OR IGNORE INTO thread_message_search_map(thread_id, message_id) VALUES (?, ?)",
        )?;
        for (rowid, thread, message) in batch {
            indexed += insert.execute([thread, message])?;
            after = rowid;
        }
        if indexed > 0 {
            tx.execute(
                "INSERT INTO thread_message_search(rowid, text)
                 SELECT fts_map.search_rowid, COALESCE(json_extract(message.message_json, '$.text'), '')
                 FROM thread_message_search_map fts_map
                 JOIN projection_thread_messages message
                   ON message.thread_id = fts_map.thread_id AND message.message_id = fts_map.message_id
                 WHERE fts_map.search_rowid > ?",
                [before],
            )?;
        }
    }
    tx.execute(
        "INSERT INTO thread_message_search_state (id, backfilled, after_rowid) VALUES (1, ?, ?)
         ON CONFLICT(id) DO UPDATE SET backfilled = excluded.backfilled, after_rowid = excluded.after_rowid",
        params![ready, after],
    )?;
    tx.commit()?;
    Ok(json!({"indexed":indexed,"ready":ready}))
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

pub(super) fn prune_batch(connection: &mut Connection, cursor: Cursor) -> Result<Value> {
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
