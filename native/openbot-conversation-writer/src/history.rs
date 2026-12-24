use openbot_provider_history_store::staging::{self, Context, Fragment, PriorTurn, Stored};
use openbot_sql::error_parts;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Stage {
    session_id: String,
    fragment: Fragment,
    now: String,
}

fn committed(
    connection: &mut Connection,
    work: impl FnOnce(&Transaction) -> Result<Value, String>,
) -> Result<Value, String> {
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql_error)?;
    let result = work(&tx)?;
    tx.commit().map_err(sql_error)?;
    Ok(result)
}

pub(super) fn stage_history(connection: &mut Connection, input: Stage) -> Result<Value, String> {
    committed(connection, |tx| {
        stage(tx, &input.session_id, input.fragment, &input.now)
    })
}

pub(super) fn compact_history(connection: &mut Connection, after: i64) -> Result<Value, String> {
    committed(connection, |tx| compact_batch(tx, after).map_err(sql_error))
}

fn sql_error(error: rusqlite::Error) -> String {
    error_parts(&error).0
}

fn has_compacted(tx: &Transaction, session: &str, turn: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached(
        "SELECT 1 FROM provider_history_staging WHERE session_id = ? AND turn_id = ?
         AND substr(item_json, 1, 8) = '\"sha256:' LIMIT 1",
    )?
    .exists([session, turn])
}

