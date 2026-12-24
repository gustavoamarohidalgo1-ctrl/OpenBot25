use openbot_provider_history_store::staging::{self, Context, Fragment, PriorTurn, Stored};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    session_id: String,
    fragment: Value,
}

pub struct Stage {
    pub session_id: String,
    fragment: Fragment,
}

impl Stage {
    pub fn parse(text: &str) -> Result<Stage, HistoryError> {
        let Input { session_id, fragment } = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        Ok(Stage { session_id, fragment: Fragment::parse(&fragment)? })
    }
}

pub enum HistoryError {
    Sql(rusqlite::Error),
    Text(String),
}

impl From<rusqlite::Error> for HistoryError {
    fn from(error: rusqlite::Error) -> HistoryError {
        HistoryError::Sql(error)
    }
}

impl From<String> for HistoryError {
    fn from(message: String) -> HistoryError {
        HistoryError::Text(match message.as_str() {
            "invalidRequest" => "Native operation is unavailable.".to_string(),
            _ => message,
        })
    }
}

fn has_compacted(tx: &Connection, session: &str, turn: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached(
        "SELECT 1 FROM provider_history_staging WHERE session_id = ? AND turn_id = ?
         AND substr(item_json, 1, 8) = '\"sha256:' LIMIT 1",
    )?
    .exists([session, turn])
}

fn context(tx: &Connection, session: &str, turn: &str) -> Result<Context, HistoryError> {
    let state = tx
        .prepare_cached(
            "SELECT state,cursor_json FROM provider_history_imports WHERE session_id = ?",
        )?
        .query_row([session], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .optional()?
        .ok_or_else(|| format!("Unknown provider history session: {session}"))?;
    let (state, cursor) = state;
    if !matches!(state.as_str(), "pending" | "active" | "complete" | "failed") {
        return Err(format!("Invalid provider history import state: {state}").into());
    }
    if let Some(text) = cursor {
        serde_json::from_str::<Value>(&text).map_err(|_| "Invalid provider history cursor.".to_string())?;
    }
    let prior = tx
        .prepare_cached(
            "SELECT complete, imported, turn_status FROM provider_history_turns
             WHERE session_id = ? AND turn_id = ?",
        )?
        .query_row([session, turn], |row| {
            Ok(PriorTurn {
                complete: row.get(0)?,
                imported: row.get(1)?,
                turn_status: row.get(2)?,
            })
        })
        .optional()?;
    let max_index = tx
        .prepare_cached(
            "SELECT MAX(item_index) FROM provider_history_staging
             WHERE session_id = ? AND turn_id = ?",
        )?
        .query_row([session, turn], |row| row.get(0))?;
    let compacted = prior.is_some() && has_compacted(tx, session, turn)?;
    Ok(Context {
        prior,
        max_index,
        compacted,
        state,
        has_cursor: false,
    })
}

pub fn stage(
    tx: &Connection,
    Stage { session_id, fragment }: &Stage,
    cursor: Option<&Value>,
    now: &str,
) -> Result<Value, HistoryError> {
    let session = session_id.as_str();
    let turn = fragment.turn_id.as_str();
    let mut prior = context(tx, session, turn)?;
    prior.has_cursor = cursor.is_some();
    let compacted = prior.compacted;
    let mut find = tx
        .prepare_cached(
            "SELECT item_index, item_json FROM provider_history_staging
         WHERE session_id = ? AND turn_id = ? AND item_key = ?",
        )?;
    let plan = staging::plan(fragment, prior, |key| {
        let stored = find.query_row([session, turn, key], |row| {
            Ok(Stored {
                item_index: row.get(0)?,
                item_json: row.get(1)?,
            })
        });
        Ok::<_, HistoryError>(stored.optional()?)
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
    )?
    .execute(params![
        session, turn, fragment.status, fragment.started_at, fragment.complete, now
    ])?;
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
        )?;
    for write in &plan.writes {
        insert
            .execute(params![
                session,
                turn,
                write.key,
                write.index,
                write.text(fragment),
                now
            ])?;
    }
    if plan.changed {
        tx.execute(
            "UPDATE provider_history_turns SET imported = 0, updated_at = ?
             WHERE session_id = ? AND turn_id = ?",
            [now, session, turn],
        )?;
    }
    if let Some(state) = plan.state {
        tx.execute(
            "UPDATE provider_history_imports SET cursor_json = COALESCE(?, NULLIF(cursor_json, 'null')),
             state = ?, updated_at = ? WHERE session_id = ?",
            params![cursor.map(staging::encode_js_json).transpose()?, state, now, session],
        )?;
    }
    let remaining = compacted && has_compacted(tx, session, turn)?;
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
    tx: &Connection,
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

fn replace(tx: &Connection, batch: &Compaction) -> rusqlite::Result<()> {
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

pub fn compact_turn(tx: &Connection, session: &str, turn: &str) -> Result<(), HistoryError> {
    let batch = select(tx, Some((session, turn)), 0)?;
    Ok(replace(tx, &batch)?)
}

pub fn compact_batch(tx: &Connection, after: i64) -> rusqlite::Result<Value> {
    let batch = select(tx, None, after)?;
    replace(tx, &batch)?;
    Ok(json!({"lastRowId":batch.rows.last().map(|(id,_)|id),
        "rows":batch.rows.len(),"bytes":batch.bytes}))
}
