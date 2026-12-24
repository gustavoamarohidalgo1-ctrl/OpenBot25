#[path = "engine.rs"]
mod engine;

use engine::{WriterState, handle_line};
use openbot_sql::{DEADLINE_MS, error_parts, install_deadline};
use rusqlite::Connection;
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
        let _ = writeln!(out, "{answer}");
        let _ = out.flush();
    }
}