fn context(tx: &Transaction, session: &str, turn: &str) -> Result<Context, String> {
    let state = tx
        .prepare_cached(
            "SELECT state,cursor_json FROM provider_history_imports WHERE session_id = ?",
        )
        .map_err(sql_error)?
        .query_row([session], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .optional()
        .map_err(sql_error)?
        .ok_or_else(|| format!("Unknown provider history session: {session}"))?;
    let (state, cursor) = state;
    if !matches!(state.as_str(), "pending" | "active" | "complete" | "failed") {
        return Err(format!("Invalid provider history import state: {state}"));
    }
    if let Some(text) = cursor {
        serde_json::from_str::<Value>(&text).map_err(|_| "Invalid provider history cursor.")?;
    }
    let prior = tx
        .prepare_cached(
            "SELECT complete, imported, turn_status FROM provider_history_turns
             WHERE session_id = ? AND turn_id = ?",
        )
        .map_err(sql_error)?
        .query_row([session, turn], |row| {
            Ok(PriorTurn {
                complete: row.get(0)?,
                imported: row.get(1)?,
                turn_status: row.get(2)?,
            })
        })
        .optional()
        .map_err(sql_error)?;
    let max_index = tx
        .prepare_cached(
            "SELECT MAX(item_index) FROM provider_history_staging
             WHERE session_id = ? AND turn_id = ?",
        )
        .map_err(sql_error)?
        .query_row([session, turn], |row| row.get(0))
        .map_err(sql_error)?;
    let compacted = prior.is_some() && has_compacted(tx, session, turn).map_err(sql_error)?;
    Ok(Context {
        prior,
        max_index,
        compacted,
        state,
        has_cursor: false,
    })
}

fn stage(tx: &Transaction, session: &str, fragment: Fragment, now: &str) -> Result<Value, String> {
    let turn = fragment.turn_id.as_str();
    let prior = context(tx, session, turn)?;
    let compacted = prior.compacted;
    let mut find = tx
        .prepare_cached(
            "SELECT item_index, item_json FROM provider_history_staging
         WHERE session_id = ? AND turn_id = ? AND item_key = ?",
        )
        .map_err(sql_error)?;
    let plan = staging::plan(&fragment, prior, |_, key| {
        find.query_row([session, turn, key], |row| {
            Ok(Stored {
                item_index: row.get(0)?,
                item_json: row.get(1)?,
            })
        })
        .optional()
        .map_err(sql_error)
    })?;
    tx.prepare_cached(
        "INSERT INTO provider_history_turns
         (session_id, turn_id, turn_status, turn_started_at, complete, imported, updated_at)
         VALUES (?, ?, ?, ?, ?, 0, ?)
         ON CONFLICT(session_id, turn_id) DO UPDATE SET
         turn_status = COALESCE(excluded.turn_status, provider_history_turns.turn_status),
         turn_started_at = COALESCE(excluded.turn_started_at, provider_history_turns.turn_started_at),
         complete = MAX(provider_history_turns.complete, excluded.complete),
         imported = provider_history_turns.imported,
         updated_at = excluded.updated_at
         WHERE provider_history_turns.turn_status IS NOT COALESCE(excluded.turn_status, provider_history_turns.turn_status)
         OR provider_history_turns.turn_started_at
         IS NOT COALESCE(excluded.turn_started_at, provider_history_turns.turn_started_at)
         OR provider_history_turns.complete < excluded.complete",
    )
    .map_err(sql_error)?
    .execute(params![
        session, turn, fragment.status, fragment.started_at, fragment.complete, now
    ])
    .map_err(sql_error)?;
    let mut insert = tx
        .prepare_cached(
            "INSERT INTO provider_history_staging
         (session_id, turn_id, item_key, item_index, item_json, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(session_id, turn_id, item_key) DO UPDATE SET
         item_index = excluded.item_index,
         imported = CASE WHEN provider_history_staging.item_json = excluded.item_json
         THEN provider_history_staging.imported ELSE 0 END,
         item_json = excluded.item_json,
         updated_at = excluded.updated_at",
        )
        .map_err(sql_error)?;
    for write in &plan.writes {
        insert
            .execute(params![
                session,
                turn,
                write.key,
                write.index,
                write.text(&fragment),
                now
            ])
            .map_err(sql_error)?;
    }
    if plan.changed {
        tx.execute(
            "UPDATE provider_history_turns SET imported = 0, updated_at = ?
             WHERE session_id = ? AND turn_id = ?",
            [now, session, turn],
        )
        .map_err(sql_error)?;
    }
    if let Some(state) = plan.state {
        tx.execute(
            "UPDATE provider_history_imports SET cursor_json = NULLIF(cursor_json, 'null'),
             state = ?, updated_at = ? WHERE session_id = ?",
            [state, now, session],
        )
        .map_err(sql_error)?;
    }
    let remaining = compacted && has_compacted(tx, session, turn).map_err(sql_error)?;
    Ok(json!({"turnImported":plan.turn_imported,
        "rewroteItems":plan.rewrote_items,"compactedItems":remaining}))
}

const BATCH_ROWS: usize = 256;
const BATCH_BYTES: usize = 4 * 1024 * 1024;
const ELIGIBLE: &str = "s.imported = 1 AND substr(s.item_json, 1, 8) <> '\"sha256:'
    AND t.complete = 1 AND t.imported = 1 AND i.provider IN ('codex', 'claude')";
const SELECT_STAGED: &str = "SELECT s.rowid, s.item_json FROM provider_history_staging s
    CROSS JOIN provider_history_turns t ON t.session_id = s.session_id AND t.turn_id = s.turn_id
    CROSS JOIN provider_history_imports i ON i.session_id = s.session_id";

struct Compaction {
    rows: Vec<(i64, String)>,
    bytes: usize,
}

fn select(
    tx: &Transaction,
    scope: Option<(&str, &str)>,
    after: i64,
) -> rusqlite::Result<Compaction> {
    let mut batch = Compaction {
        rows: Vec::new(),
        bytes: 0,
    };
    if !tx
        .prepare_cached("SELECT 1 FROM schema_migrations WHERE version = 64")?
        .exists([])?
    {
        return Ok(batch);
    }
    let predicate = if scope.is_some() {
        "s.session_id = ? AND s.turn_id = ?"
    } else {
        "s.rowid > ?"
    };
    let mut statement = tx.prepare_cached(&format!(
        "{SELECT_STAGED} WHERE {predicate} AND {ELIGIBLE} ORDER BY s.rowid"
    ))?;
    let mut rows = match scope {
        Some((session, turn)) => statement.query([session, turn])?,
        None => statement.query([after])?,
    };
    while let Some(row) = rows.next()? {
        let value = row.get_ref(1)?;
        let raw = value.as_str().map_err(|_| {
            rusqlite::Error::InvalidColumnType(1, "item_json".into(), value.data_type())
        })?;
        batch.bytes += raw.len();
        batch.rows.push((row.get(0)?, staging::digest(raw)));
        if scope.is_none() && (batch.rows.len() >= BATCH_ROWS || batch.bytes >= BATCH_BYTES) {
            break;
        }
    }
    Ok(batch)
}

fn replace(tx: &Transaction, batch: &Compaction) -> rusqlite::Result<()> {
    if batch.rows.is_empty() {
        return Ok(());
    }
    let mut remove = tx.prepare_cached(
        "DELETE FROM provider_history_staging WHERE rowid = ?
        RETURNING session_id, turn_id, item_key, item_index, imported, updated_at",
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO provider_history_staging
        (rowid, session_id, turn_id, item_key, item_index, item_json, imported, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )?;
    for (id, digest) in &batch.rows {
        let (session, turn, key, index, imported, updated) = remove.query_row([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;
        insert.execute(params![
            id, session, turn, key, index, digest, imported, updated
        ])?;
    }
    Ok(())
}

pub(super) fn compact_turn(tx: &Transaction, session: &str, turn: &str) -> Result<(), String> {
    let batch = select(tx, Some((session, turn)), 0).map_err(sql_error)?;
    replace(tx, &batch).map_err(sql_error)
}

fn compact_batch(tx: &Transaction, after: i64) -> rusqlite::Result<Value> {
    let batch = select(tx, None, after)?;
    replace(tx, &batch)?;
    Ok(json!({"rows":batch.rows.len(),"bytes":batch.bytes,
        "lastRowId":batch.rows.last().map(|(id,_)|id)}))
}
