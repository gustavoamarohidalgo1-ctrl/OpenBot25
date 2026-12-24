use openbot_sql::{DEADLINE_MS, error_parts, install_deadline, open_read_only};
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, ffi};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::json;
use std::io::{self, BufRead, Write};
use std::os::raw::{c_char, c_int};
use std::time::Duration;

const CHECKED_BY_THE_CALLER: [&str; 2] = ["openbot_is_message_reaction", "openbot_is_ui_block"];

type EntryPoint =
    unsafe extern "C" fn(*mut ffi::sqlite3, *mut *mut c_char, *const ffi::sqlite3_api_routines) -> c_int;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    #[serde(default)]
    id: u64,
    database_path: String,
    operation: String,
    input: Box<RawValue>,
}

#[derive(Deserialize)]
struct Reply {
    value: Option<Box<RawValue>>,
    failure: Option<Refused>,
}

#[derive(Deserialize)]
struct Refused {
    message: Option<String>,
    key: Option<String>,
    reason: Option<String>,
}

#[derive(Serialize)]
struct Answer {
    id: u64,
    ok: bool,
    result: Box<RawValue>,
}

#[derive(Default)]
struct Reader {
    open: Option<(String, Connection)>,
}

fn attach_stores() -> c_int {
    let entry = openbot_stores::sqlite3_extension_init as *const ();
    unsafe { ffi::sqlite3_auto_extension(Some(std::mem::transmute::<*const (), EntryPoint>(entry))) }
}

fn open_unchecked(path: &str) -> Result<Connection, String> {
    let connection = open_read_only(path)?;
    for rule in CHECKED_BY_THE_CALLER {
        connection
            .create_scalar_function(rule, 1, FunctionFlags::SQLITE_UTF8, |_| Ok(1.0))
            .map_err(|error| error_parts(&error).0)?;
    }
    Ok(connection)
}

impl Reader {
    fn connection(&mut self, path: &str) -> Result<&Connection, String> {
        if self.open.as_ref().is_none_or(|(known, _)| known != path) {
            self.close();
            self.open = Some((path.to_string(), open_unchecked(path)?));
        }
        self.open.as_ref().map(|(_, connection)| connection).ok_or_else(|| "The database is closed.".to_string())
    }

    fn close(&mut self) {
        if let Some((_, connection)) = self.open.take() {
            let _ = connection.query_row("SELECT openbot_store_release()", [], |_| Ok(()));
        }
    }

    fn read(&mut self, request: &Request) -> Result<Box<RawValue>, String> {
        let connection = self.connection(&request.database_path)?;
        install_deadline(connection, Duration::from_millis(DEADLINE_MS));
        let text: String = connection
            .query_row("SELECT openbot_store(?, ?)", [&request.operation, request.input.get()], |row| row.get(0))
            .map_err(|error| error_parts(&error).0)?;
        let reply: Reply = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        match reply.failure {
            Some(failure) => Err(failure.message.or(failure.reason).or(failure.key).unwrap_or_default()),
            None => Ok(reply.value.unwrap_or_else(|| RawValue::NULL.to_owned())),
        }
    }

    fn answer(&mut self, line: &str) -> serde_json::Result<String> {
        let (id, result) = match serde_json::from_str::<Request>(line) {
            Ok(request) => (request.id, self.read(&request)),
            Err(error) => (0, Err(error.to_string())),
        };
        match result {
            Ok(result) => serde_json::to_string(&Answer { id, ok: true, result }),
            Err(message) => {
                Ok(json!({ "id": id, "ok": false, "message": message, "error": message }).to_string())
            }
        }
    }
}

fn one_line(json: &str) -> String {
    json.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}

fn main() {
    if attach_stores() != ffi::SQLITE_OK {
        std::process::exit(1);
    }
    let mut out = io::stdout().lock();
    if std::env::args().any(|argument| argument == "--serve") {
        let _ = writeln!(out, "{}", json!({ "kind": "ready" }));
        let _ = out.flush();
    }
    let mut reader = Reader::default();
    for line in io::stdin().lock().lines().map_while(Result::ok).filter(|line| !line.trim().is_empty()) {
        let _ = writeln!(out, "{}", one_line(&reader.answer(&line).unwrap_or_default()));
        let _ = out.flush();
    }
    reader.close();
}
