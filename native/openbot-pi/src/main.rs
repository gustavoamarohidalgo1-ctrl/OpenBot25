mod diagnostics;
mod hub;
mod model;
mod paths;
mod process;
mod protocol;
mod questions;
mod session;
mod thread;
mod turn;
mod values;

use hub::Hub;
use protocol::{Answer, Failure, Output, failure};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

fn decoded<T: DeserializeOwned>(params: Value) -> Result<T, Failure> {
    serde_json::from_value(params).map_err(|error| failure("invalidRequest", error.to_string()))
}

async fn answer(hub: &Arc<Hub>, method: &str, params: Value) -> Answer {
    match method {
        "checkSession" => hub.check_session(decoded(params)?).await,
        "threadStart" => hub.thread_start(decoded(params)?).await,
        "turnPrepare" => hub.turn_prepare(decoded(params)?).await,
        "turnStart" => hub.turn_start(decoded(params)?),
        "turnSteer" => hub.turn_steer(decoded(params)?).await,
        "turnInterrupt" => hub.turn_interrupt(decoded(params)?).await,
        "compact" => hub.compact(decoded(params)?).await,
        "refreshModels" => hub.refresh_models(decoded(params)?).await,
        "modelList" => hub.model_list(decoded(params)?).await,
        "readMessages" => hub.read_messages(decoded(params)?).await,
        "releaseThread" => hub.release_thread(decoded(params)?).await,
        "releaseIdleThreads" => hub.release_idle_threads().await,
        "stopAll" => {
            hub.stop_all().await;
            Ok(json!({}))
        }
        "turnSaved" => {
            hub.turn_saved(decoded(params)?);
            Ok(json!({}))
        }
        "callbackResult" => {
            hub.answer(decoded(params)?);
            Ok(json!({}))
        }
        _ => Err(failure(
            "unknown",
            format!("Unknown daemon method: {method}"),
        )),
    }
}

fn output_line(value: &Value) -> String {
    let line = value.to_string();
    line.replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
        + "\n"
}

async fn write_output(mut lines: mpsc::UnboundedReceiver<Value>) {
    let mut writer = tokio::io::stdout();
    while let Some(value) = lines.recv().await {
        if writer
            .write_all(output_line(&value).as_bytes())
            .await
            .is_err()
        {
            return;
        }
        let _ = writer.flush().await;
    }
}

async fn wait_for_signal() {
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

async fn read_requests(hub: &Arc<Hub>) {
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut line = Vec::new();
    while let Ok(1..) = reader.read_until(b'\n', &mut line).await {
        let request = values::parse_json(&String::from_utf8_lossy(&line));
        line.clear();
        let Some(mut request) = request else { continue };
        let hub = hub.clone();
        tokio::spawn(async move {
            let params = request["params"].take();
            let method = values::text(&request, "method").unwrap_or("");
            let answer = answer(&hub, method, params).await;
            if let Some(id) = request["id"].as_u64() {
                hub.output.reply(id, answer);
            }
        });
    }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let (output, lines) = mpsc::unbounded_channel();
    tokio::spawn(write_output(lines));
    let hub = Hub::new(Output(output));
    tokio::select! {
        _ = read_requests(&hub) => {}
        _ = wait_for_signal() => {}
    }
    hub.stop_all().await;
}
