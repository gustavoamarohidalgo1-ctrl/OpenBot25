#[path = "engine.rs"]
mod engine;

use engine::Request;
use openbot_sql::{DEADLINE_MS, error_parts, install_deadline};
use rusqlite::Connection;
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::time::Duration;

fn open_writable(path: &str) -> Result<Connection, String> {
    let connection = Connection::open(path).map_err(|error| error_parts(&error).0)?;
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
    Ok(connection)
}

fn run(request: Request) -> Result<Value, String> {
    let mut connection = open_writable(&request.database_path)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    engine::run(&mut connection, &request)
}

fn main() {
    let stdin = io::stdin();
    let line = stdin.lock().lines().next();
    let Some(Ok(line)) = line else {
        return;
    };
    let answer = match serde_json::from_str::<Request>(&line) {
        Ok(request) => match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }),
            Err(message) => serde_json::json!({ "ok": false, "message": message }),
        },
        Err(error) => serde_json::json!({ "ok": false, "message": error.to_string() }),
    };
    let mut out = io::stdout();
    let _ = writeln!(out, "{answer}");
    let _ = out.flush();
}
