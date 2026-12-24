use openbot_sql::{DEADLINE_MS, install_deadline, open_read_only, query_json};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::io::{self, BufRead, Write};
use std::time::Duration;

const PLACEMENT_PAGE_DEFAULT: i64 = 500;

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "databasePath")]
    database_path: String,
    operation: String,
    #[serde(rename = "agentId")]
    agent_id: Option<String>,
    #[serde(rename = "afterId")]
    after_id: Option<String>,
    limit: Option<i64>,
}

fn required_text(row: &Value, column: &str) -> Result<String, String> {
    row.get(column)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("Invalid SQLite column {column}."))
}

fn required_number(row: &Value, column: &str) -> Result<Value, String> {
    match row.get(column) {
        Some(value @ Value::Number(_)) => Ok(value.clone()),
        _ => Err(format!("Invalid SQLite column {column}.")),
    }
}

fn thread_sizes(connection: &Connection, threads: &[Value]) -> Result<Vec<Value>, String> {
    let mut sizes = Vec::with_capacity(threads.len());
    for thread in threads {
        let thread_id = required_text(thread, "thread_id")?;
        let rows = query_json(
            connection,
            "SELECT COUNT(*) AS message_count, COALESCE(SUM(length(CAST(message_json AS BLOB))), 0) AS bytes FROM projection_thread_messages WHERE thread_id = ?",
            &[Value::String(thread_id.clone())],
        )?;
        let mut size = Map::new();
        size.insert("thread_id".to_string(), Value::String(thread_id));
        match rows.first() {
            Some(row) => {
                size.insert(
                    "message_count".to_string(),
                    required_number(row, "message_count")?,
                );
                size.insert("bytes".to_string(), required_number(row, "bytes")?);
            }
            None => {
                size.insert("message_count".to_string(), Value::from(0));
                size.insert("bytes".to_string(), Value::from(0));
            }
        }
        sizes.push(Value::Object(size));
    }
    Ok(sizes)
}

fn read_threads(connection: &Connection, request: &Request) -> Result<Value, String> {
    let threads = match &request.agent_id {
        Some(agent_id) => query_json(
            connection,
            "SELECT thread_id, agent_id, title FROM projection_threads WHERE thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts) AND agent_id = ? ORDER BY thread_id",
            &[Value::String(agent_id.clone())],
        )?,
        None => query_json(
            connection,
            "SELECT thread_id, agent_id, title FROM projection_threads WHERE thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts) ORDER BY thread_id",
            &[],
        )?,
    };
    let sizes = thread_sizes(connection, &threads)?;
    let mut result = Map::new();
    result.insert("threads".to_string(), Value::Array(threads));
    result.insert("sizes".to_string(), Value::Array(sizes));
    Ok(Value::Object(result))
}

fn read_placement_page(connection: &Connection, request: &Request) -> Result<Value, String> {
    let after_id = request.after_id.clone().unwrap_or_default();
    let limit = request.limit.unwrap_or(PLACEMENT_PAGE_DEFAULT);
    if limit <= 0 {
        return Err("Invalid storage placement limit.".to_string());
    }
    let rows = query_json(
        connection,
        "SELECT attachment_id, owner_id, created_at FROM projection_attachments WHERE owner_kind = 'thread-message' AND attachment_id > ? ORDER BY attachment_id LIMIT ?",
        &[Value::String(after_id), Value::from(limit)],
    )?;
    let mut result = Map::new();
    result.insert("rows".to_string(), Value::Array(rows));
    Ok(Value::Object(result))
}

fn run(request: Request) -> Result<Value, String> {
    let connection = open_read_only(&request.database_path)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    match request.operation.as_str() {
        "threads" => read_threads(&connection, &request),
        "placementPage" => read_placement_page(&connection, &request),
        _ => Err("Unknown storage usage operation.".to_string()),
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
