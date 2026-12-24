#[path = "../../openbot-provider-sessions/src/engine.rs"]
mod sessions;
#[path = "../../openbot-conversation-writer/src/engine.rs"]
pub mod writer;

use crate::args::Args;
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static WRITERS: RefCell<HashMap<usize, writer::WriterState>> = RefCell::new(HashMap::new());
}

pub fn write(connection: &mut Connection, request: &Value) -> Outcome {
    let key = connection.handle() as usize;
    let mut state = WRITERS.with_borrow_mut(|writers| writers.remove(&key)).unwrap_or_default();
    let reply = writer::handle_line(connection, &mut state, &request.to_string());
    WRITERS.with_borrow_mut(|writers| writers.insert(key, state));
    match reply.get("kind").and_then(Value::as_str) {
        Some("failed") => {
            Err(Failure::message(reply.get("message").and_then(Value::as_str).unwrap_or("The write failed.")))
        }
        _ => Ok(reply),
    }
}

pub fn refresh_thread_order(db: &Connection, thread_id: &str) -> Outcome<usize> {
    Ok(db.execute(&writer::refresh_order_sql(""), [thread_id, thread_id])?)
}

pub fn session(db: &mut Connection, operation: &str, fields: &Value) -> Outcome {
    let mut request = fields.clone();
    request["databasePath"] = Value::from("");
    request["operation"] = Value::from(operation);
    Ok(sessions::run(db, &serde_json::from_value(request)?)?)
}

pub fn pending_hosted_event(event: &Value) -> Outcome {
    Ok(serde_json::from_str(&sessions::pending_terminal_event(Some(event)))?)
}

pub fn active_hosted_event(event: &Value) -> Outcome {
    Ok(serde_json::from_str(&sessions::active_conversation_event(Some(event)))?)
}

pub fn delete_message(db: &Connection, thread_id: &str, message_id: &str, deleted_at: &str) -> Outcome<()> {
    Ok(writer::record_deleted_thread_message(db, thread_id, message_id, deleted_at)?)
}

pub fn delete_messages(db: &Connection, thread_id: &str, deleted_at: &str) -> Outcome<()> {
    Ok(writer::record_deleted_thread_history(db, thread_id, deleted_at)?)
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "write" => write(db, args.value(0)),
        "session" => Ok(sessions::run(db, &args.parse(0)?)?),
        _ => Err(Failure::unknown(name)),
    }
}
