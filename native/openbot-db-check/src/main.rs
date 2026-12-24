use openbot_sql::{DEADLINE_MS, connect_read_only, error_parts, install_deadline, quote};
use std::env;
use std::process::ExitCode;
use std::time::Duration;

const CHECK_ROWS: i32 = 20;
const USAGE_EXIT: u8 = 2;

fn main() -> ExitCode {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: openbot-db-check <database>");
        return ExitCode::from(USAGE_EXIT);
    };
    match check(&path) {
        Ok(problems) => {
            let rows: Vec<String> = problems.iter().map(|problem| quote(problem)).collect();
            println!("{{\"problems\":[{}]}}", rows.join(","));
        }
        Err((message, code)) => {
            println!("{{\"failure\":{},\"code\":{}}}", quote(&message), code);
        }
    }
    ExitCode::SUCCESS
}

fn failure(error: rusqlite::Error) -> (String, i32) {
    let (message, code) = error_parts(&error);
    (message, code.unwrap_or(0))
}

fn check(path: &str) -> Result<Vec<String>, (String, i32)> {
    let connection = connect_read_only(path).map_err(failure)?;
    install_deadline(&connection, Duration::from_millis(DEADLINE_MS));
    let mut statement = connection
        .prepare(&format!("PRAGMA quick_check({CHECK_ROWS})"))
        .map_err(failure)?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(failure)?;
    let mut problems = Vec::new();
    for row in rows {
        problems.push(row.map_err(failure)?);
    }
    Ok(problems)
}
