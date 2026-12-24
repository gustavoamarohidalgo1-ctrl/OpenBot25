#[path = "../../openbot-provider-sessions/src/engine.rs"]
mod sessions;
#[path = "../../openbot-conversation-writer/src/engine.rs"]
mod writer;

use crate::args::Args;
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static WRITERS: RefCell<HashMap<usize, writer::WriterState>> = RefCell::new(HashMap::new());
}

fn write(connection: &mut Connection, request: &Value) -> Outcome {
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

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "write" => write(db, args.value(0)),
        "session" => Ok(sessions::run(db, &args.parse(0)?)?),
        _ => Err(Failure::unknown(name)),
    }
}
