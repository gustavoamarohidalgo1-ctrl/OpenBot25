mod args;
mod catalog;
mod clock;
mod failure;
mod instances;
#[path = "../../openbot-backend-bridge/src/js_text.rs"]
mod js_text;
#[path = "../../openbot-sql/src/rows.rs"]
mod rows;
mod limits;
mod text_functions;

mod agent_data;
mod agents;
mod channels;
mod conversation;
mod history;
mod mailbox;
mod memories;
mod reading;
mod routines;
mod user_files;
mod waits;

extern crate self as openbot_sql;

pub(crate) use rows::{error_parts, sql_value};

use args::Args;
use failure::{Failure, Outcome};
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, ffi, keep_statements, release_statements, take_commits};
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn split(operation: &str) -> (&str, &str) {
    operation.split_once('.').unwrap_or((operation, ""))
}

fn run_with_database(db: &mut Connection, operation: &str, args: &Args) -> Outcome {
    let (group, name) = split(operation);
    match group {
        "agentData" => agent_data::run(db, name, args),
        "agents" => agents::run(db, name, args),
        "channels" => channels::run(db, name, args),
        "conversation" => conversation::run(db, name, args),
        "history" => history::run(db, name, args),
        "mailbox" => mailbox::run(db, name, args),
        "memories" => memories::run(db, name, args),
        "reading" => reading::run(db, name, args),
        "routines" => routines::run(db, name, args),
        "userFiles" => user_files::run(db, name, args),
        "waits" => waits::run(db, name, args),
        _ => Err(Failure::unknown(operation)),
    }
}

fn run_with_files(operation: &str, args: &Args) -> Outcome {
    let (group, name) = split(operation);
    match group {
        "agentData" => agent_data::run_files(name, args),
        "agents" => agents::run_files(name, args),
        "channels" => channels::run_files(name, args),
        "history" => history::run_files(name, args),
        "mailbox" => mailbox::run_files(name, args),
        "memories" => memories::run_files(name, args),
        "reading" => reading::run_files(name, args),
        "routines" => routines::run_files(name, args),
        "userFiles" => user_files::run_files(name, args),
        "limits" => Ok(limits::all()),
        _ => Err(Failure::unknown(operation)),
    }
}

fn reply(outcome: Outcome, commits: &[f64]) -> String {
    let mut answer = match outcome {
        Ok(value) => json!({ "value": value }),
        Err(failure) => json!({ "failure": failure.to_value() }),
    };
    if !commits.is_empty() {
        answer["commits"] = json!(commits);
    }
    answer.to_string()
}

fn attach(database: ffi::Database) -> rusqlite::Result<()> {
    keep_statements(database);
    let connection = unsafe { Connection::from_host(database) };
    text_functions::register(&connection)?;
    let handle = database as usize;
    connection.create_scalar_function(
        "openbot_store",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY,
        move |context| {
            let operation: String = context.get(0)?;
            let input: String = context.get(1)?;
            let mut connection = unsafe { Connection::from_host(handle as ffi::Database) };
            let outcome = serde_json::from_str(&input)
                .map_err(Failure::from)
                .and_then(|input| run_with_database(&mut connection, &operation, &Args::new(input)));
            Ok(reply(outcome, &take_commits()))
        },
    )?;
    connection.create_scalar_function(
        "openbot_store_release",
        0,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY,
        move |_| {
            release_statements(handle as ffi::Database);
            Ok(rusqlite::types::Value::Null)
        },
    )
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn sqlite3_extension_init(
    database: *mut c_void,
    _message: *mut *mut c_char,
    routines: *const *const c_void,
) -> c_int {
    ffi::install(routines);
    match catch_unwind(AssertUnwindSafe(|| attach(database))) {
        Ok(Ok(())) => ffi::SQLITE_OK,
        _ => ffi::SQLITE_ERROR,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_stores_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_stores_call_v1(operation: *const c_char, input: *const c_char) -> *mut c_char {
    if operation.is_null() || input.is_null() {
        return std::ptr::null_mut();
    }
    let answer = catch_unwind(|| {
        let operation = unsafe { CStr::from_ptr(operation) }.to_string_lossy();
        let input = unsafe { CStr::from_ptr(input) }.to_string_lossy();
        let outcome = serde_json::from_str(&input)
            .map_err(Failure::from)
            .and_then(|input| run_with_files(&operation, &Args::new(input)));
        reply(outcome, &[])
    })
    .unwrap_or_else(|_| reply(Err(Failure::Message("The file operation stopped.".to_string())), &[]));
    CString::new(answer).map_or(std::ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_stores_release_v1(answer: *mut c_void) {
    if !answer.is_null() {
        drop(unsafe { CString::from_raw(answer.cast()) });
    }
}
