use crate::args::{Args, reply};
use crate::catalog::query;
use crate::conversation::writer::deletions::{record_history, record_message};
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;

fn message_ids(db: &Connection, name: &str, thread_id: &str) -> Outcome<Vec<String>> {
    let sql = query(&format!("deletedThreadMessages.{name}"), &[]);
    let ids = db
        .prepare_cached(&sql)?
        .query_map([thread_id], |row| row.get("message_id"))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

fn is_deleted(db: &Connection, thread_id: &str, message_id: &str) -> Outcome<bool> {
    let sql = query("deletedThreadMessages.isDeletedThreadMessage", &[]);
    Ok(db.prepare_cached(&sql)?.exists([thread_id, message_id])?)
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    let thread_id = args.text(0)?;
    match name {
        "deletedThreadMessageIds" | "threadMessageIds" => reply(message_ids(db, name, thread_id)?),
        "isDeletedThreadMessage" => reply(is_deleted(db, thread_id, args.text(1)?)?),
        "recordDeletedThreadMessage" => reply(record_message(db, thread_id, args.text(1)?, args.text(2)?)?),
        "recordDeletedThreadHistory" => reply(record_history(db, thread_id, args.text(1)?)?),
        _ => Err(Failure::unknown(name)),
    }
}
