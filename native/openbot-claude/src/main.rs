mod account;
mod activity;
#[path = "../../openbot-backend-bridge/src/claude_history_flow.rs"]
mod claude_history_flow;
#[path = "../../openbot-backend-bridge/src/cli_flow.rs"]
mod cli_flow;
#[path = "../../openbot-backend-bridge/src/client_pure_logic.rs"]
mod client_pure_logic;
mod context_categories;
mod engine;
mod files;
mod launch;
mod logic;
mod messages;
#[path = "../../openbot-backend-bridge/src/plan_updates.rs"]
mod plan_updates;
mod process;
mod session;
mod stream;
#[path = "../../openbot-native/src/subagent_updates.rs"]
mod subagent_updates;
#[path = "../../openbot-native/src/utf16_text.rs"]
#[allow(dead_code)]
mod utf16_text;
mod threads;
mod tools;
mod turn_rules;
mod turns;
mod wire;

use crate::engine::{NOT_RUNNING, state};
use crate::wire::Failure;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

async fn answer(method: &str, mut params: Value) -> Result<Value, Failure> {
    session::keep_host(&mut params);
    let params = &params;
    match method {
        "configure" => return session::configure(params),
        "stop" => return Ok(session::stop().await),
        _ if !state().running => return Err(Failure::plain(NOT_RUNNING)),
        _ => {}
    }
    match method {
        "account/read" => account::read(params).await,
        "account/rateLimits/read" => account::usage(params).await,
        "model/list" => account::models(params).await,
        "thread/start" => threads::start(params).await,
        "thread/resume" => threads::resume(params).await,
        "thread/revert" => threads::revert(params).await,
        "thread/compact/start" => turns::compact(params).await,
        "turn/start" => turns::start(params).await,
        "turn/steer" => turns::steer(params),
        "turn/interrupt" => turns::interrupt(params).await,
        "releaseThread" => threads::release(params).await,
        "releaseIdle" => {
            state().release_idle_over(0);
            Ok(Value::Null)
        }
        "releaseQuiet" => {
            state().release_quiet(params["quietForMs"].as_i64().unwrap_or(30 * 60_000));
            Ok(Value::Null)
        }
        "wakeAfterLostWork" => turns::wake_after_lost_work(params).await,
        _ => Err(Failure::plain(format!(
            "Claude adapter does not implement {method}."
        ))),
    }
}

fn receive(line: &str) {
    let Some(message) = process::parse_line(line) else {
        return;
    };
    let id = message.get("id").and_then(Value::as_u64);
    let method = wire::text(&message, "method")
        .unwrap_or_default()
        .to_string();
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    match method.as_str() {
        "callbackResult" => wire::settle(&params, false),
        "callbackError" => wire::settle(&params, true),
        _ => {
            tokio::spawn(async move {
                wire::reply(id, answer(&method, params).await);
            });
        }
    }
}

async fn ended_by_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn read_requests() {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        receive(&line);
    }
}

async fn write_output(mut output: mpsc::UnboundedReceiver<String>) {
    let mut stdout = tokio::io::stdout();
    while let Some(line) = output.recv().await {
        let written = stdout.write_all(format!("{line}\n").as_bytes()).await;
        if written.is_err() || stdout.flush().await.is_err() {
            return;
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let (sender, output) = mpsc::unbounded_channel();
    wire::connect(sender);
    tokio::spawn(write_output(output));
    tokio::select! {
        () = read_requests() => {}
        () = ended_by_signal() => {}
    }
    session::stop().await;
    process::end_all_groups();
    std::process::exit(0);
}
