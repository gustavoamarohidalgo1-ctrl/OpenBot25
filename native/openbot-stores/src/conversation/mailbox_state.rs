use super::writer::messages::unavailable;
use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::failure::{Failure, Outcome};
use crate::js_json::{parse, repaired, well_formed};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value, json};

const MAX_ERROR_LENGTH: usize = 2_000;

fn rows<T>(db: &Connection, name: &str, read: impl FnMut(&Row) -> rusqlite::Result<T>) -> Outcome<Vec<T>> {
    let mut statement = db.prepare_cached(&query(&format!("mailboxProjection.{name}"), &[]))?;
    Ok(statement.query_map((), read)?.collect::<rusqlite::Result<_>>()?)
}

fn kept_error(text: &str) -> String {
    let units: Vec<u16> = well_formed(text.to_string()).encode_utf16().collect();
    String::from_utf16_lossy(&units[..units.len().min(MAX_ERROR_LENGTH)])
}

fn documents(db: &Connection, name: &str) -> Outcome<Vec<Value>> {
    let texts: Vec<String> = rows(db, name, |row| row.get(0))?;
    texts.iter().map(|text| parse(text).map(repaired).map_err(|_| unavailable())).collect()
}

fn reaction(row: &Row) -> rusqlite::Result<Value> {
    let text = |column: &str| row.get::<_, String>(column);
    let actor = match text("actor_kind")?.as_str() {
        "agent" => json!({ "kind": "agent", "agentId": text("actor_agent_id")? }),
        _ => json!({ "kind": "user" }),
    };
    Ok(json!({
        "agentId": text("agent_id")?,
        "messageId": text("message_id")?,
        "emoji": text("emoji")?,
        "actor": actor,
        "updatedAt": text("updated_at")?,
    }))
}

fn read_state(db: &Connection) -> Outcome<Option<Value>> {
    if !db.prepare_cached(&query("mailboxProjection.readMailboxState", &[]))?.exists(["__mailbox__"])? {
        return Ok(None);
    }
    let idempotency = rows(db, "readMailboxStateProjectionMailboxIdempotency", |row| {
        Ok((row.get("idempotency_key")?, Value::String(row.get("message_id")?)))
    })?;
    Ok(Some(json!({
        "version": 3,
        "messages": documents(db, "readMailboxStateProjectionMailboxMessages")?,
        "deliveries": documents(db, "readMailboxStateProjectionDeliveries")?,
        "drafts": documents(db, "readMailboxStateProjectionAttachments")?,
        "generatedAttachments": documents(db, "readMailboxStateProjectionAttachments2")?,
        "pausedAgentIds": rows(db, "readMailboxStateProjectionQueueState", |row| row.get::<_, String>("agent_id"))?,
        "idempotency": idempotency.into_iter().collect::<Map<String, Value>>(),
        "reactions": rows(db, "readMailboxStateProjectionReactions", reaction)?,
    })))
}

fn pending_file_deletions(db: &Connection) -> Outcome<Vec<Value>> {
    rows(db, "pendingFileDeletions", |row| {
        Ok(json!({ "id": row.get::<_, String>("id")?, "path": row.get::<_, String>("path")? }))
    })
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "readMailboxState" => reply(read_state(db)?),
        "pendingFileDeletions" => reply(pending_file_deletions(db)?),
        "completeFileDeletion" => {
            let sql = mutation("mailboxProjection.deleteFileDeletionOutbox", &[]);
            db.prepare_cached(&sql)?.execute([args.text(0)?])?;
            Ok(Value::Null)
        }
        "failFileDeletion" => {
            let error = kept_error(args.text(1)?);
            let sql = mutation("mailboxProjection.updateFileDeletionOutbox", &[]);
            db.prepare_cached(&sql)?.execute([error.as_str(), args.text(0)?])?;
            Ok(Value::Null)
        }
        _ => Err(Failure::unknown(name)),
    }
}
