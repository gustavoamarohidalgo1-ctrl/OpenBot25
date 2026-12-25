mod args;
mod catalog;
mod clock;
mod failure;
mod instances;
mod js_json;
#[path = "../../openbot-backend-bridge/src/js_text.rs"]
#[allow(dead_code, reason = "The bridge uses the other functions")]
mod js_text;
#[path = "../../openbot-sql/src/rows.rs"]
#[allow(dead_code, reason = "The SQL programs use the other functions")]
mod rows;
mod limits;
mod lone_surrogates;
mod text_functions;

mod agent_data;
mod agent_files;
mod agent_profiles;
mod agent_threads;
mod agents;
mod channel_rules;
mod channels;
mod conversation;
mod history;
mod mailbox;
mod memories;
mod memory_search;
mod orchestration;
mod reading;
mod routines;
mod tasks;
mod user_files;
mod waits;

extern crate self as openbot_sql;

pub(crate) use rows::{error_parts, query_json, sql_value};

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

fn run_with_database(db: &mut Connection, operation: &str, args: &Args) -> Outcome<String> {
    let (group, name) = split(operation);
    let value = match group {
        "agentData" => agent_data::run(db, name, args),
        "agentThreads" => agent_threads::run(db, name, args),
        "agents" => agents::run(db, name, args),
        "channels" => return channels::run(db, name, args),
        "conversation" => conversation::run(db, name, args),
        "history" => history::run(db, name, args),
        "mailbox" => mailbox::run(db, name, args),
        "memories" => memories::run(db, name, args),
        "reading" => return reading::run(db, name, args),
        "routines" => routines::run(db, name, args),
        "userFiles" => user_files::run(db, name, args),
        "waits" => waits::run(db, name, args),
        _ => Err(Failure::unknown(operation)),
    };
    value.map(|value| value.to_string())
}

fn run_with_files(operation: &str, args: &Args) -> Outcome {
    let (group, name) = split(operation);
    match group {
        "agentData" => agent_data::run_files(name, args),
        "agentThreads" => agent_threads::run_files(name, args),
        "agents" => agents::run_files(name, args),
        "channels" => channels::run_files(name, args),
        "history" => history::run_files(name, args),
        "mailbox" => mailbox::run_files(name, args),
        "reading" => reading::run_files(name, args),
        "routines" => routines::run_files(name, args),
        "userFiles" => user_files::run_files(name, args),
        "tasks" => tasks::run_files(name, args),
        "limits" => Ok(limits::all()),
        _ => Err(Failure::unknown(operation)),
    }
}

fn read_input(operation: &str, input: &str) -> Outcome<Args> {
    js_json::forget_marks();
    match split(operation) {
        ("conversation", _) | ("mailbox", "persistWithConversation") => Args::exact(input),
        _ => Args::read(input),
    }
}

fn answer(outcome: Outcome) -> Value {
    match outcome {
        Ok(value) => json!({ "value": value }),
        Err(failure) => json!({ "failure": failure.to_value() }),
    }
}

fn stopped() -> Failure {
    Failure::message("The file operation stopped.")
}

fn reply(outcome: Outcome<String>, commits: &[f64]) -> String {
    let (key, content) = match outcome {
        Ok(value) => ("value", value),
        Err(failure) => ("failure", failure.to_value().to_string()),
    };
    let commits = if commits.is_empty() { String::new() } else { format!(r#","commits":{}"#, json!(commits)) };
    js_json::with_halves(format!(r#"{{"{key}":{content}{commits}}}"#))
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
            let outcome = read_input(&operation, &input)
                .and_then(|args| run_with_database(&mut connection, &operation, &args));
            Ok(reply(outcome, &take_commits()))
        },
    )?;
    connection.create_scalar_function(
        "openbot_store_release",
        0,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY,
        move |_| {
            release_statements(handle as ffi::Database);
            channels::connection_released();
            reading::forget(handle);
            conversation::connection_released(handle);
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
        let outcome = Args::read(&input)
            .and_then(|args| run_with_files(&operation, &args))
            .map(|value| value.to_string());
        reply(outcome, &[])
    })
    .unwrap_or_else(|_| reply(Err(stopped()), &[]));
    CString::new(answer).map_or(std::ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_stores_release_v1(answer: *mut c_void) {
    if !answer.is_null() {
        drop(unsafe { CString::from_raw(answer.cast()) });
    }
}
