#[path = "../../openbot-stores/src/catalog.rs"]
mod catalog;
#[path = "../../openbot-stores/src/clock.rs"]
#[allow(dead_code, reason = "The stores use the other functions")]
mod clock;
#[path = "engine.rs"]
mod engine;
#[path = "../../openbot-stores/src/failure.rs"]
#[allow(dead_code, reason = "The stores use the other failures")]
mod failure;
#[path = "../../openbot-stores/src/js_json.rs"]
#[allow(dead_code, reason = "The stores use the other functions")]
mod js_json;
#[path = "../../openbot-backend-bridge/src/js_text.rs"]
#[allow(dead_code, reason = "The stores use the other functions")]
mod js_text;
#[path = "../../openbot-stores/src/lone_surrogates.rs"]
#[allow(dead_code, reason = "The stores use the other functions")]
mod lone_surrogates;
#[path = "../../openbot-stores/src/orchestration.rs"]
#[allow(dead_code, reason = "The stores use the other functions")]
mod orchestration;

use engine::{Command, WriterState};
use failure::{Failure, Outcome};
use openbot_sql::{DEADLINE_MS, error_parts, install_deadline};
use openbot_conversation_queries::current_conversation_message;
use rusqlite::functions::{Context, FunctionFlags};
use rusqlite::{Connection, TransactionBehavior};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Duration;

const KEPT_STATEMENTS: usize = 256;

#[derive(Deserialize)]
struct RequestId {
    id: u64,
}

#[derive(Deserialize)]
struct Request {
    id: u64,
    command: Command,
}

fn current_messages(context: &Context) -> rusqlite::Result<String> {
    let stored: Vec<Value> = js_json::parse(&context.get::<String>(0)?).unwrap_or_default();
    let current: Vec<Option<Value>> = stored.iter().map(current_conversation_message).collect();
    let current = js_json::text(&current).map_err(|error| rusqlite::Error::UserFunctionError(error.into()))?;
    Ok(current.into_string())
}

fn open_writable(path: &str) -> Result<Connection, String> {
    let mut connection = Connection::open(path).map_err(|error| error_parts(&error).0)?;
    connection
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -65536;
             PRAGMA wal_autocheckpoint = 2000;",
        )
        .map_err(|error| error_parts(&error).0)?;
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY;
    connection
        .create_scalar_function("openbot_current_messages", 1, flags, current_messages)
        .map_err(|error| error_parts(&error).0)?;
    connection.set_transaction_behavior(TransactionBehavior::Immediate);
    connection.set_prepared_statement_cache_capacity(KEPT_STATEMENTS);
    Ok(connection)
}

fn failure_message(failure: &Failure) -> Value {
    match failure.to_value()["message"].take() {
        Value::Null => json!("The conversation writer failed."),
        message => message,
    }
}

fn handle_line(connection: &mut Connection, state: &mut WriterState, line: &str) -> Value {
    let (id, outcome): (u64, Outcome) = match js_json::parse::<Request>(line) {
        Ok(request) => (request.id, engine::run(connection, state, request.command)),
        Err(error) => (js_json::parse::<RequestId>(line).map_or(0, |request| request.id), Err(error.into())),
    };
    match outcome {
        Ok(result) => json!({ "id": id, "result": result }),
        Err(failure) => json!({ "id": id, "error": failure_message(&failure) }),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(database_path) = args.get(1) else {
        eprintln!("usage: openbot-conversation-writer <database-path>");
        std::process::exit(2);
    };
    let mut connection = match open_writable(database_path) {
        Ok(connection) => connection,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(1);
        }
    };
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    let mut state = WriterState::default();
    let stdin = io::stdin();
    let mut out = io::stdout();
    let _ = writeln!(out, "{{\"kind\":\"ready\"}}");
    let _ = out.flush();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
        let answer = handle_line(&mut connection, &mut state, &line);
        let _ = writeln!(out, "{}", js_json::with_halves(answer.to_string()));
        let _ = out.flush();
    }
}
