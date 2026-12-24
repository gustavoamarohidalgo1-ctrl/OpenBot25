use openbot_provider_history_store::page;
use openbot_sql::{DEADLINE_MS, install_deadline, open_read_only, query_json};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::io::{self, BufRead, Write};
use std::time::Duration;

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "databasePath")]
    database_path: String,
    operation: String,
    project: Option<bool>,
    #[serde(rename = "sessionId")]
    session_id: String,
    #[serde(rename = "turnId")]
    turn_id: Option<String>,
    after: Option<bool>,
    #[serde(rename = "afterStartedAt")]
    after_started_at: Option<i64>,
    #[serde(rename = "afterTurnId")]
    after_turn_id: Option<String>,
    #[serde(rename = "afterIndex")]
    after_index: Option<i64>,
    #[serde(rename = "pendingOnly")]
    pending_only: Option<bool>,
    limit: Option<i64>,
}

fn read_limit(request: &Request) -> Result<i64, String> {
    let limit = request.limit.unwrap_or(50);
    if limit <= 0 {
        return Err("Invalid provider history read limit.".to_string());
    }
    Ok(limit)
}

fn read_turns(connection: &Connection, request: &Request) -> Result<Value, String> {
    let limit = read_limit(request)?;
    let mut parameters = vec![Value::String(request.session_id.clone())];
    let predicate = if request.after.unwrap_or(false) {
        let after_turn_id = request
            .after_turn_id
            .clone()
            .ok_or_else(|| "Invalid provider history read cursor.".to_string())?;
        match request.after_started_at {
            None => {
                parameters.push(Value::String(after_turn_id));
                " AND turn_started_at IS NULL AND turn_id < ?"
            }
            Some(started_at) => {
                parameters.push(Value::from(started_at));
                parameters.push(Value::from(started_at));
                parameters.push(Value::String(after_turn_id));
                " AND (turn_started_at IS NULL OR turn_started_at < ? OR (turn_started_at = ? AND turn_id < ?))"
            }
        }
    } else {
        ""
    };
    parameters.push(Value::from(limit));
    let sql = format!(
        "SELECT session_id, turn_id, turn_status, turn_started_at, complete, imported, updated_at FROM provider_history_turns WHERE session_id = ?{predicate} ORDER BY CASE WHEN turn_started_at IS NULL THEN 1 ELSE 0 END, turn_started_at DESC, turn_id DESC LIMIT ?"
    );
    let rows = query_json(connection, &sql, &parameters)?;
    if request.project == Some(true) {
        return page::turns(&rows, Some(limit as f64))
            .map_err(|_| "Native operation is unavailable.".to_string());
    }
    let mut result = Map::new();
    result.insert("rows".to_string(), Value::Array(rows));
    Ok(Value::Object(result))
}

fn read_items(connection: &Connection, request: &Request) -> Result<Value, String> {
    let limit = read_limit(request)?;
    let turn_id = request
        .turn_id
        .clone()
        .ok_or_else(|| "Invalid provider history read turn.".to_string())?;
    let after_index = request.after_index.unwrap_or(-1);
    let pending_filter = if request.pending_only.unwrap_or(false) {
        " AND imported = 0"
    } else {
        ""
    };
    let sql = format!(
        "SELECT session_id, turn_id, item_key, item_index, item_json, imported, updated_at FROM provider_history_staging WHERE session_id = ? AND turn_id = ? AND item_index > ?{pending_filter} ORDER BY turn_id, item_index, item_key LIMIT ?"
    );
    let rows = query_json(
        connection,
        &sql,
        &[
            Value::String(request.session_id.clone()),
            Value::String(turn_id),
            Value::from(after_index),
            Value::from(limit),
        ],
    )?;
    if request.project == Some(true) {
        return page::items(&rows).map_err(|_| "Native operation is unavailable.".to_string());
    }
    let mut result = Map::new();
    result.insert("rows".to_string(), Value::Array(rows));
    Ok(Value::Object(result))
}

fn run(request: Request) -> Result<Value, String> {
    let connection = open_read_only(&request.database_path)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    match request.operation.as_str() {
        "turns" => read_turns(&connection, &request),
        "items" => read_items(&connection, &request),
        _ => Err("Unknown provider history read operation.".to_string()),
    }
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
