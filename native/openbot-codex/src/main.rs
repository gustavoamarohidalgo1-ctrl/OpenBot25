mod codex;
mod diagnostics;
mod failure;
mod frames;
mod group;
mod history;
mod ids;
mod output;
mod process;
mod sandbox;
mod schema;
mod turns;

use codex::Codex;
use failure::{Failure, Outcome};
use output::Output;
use serde_json::Value;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::io::{AsyncBufReadExt, BufReader};

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn run(codex: &Codex, method: &str, params: &Value) -> Outcome {
    match method {
        "checkTurn" => codex.check_turn(params),
        "replaceForNextTurn" => codex.replace_for_next_turn(params).await,
        "newestTurn" => history::newest_turn(codex, params).await,
        "openHistory" => codex.histories.open(params),
        "nextHistory" => codex.histories.next(codex, params).await,
        "closeHistory" => codex.histories.close(params),
        "stop" => {
            codex.stop().await;
            Ok(None)
        }
        _ => Err(Failure::plain(format!("Unknown daemon method: {method}"))),
    }
}

fn dispatch(codex: &Arc<Codex>, message: &Value) {
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let method = schema::text(message, "method").unwrap_or_default();
    match method {
        "notify" => return codex.notify(&params),
        "respond" => return codex.respond(&params),
        _ => {}
    }
    let Some(id) = message.get("id").and_then(Value::as_u64) else {
        return;
    };
    let codex = codex.clone();
    match method {
        "start" => codex.output.reply(id, Ok(Some(codex.start(&params)))),
        "request" => {
            let request = codex.request(&params);
            tokio::spawn(async move { codex.output.reply(id, request.await) });
        }
        "releaseThread" => {
            let release = codex.release_thread(&params);
            tokio::spawn(async move { codex.output.reply(id, release.await) });
        }
        _ => {
            let method = method.to_owned();
            tokio::spawn(
                async move { codex.output.reply(id, run(&codex, &method, &params).await) },
            );
        }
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

async fn read_requests(codex: &Arc<Codex>) {
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut line = Vec::new();
    while let Ok(1..) = reader.read_until(b'\n', &mut line).await {
        match frames::read(&line) {
            Some(message) => dispatch(codex, &message),
            None => codex.process_failed(Failure::plain("OpenBot sent an unreadable message.")),
        }
        line.clear();
    }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let codex = Codex::new(Output::to_stdout());
    tokio::select! {
        _ = read_requests(&codex) => {}
        _ = terminated() => {}
    }
    codex.stop().await;
    std::process::exit(0);
}
