use crate::args::Args;
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;

pub fn run(_db: &mut Connection, name: &str, _args: &Args) -> Outcome {
    Err(Failure::unknown(name))
}

pub fn run_files(name: &str, _args: &Args) -> Outcome {
    Err(Failure::unknown(name))
}
