use crate::args::Args;
use crate::failure::{Failure, Outcome};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

const WAIT: Duration = Duration::from_millis(100);
const WORKERS: usize = 32;

struct Task {
    owner: String,
    id: i64,
    operation: String,
    input: Value,
}

struct Board {
    waiting: VecDeque<Task>,
    finished: Vec<(String, Value)>,
    workers: usize,
}

static BOARD: Mutex<Board> = Mutex::new(Board { waiting: VecDeque::new(), finished: Vec::new(), workers: 0 });
static FINISHED: Condvar = Condvar::new();

fn board() -> MutexGuard<'static, Board> {
    BOARD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn next_task() -> Option<Task> {
    let mut board = board();
    let task = board.waiting.pop_front();
    if task.is_none() {
        board.workers -= 1;
    }
    task
}

fn work() {
    while let Some(Task { owner, id, operation, input }) = next_task() {
        let run = || crate::run_with_files(&operation, &Args::new(input));
        let outcome = catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err(crate::stopped()));
        let mut answer = crate::answer(outcome);
        answer["task"] = json!(id);
        board().finished.push((owner, answer));
        FINISHED.notify_all();
    }
}

fn start(task: Task) -> Outcome {
    let mut board = board();
    board.waiting.push_back(task);
    if board.workers < WORKERS {
        match thread::Builder::new().spawn(work) {
            Ok(_) => board.workers += 1,
            Err(error) if board.workers == 0 => {
                board.waiting.pop_back();
                return Err(Failure::message(error.to_string()));
            }
            Err(_) => {}
        }
    }
    Ok(Value::Null)
}

fn wait(owner: &str) -> Outcome {
    let is_idle = |board: &mut Board| board.finished.iter().all(|(other, _)| other != owner);
    let waited = FINISHED.wait_timeout_while(board(), WAIT, is_idle);
    let (mut board, _) = waited.unwrap_or_else(PoisonError::into_inner);
    let finished = board.finished.extract_if(.., |(other, _)| other == owner);
    Ok(finished.map(|(_, answer)| answer).collect())
}

pub fn run_files(name: &str, args: &Args) -> Outcome {
    match name {
        "start" => start(Task {
            owner: args.text(0)?.to_string(),
            id: args.integer(1)?,
            operation: args.text(2)?.to_string(),
            input: args.value(3).clone(),
        }),
        "wait" => wait(args.text(0)?),
        _ => Err(Failure::unknown(name)),
    }
}
