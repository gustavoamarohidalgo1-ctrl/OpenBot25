mod file_deletions;
mod provider_sessions;
mod replay;
mod roster;
#[path = "../../openbot-provider-sessions/src/engine.rs"]
#[allow(dead_code, reason = "The session program uses the other fields")]
mod sessions;
#[path = "../../openbot-conversation-writer/src/engine.rs"]
pub mod writer;

use crate::args::{Args, reply};
use crate::failure::Outcome;
use rusqlite::Connection;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static WRITERS: RefCell<HashMap<usize, writer::WriterState>> = RefCell::new(HashMap::new());
}

pub fn connection_released(handle: usize) {
    WRITERS.with_borrow_mut(|writers| writers.remove(&handle));
}

pub fn write(db: &mut Connection, command: writer::Command) -> Outcome {
    let key = db.handle() as usize;
    let mut state = WRITERS.with_borrow_mut(|writers| writers.remove(&key)).unwrap_or_default();
    let reply = writer::run(db, &mut state, command);
    WRITERS.with_borrow_mut(|writers| writers.insert(key, state));
    reply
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

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "write" => write(db, args.parse(0)?),
        "session" => Ok(sessions::run(db, &args.parse(0)?)?),
        "rebuildThread" => reply(replay::rebuild_thread(db, args.text(0)?, &args.texts(1)?)?),
        "listAgents" | "unclaimedThreads" | "latestRosterAgents" | "hardDeleteAgent" => roster::run(db, name, args),
        "keepNewMessagesAfterStored" => {
            let mut messages: Vec<Value> = args.parse(1)?;
            reply(writer::order::keep_new_after_stored(db, args.text(0)?, &mut messages)?)
        }
        "pendingFileDeletions" | "completeFileDeletion" | "failFileDeletion" => file_deletions::run(db, name, args),
        _ => provider_sessions::run(db, name, args),
    }
}
