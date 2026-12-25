use crate::catalog::query;
use crate::conversation::writer::messages::unavailable;
use crate::failure::Outcome;
use crate::js_json::{parse, repaired};
use rusqlite::{Connection, Row, RowIndex, types};
use serde_json::{Map, Value, json};

type Column<T> = rusqlite::Result<Option<T>>;

pub fn stored_text(row: &Row, column: impl RowIndex) -> Column<String> {
    Ok(match row.get(column)? {
        types::Value::Text(text) => Some(text),
        _ => None,
    })
}

fn rows<T>(db: &Connection, name: &str, read: impl FnMut(&Row) -> Column<T>) -> Outcome<Vec<T>> {
    let mut statement = db.prepare_cached(&query(&format!("mailboxProjection.{name}"), &[]))?;
    let rows: Option<Vec<T>> = statement.query_map((), read)?.collect::<rusqlite::Result<_>>()?;
    rows.ok_or_else(unavailable)
}

fn documents(db: &Connection, name: &str) -> Outcome<Vec<Value>> {
    let texts = rows(db, name, |row| stored_text(row, 0))?;
    texts.iter().map(|text| parse(text).map(repaired).map_err(|_| unavailable())).collect()
}

fn idempotency(row: &Row) -> Column<(String, Value)> {
    let key = stored_text(row, "idempotency_key")?;
    Ok(key.zip(stored_text(row, "message_id")?.map(Value::String)))
}

fn actor(row: &Row) -> Column<Value> {
    if stored_text(row, "actor_kind")?.as_deref() != Some("agent") {
        return Ok(Some(json!({ "kind": "user" })));
    }
    Ok(stored_text(row, "actor_agent_id")?.map(|agent_id| json!({ "kind": "agent", "agentId": agent_id })))
}

fn reaction(row: &Row) -> Column<Value> {
    let fields = [
        ("agentId", stored_text(row, "agent_id")?.map(Value::String)),
        ("messageId", stored_text(row, "message_id")?.map(Value::String)),
        ("emoji", stored_text(row, "emoji")?.map(Value::String)),
        ("actor", actor(row)?),
        ("updatedAt", stored_text(row, "updated_at")?.map(Value::String)),
    ];
    Ok(fields.into_iter().map(|(name, value)| Some((name.to_string(), value?))).collect())
}

pub fn js_date_millis(db: &Connection, text: &str) -> Outcome<Option<i64>> {
    let millis: Option<f64> =
        db.prepare_cached("SELECT openbot_date_millis(?1)")?.query_row([text], |row| row.get(0))?;
    Ok(millis.map(|millis| millis as i64))
}

pub fn read_state(db: &Connection) -> Outcome<Option<Value>> {
    if !db.prepare_cached(&query("mailboxProjection.readMailboxState", &[]))?.exists(["__mailbox__"])? {
        return Ok(None);
    }
    let idempotency = rows(db, "readMailboxStateProjectionMailboxIdempotency", idempotency)?;
    Ok(Some(json!({
        "version": 3,
        "messages": documents(db, "readMailboxStateProjectionMailboxMessages")?,
        "deliveries": documents(db, "readMailboxStateProjectionDeliveries")?,
        "drafts": documents(db, "readMailboxStateProjectionAttachments")?,
        "generatedAttachments": documents(db, "readMailboxStateProjectionAttachments2")?,
        "pausedAgentIds": rows(db, "readMailboxStateProjectionQueueState", |row| stored_text(row, "agent_id"))?,
        "idempotency": idempotency.into_iter().collect::<Map<String, Value>>(),
        "reactions": rows(db, "readMailboxStateProjectionReactions", reaction)?,
    })))
}
