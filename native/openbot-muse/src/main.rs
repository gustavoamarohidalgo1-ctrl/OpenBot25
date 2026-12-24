mod connection;
mod failure;
#[path = "../../openbot-codex/src/frames.rs"]
mod frames;
#[path = "../../openbot-codex/src/group.rs"]
mod group;
mod history;
mod ids;
mod input;
mod muse;
mod output;
mod questions;
mod schema;
mod session;

use failure::{Failure, Outcome};
use muse::{Muse, SHUTDOWN_WAIT};
use output::Output;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

const EXIT_WAIT: Duration = Duration::from_secs(5);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn run(muse: &Arc<Muse>, method: &str, params: &Value) -> Outcome {
    match method {
        "ensureHost" => muse.ensure_host(params).await,
        "threadStart" => muse.thread_start(params).await,
        "turnPrepare" => muse.turn_prepare(params).await,
        "turnSteer" => muse.turn_steer(params).await,
        "turnInterrupt" => muse.turn_interrupt().await,
        "modelList" => muse.model_list().await,
        "openHistory" => muse.open_history(params).await,
        "nextHistory" => Ok(muse.next_history(params)),
        "closeHistory" => done(muse.close_history(params)),
        "threadUpdate" => done(muse.thread_update(params)),
        "turnAbandon" => done(muse.turn_abandon(params)),
        "answer" => done(muse.answer(params).await),
        "stop" => done(muse.stop(SHUTDOWN_WAIT).await),
        _ => Err(Failure::unknown_method(method)),
    }
}

fn done(_: ()) -> Outcome {
    Ok(json!({}))
}

fn dispatch(muse: &Arc<Muse>, message: Value) {
    let id = message.get("id").and_then(Value::as_u64);
    let method = schema::text(&message, "method")
        .unwrap_or_default()
        .to_owned();
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let muse = muse.clone();
    let reply = move |muse: &Muse, outcome: Outcome| {
        if let Some(id) = id {
            muse.output.reply(id, outcome);
        }
    };
    if method == "turnStart" {
        let turn = muse.begin_turn(&params);
        tokio::spawn(async move { reply(&muse, turn.await) });
    } else {
        tokio::spawn(async move { reply(&muse, run(&muse, &method, &params).await) });
    }
}

async fn terminated() {
    #[cfg(unix)]
    if let Ok(mut signal) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = signal.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn read_requests(muse: &Arc<Muse>) {
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut line = Vec::new();
    while let Ok(1..) = reader.read_until(b'\n', &mut line).await {
        match frames::read(&line) {
            Some(message) => dispatch(muse, message),
            None => muse.connection_failed(),
        }
        line.clear();
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let muse = Arc::new(Muse::new(Output::to_stdout()));
    tokio::select! {
        _ = read_requests(&muse) => {}
        _ = terminated() => {}
    }
    muse.stop(EXIT_WAIT).await;
    std::process::exit(0);
}
