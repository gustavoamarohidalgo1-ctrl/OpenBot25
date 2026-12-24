use rusqlite::{Connection, OptionalExtension, Result, TransactionBehavior, params};
use serde_json::{Value, json};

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
