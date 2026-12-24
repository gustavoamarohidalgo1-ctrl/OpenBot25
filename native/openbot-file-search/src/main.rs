use openbot_sql::{DEADLINE_MS, install_deadline, open_read_only, query_json};
use rusqlite::functions::FunctionFlags;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::io::{self, BufRead, Write};
use std::time::Duration;

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "databasePath")]
    database_path: String,
    sql: String,
    parameters: Vec<Value>,
}

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'..='\u{000d}'
            | '\u{0020}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn collapse_whitespace(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_space = false;
    for character in value.chars() {
        if is_js_space(character) {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(character);
            in_space = false;
        }
    }
    out
}

fn register_text_functions(connection: &Connection) -> Result<(), String> {
    connection
        .create_scalar_function(
            "openbot_collapse_whitespace",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                let value: Option<String> = context.get(0)?;
                Ok(value.map(|text| collapse_whitespace(&text)))
            },
        )
        .map_err(|error| error.to_string())?;
    connection
        .create_scalar_function(
            "openbot_lowercase",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                let value: Option<String> = context.get(0)?;
                Ok(value.map(|text| text.to_lowercase()))
            },
        )
        .map_err(|error| error.to_string())
}

fn run(request: Request) -> Result<Value, String> {
    if request.sql.trim().is_empty() {
        return Err("Invalid file search query.".to_string());
    }
    let connection = open_read_only(&request.database_path)?;
    register_text_functions(&connection)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    let rows = query_json(&connection, &request.sql, &request.parameters)?;
    let mut result = Map::new();
    result.insert("rows".to_string(), Value::Array(rows));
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
