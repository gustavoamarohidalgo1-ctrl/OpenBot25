use openbot_sql::{DEADLINE_MS, install_deadline, open_read_only, query_json};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::io::{self, BufRead, Write};
use std::time::Duration;

const MAX_STEPS: usize = 8;

#[derive(Deserialize)]
struct Step {
    sql: String,
    params: Vec<Value>,
}

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "databasePath")]
    database_path: String,
    steps: Vec<Step>,
}

fn run(request: Request) -> Result<Value, String> {
    if request.steps.is_empty() || request.steps.len() > MAX_STEPS {
        return Err("Invalid history read steps.".to_string());
    }
    if request.steps.iter().any(|step| step.sql.trim().is_empty()) {
        return Err("Invalid history read steps.".to_string());
    }
    let connection = open_read_only(&request.database_path)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    let mut results = Vec::with_capacity(request.steps.len());
    for step in &request.steps {
        results.push(Value::Array(query_json(&connection, &step.sql, &step.params)?));
    }
    let mut result = Map::new();
    result.insert("steps".to_string(), Value::Array(results));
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
