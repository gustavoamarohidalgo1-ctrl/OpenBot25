use openbot_sql::{DEADLINE_MS, install_deadline, open_read_only, query_json};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::io::{self, BufRead, Write};
use std::time::Duration;

const TABLES: [(&str, &str); 3] = [
    ("records", "agent_usage_records"),
    ("activity", "agent_usage_activity"),
    ("skills", "agent_usage_skill_loads"),
];

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "databasePath")]
    database_path: String,
    #[serde(rename = "rangeStart")]
    range_start: String,
    #[serde(rename = "rangeEnd")]
    range_end: String,
    #[serde(rename = "agentId")]
    agent_id: Option<String>,
}

fn read_table(connection: &Connection, table: &str, request: &Request) -> Result<Value, String> {
    let sql = match &request.agent_id {
        Some(_) => format!("SELECT * FROM {table} WHERE agent_id = ? AND occurred_at >= ? AND occurred_at < ?"),
        None => format!("SELECT * FROM {table} WHERE occurred_at >= ? AND occurred_at < ?"),
    };
    let parameters: Vec<Value> = match &request.agent_id {
        Some(agent_id) => vec![
            Value::String(agent_id.clone()),
            Value::String(request.range_start.clone()),
            Value::String(request.range_end.clone()),
        ],
        None => vec![
            Value::String(request.range_start.clone()),
            Value::String(request.range_end.clone()),
        ],
    };
    Ok(Value::Array(query_json(connection, &sql, &parameters)?))
}

fn run(request: Request) -> Result<Value, String> {
    let connection = open_read_only(&request.database_path)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    let versions = query_json(
        &connection,
        "SELECT applied_at FROM schema_migrations WHERE version = 15",
        &[],
    )?;
    let Some(row) = versions.first() else {
        return Err("Analytics schema is unavailable.".to_string());
    };
    let Some(collection_started_at) = row.get("applied_at").and_then(Value::as_str) else {
        return Err("Analytics schema is unavailable.".to_string());
    };
    let mut result = Map::new();
    result.insert(
        "collectionStartedAt".to_string(),
        Value::String(collection_started_at.to_string()),
    );
    for (key, table) in TABLES {
        result.insert(key.to_string(), read_table(&connection, table, &request)?);
    }
    Ok(Value::Object(result))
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
