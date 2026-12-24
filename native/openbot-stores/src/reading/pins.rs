use crate::args::Args;
use crate::catalog::{mutation, query};
use crate::failure::{Failure, Outcome};
use crate::reading::json::{array, json, object};
use crate::reading::message::decode_message;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
struct Sender {
    id: String,
    name: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Pinner {
    Agent { agent_id: String },
    Person { sender: Option<Sender> },
}

fn pinner(row: &Row<'_>) -> rusqlite::Result<Pinner> {
    let kind: String = row.get("pinned_by_kind")?;
    let id = row.get::<_, Option<String>>("pinned_by_id")?.filter(|id| !id.is_empty());
    let name: Option<String> = row.get("pinned_by_name")?;
    Ok(match id {
        Some(agent_id) if kind == "agent" => Pinner::Agent { agent_id },
        id => Pinner::Person { sender: id.zip(name).map(|(id, name)| Sender { id, name }) },
    })
}

fn list(db: &Connection, args: &Args) -> Outcome<String> {
    let mut statement = db.prepare_cached(&query("pinnedThreadMessages.pinnedThreadMessages", &[]))?;
    let mut rows = statement.query(params![args.value(0).to_string(), args.number(1)?])?;
    let mut pins = Vec::new();
    while let Some(row) = rows.next()? {
        pins.push(object([
            ("threadId", json(&row.get::<_, String>("thread_id")?)?),
            ("message", decode_message(db, row.get("message_json")?)?),
            ("pinnedAt", json(&row.get::<_, String>("pinned_at")?)?),
            ("pinnedBy", json(&pinner(row)?)?),
        ])?);
    }
    Ok(array(&pins))
}

fn count(db: &Connection, thread_id: &str) -> Outcome<i64> {
    let sql = query("pinnedThreadMessages.pinnedThreadMessageCount", &[]);
    Ok(db.prepare_cached(&sql)?.query_row([thread_id], |row| row.get("pins"))?)
}

fn pinned_by(db: &Connection, thread_id: &str, message_id: &str) -> Outcome<Option<Pinner>> {
    let sql = query("pinnedThreadMessages.threadMessagePinner", &[]);
    Ok(db.prepare_cached(&sql)?.query_row([thread_id, message_id], pinner).optional()?)
}

fn pin(db: &Connection, args: &Args) -> Outcome<()> {
    let (kind, id, name) = match args.parse(3)? {
        Pinner::Agent { agent_id } => ("agent", Some(agent_id), None),
        Pinner::Person { sender: Some(Sender { id, name }) } => ("person", Some(id), Some(name)),
        Pinner::Person { sender: None } => ("person", None, None),
    };
    let sql = mutation("pinnedThreadMessages.insertPinnedThreadMessages", &[]);
    db.prepare_cached(&sql)?.execute(params![args.text(0)?, args.text(1)?, args.text(2)?, kind, id, name])?;
    Ok(())
}

fn unpin(db: &Connection, thread_id: &str, message_id: &str) -> Outcome<()> {
    let sql = mutation("pinnedThreadMessages.deletePinnedThreadMessages", &[]);
    db.prepare_cached(&sql)?.execute([thread_id, message_id])?;
    Ok(())
}

fn containing(db: &Connection, args: &Args) -> Outcome<String> {
    let mut statement = db.prepare_cached(&query("pinnedThreadMessages.threadMessagesContaining", &[]))?;
    let mut rows = statement.query(params![args.text(0)?, args.text(1)?, args.number(2)?])?;
    let mut messages = Vec::new();
    while let Some(row) = rows.next()? {
        messages.push(decode_message(db, row.get("message_json")?)?);
    }
    Ok(array(&messages))
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome<String> {
    match name {
        "pinnedThreadMessages" => list(db, args),
        "pinnedThreadMessageCount" => json(&count(db, args.text(0)?)?),
        "threadMessagePinner" => json(&pinned_by(db, args.text(0)?, args.text(1)?)?),
        "pinThreadMessage" => json(&pin(db, args)?),
        "unpinThreadMessage" => json(&unpin(db, args.text(0)?, args.text(1)?)?),
        "threadMessagesContaining" => containing(db, args),
        _ => Err(Failure::unknown(name)),
    }
}
