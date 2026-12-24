mod agent_history;
mod contracts;
mod conversation;
mod dates;
mod deletions;
mod hosted_sites;
mod json;
mod memo;
mod message;
mod message_rules;
mod order;
mod pins;
mod pricing;
mod reads;
mod search;
mod sorting;
mod storage;
mod summaries;
mod usage;
mod usage_report;

pub use memo::forget;

use crate::args::Args;
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;

fn unavailable() -> Failure {
    Failure::message("Native operation is unavailable.")
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome<String> {
    let (part, operation) = name.split_once('.').unwrap_or((name, ""));
    match part {
        "conversation" => conversation::run(db, operation, args),
        "deletions" => json::json(&deletions::run(db, operation, args)?),
        "history" => agent_history::run(db, operation, args),
        "hostedSites" => json::json(&hosted_sites::run(db, operation, args)?),
        "pins" => pins::run(db, operation, args),
        "reads" => json::json(&reads::run(db, operation, args)?),
        "search" => search::run(db, operation, args),
        "storage" => json::json(&storage::run(db, operation, args)?),
        "summaries" => json::json(&summaries::run(db, operation, args)?),
        "usage" => json::json(&usage::run(db, operation, args)?),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run_files(name: &str, _args: &Args) -> Outcome {
    Err(Failure::unknown(name))
}
