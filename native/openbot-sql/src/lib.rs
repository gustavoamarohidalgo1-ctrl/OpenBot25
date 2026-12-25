#[path = "../../openbot-stores/src/js_json.rs"]
#[allow(unused_macros, unused_imports, reason = "The stores use the macro")]
pub mod js_json;
#[path = "../../openbot-backend-bridge/src/js_text.rs"]
pub mod js_text;
#[path = "../../openbot-stores/src/lone_surrogates.rs"]
pub mod lone_surrogates;
mod rows;

pub use rows::{cell, error_parts, query_json, quote, sql_value};

use rusqlite::{Connection, OpenFlags};
use std::time::{Duration, Instant};

pub const BUSY_TIMEOUT_MS: u64 = 5_000;
pub const CACHE_SIZE_KIB: i64 = 65_536;
pub const DEADLINE_MS: u64 = 15_000;
const PROGRESS_OPS: i32 = 10_000;

pub fn connect_read_only(path: &str) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
    connection.execute_batch(&format!("PRAGMA cache_size = -{CACHE_SIZE_KIB}"))?;
    Ok(connection)
}

pub fn open_read_only(path: &str) -> Result<Connection, String> {
    connect_read_only(path).map_err(|error| error_parts(&error).0)
}

pub fn install_deadline(connection: &Connection, deadline: Duration) {
    let started = Instant::now();
    connection.progress_handler(PROGRESS_OPS, Some(move || started.elapsed() >= deadline));
}
