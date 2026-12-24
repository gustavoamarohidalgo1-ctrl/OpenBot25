mod read;

use openbot_sql::{DEADLINE_MS, install_deadline, open_read_only};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    database_path: String,
    #[serde(flatten)]
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase")]
enum Operation {
    #[serde(rename_all = "camelCase")]
    Turns { session_id: String, page: read::TurnPage },
    Items { query: read::ItemPage },
}

fn run(line: &str) -> Result<Value, String> {
    let request: Request = serde_json::from_str(line).map_err(|error| error.to_string())?;
    let connection = open_read_only(&request.database_path)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    match request.operation {
        Operation::Turns { session_id, page } => read::turns(&connection, &session_id, &page),
        Operation::Items { query } => read::items(&connection, &query),
    }
}

fn main() {
    let Some(Ok(line)) = io::stdin().lock().lines().next() else {
        return;
    };
    let answer = match run(&line) {
        Ok(result) => json!({ "ok": true, "result": result }),
        Err(message) => json!({ "ok": false, "message": message }),
    };
    let mut out = io::stdout();
    let _ = writeln!(out, "{answer}");
    let _ = out.flush();
}
