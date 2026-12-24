#![recursion_limit = "256"]

mod agent;
mod background;
mod base;
mod client;
mod configuration;
mod diagnostics;
mod elicitation;
mod history;
mod link;
mod permissions;
mod session;
mod subagents;
mod texts;
mod thoughts;
mod turns;
mod updates;
mod version;

use base::{Fault, Outcome, flag_of, number_of, owned_text, text_of};
use client::Client;
use link::{Link, read_fault};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, mpsc};
use tokio::task::{LocalSet, spawn_local};

const QUIET_RELEASE_MS: f64 = 600_000.0;
const STOP_LIMIT_MS: f64 = 10_000.0;
const ANSWER_LIMIT_MS: f64 = 3_000.0;

struct Daemon {
    link: Rc<Link>,
    client: RefCell<Option<Rc<Client>>>,
    starting: Cell<bool>,
    started: Notify,
    open: Cell<usize>,
    answered: Notify,
}

impl Daemon {
    async fn others_answered(&self) {
        while self.open.get() > 1 {
            self.answered.notified().await;
        }
    }
    async fn open_client(&self, params: &Value) -> Outcome<Value> {
        let mut config = params.get("config").cloned().unwrap_or(Value::Null);
        config["texts"] = self
            .link
            .call("texts", json!({ "keys": texts::TEXT_KEYS }))
            .await?;
        let earlier = self.client.borrow_mut().take();
        if let Some(earlier) = earlier {
            earlier.stop().await;
        }
        let client = Client::new(self.link.clone(), config);
        *self.client.borrow_mut() = Some(client.clone());
        client.start(&params["target"])
    }
    async fn call(&self, method: &str, params: Value) -> Outcome<Value> {
        if method == "start" {
            let opened = self.open_client(&params).await;
            self.starting.set(false);
            self.started.notify_waiters();
            return opened;
        }
        while self.starting.get() {
            self.started.notified().await;
        }
        let client = self
            .client
            .borrow()
            .clone()
            .ok_or_else(|| Fault::text(agent::NOT_RUNNING))?;
        let thread = text_of(&params, "threadId").unwrap_or("").to_owned();
        match method {
            "stop" => {
                client.drop_open_turns();
                client.stop().await;
                base::within(ANSWER_LIMIT_MS, self.others_answered()).await;
                Ok(json!({}))
            }
            "request" => {
                let inner = params.get("params").cloned().unwrap_or(Value::Null);
                client
                    .request(
                        text_of(&params, "method").unwrap_or(""),
                        &inner,
                        number_of(&params, "timeoutMs"),
                    )
                    .await
            }
            "readHistory" => client.read_history(&params).await,
            "readTurns" => Ok(client::turn_logic("threadReadResult", params)),
            "cancelHistory" => {
                let replay = client.replays.borrow().get(&thread).cloned();
                if let Some(replay) = replay {
                    replay.fail(None);
                }
                Ok(Value::Null)
            }
            "readSettings" => client.read_settings(&thread).await,
            "setSetting" => {
                let value = params.get("value").cloned().unwrap_or(Value::Null);
                client
                    .set_setting(&thread, text_of(&params, "configId").unwrap_or(""), value)
                    .await
            }
            "releaseThread" => {
                client.release_thread(&thread).await;
                Ok(Value::Null)
            }
            "releaseIdle" => {
                client.release_idle(0);
                Ok(Value::Null)
            }
            "releaseQuiet" => {
                client.release_quiet(QUIET_RELEASE_MS);
                Ok(Value::Null)
            }
            "usageText" => {
                client
                    .read_usage_text(
                        text_of(&params, "prompt").unwrap_or(""),
                        text_of(&params, "token").unwrap_or(""),
                    )
                    .await
            }
            "cancelUsage" => {
                client.cancel_usage_text(text_of(&params, "token").unwrap_or(""));
                Ok(Value::Null)
            }
            "toolBegin" => Ok(client.begin_tool(&params)),
            "toolEnd" => client.end_tool(&params),
            "agentCall" => {
                let agent = number_of(&params, "agent").and_then(|key| {
                    client
                        .agents
                        .borrow()
                        .get(&(key as u64))
                        .and_then(std::rc::Weak::upgrade)
                });
                let connection = agent.unwrap_or_else(|| client.main().clone()).require()?;
                let inner = params.get("params").cloned().unwrap_or(Value::Null);
                let method = text_of(&params, "method").unwrap_or("");
                if flag_of(&params, "notification") {
                    return connection.notify(method, inner).map(|()| Value::Null);
                }
                let session = owned_text(&inner, "sessionId");
                let answer = connection.request(method, inner).await?;
                if let Some(session) = session {
                    client.note_agent_answer(&session);
                }
                Ok(answer)
            }
            _ => Err(Fault::text(format!(
                "ACP adapter does not implement {method}."
            ))),
        }
    }
    fn receive(self: &Rc<Self>, message: Value) {
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let method = owned_text(&message, "method").unwrap_or_default();
        let callback = text_of(&params, "callbackId").unwrap_or("");
        match method.as_str() {
            "callbackResult" => self.link.settle(
                callback,
                Ok(params.get("result").cloned().unwrap_or(Value::Null)),
            ),
            "callbackError" => self
                .link
                .settle(callback, Err(read_fault(&params["error"]))),
            "stopTurns" => {
                if let Some(client) = self.client.borrow().as_ref() {
                    client.stop_turns_for_shutdown();
                }
            }
            _ => {
                let daemon = self.clone();
                if method == "start" {
                    daemon.starting.set(true);
                }
                daemon.open.set(daemon.open.get() + 1);
                spawn_local(async move {
                    let answer = daemon.call(&method, params).await;
                    daemon.open.set(daemon.open.get() - 1);
                    daemon.answered.notify_waiters();
                    let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
                        return;
                    };
                    daemon.link.send(match answer {
                        Ok(result) => json!({ "id": id, "result": result }),
                        Err(fault) => json!({ "id": id, "error": fault.wire() }),
                    });
                });
            }
        }
    }
    fn refuse(&self, line: &[u8]) {
        let Some(envelope) = base::read_envelope(line) else {
            return;
        };
        let fault = Fault::text(base::FRAME_REFUSED);
        if let Some(callback) = envelope
            .get("params")
            .and_then(|params| text_of(params, "callbackId"))
        {
            self.link.settle(callback, Err(fault));
        } else if let Some(id) = envelope.get("id") {
            self.link.send(json!({ "id": id, "error": fault.wire() }));
        }
    }
    async fn stop(&self) {
        self.link.close();
        let client = self.client.borrow_mut().take();
        if let Some(client) = client {
            base::within(STOP_LIMIT_MS, client.stop()).await;
        }
    }
}

async fn ended() {
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

async fn run() {
    let (out, mut lines) = mpsc::unbounded_channel::<Value>();
    let daemon = Rc::new(Daemon {
        link: Link::new(out),
        client: RefCell::default(),
        starting: Cell::new(false),
        started: Notify::new(),
        open: Cell::new(0),
        answered: Notify::new(),
    });
    spawn_local(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(value) = lines.recv().await {
            let line = value
                .to_string()
                .replace('\u{2028}', "\\u2028")
                .replace('\u{2029}', "\\u2029")
                + "\n";
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    let mut input = BufReader::new(tokio::io::stdin());
    let mut line = Vec::new();
    let reading = async {
        loop {
            line.clear();
            match input.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            match base::read_json(&line) {
                Some(message) => daemon.receive(message),
                None => daemon.refuse(&line),
            }
        }
    };
    tokio::select! {
        _ = reading => {}
        _ = ended() => {}
    }
    daemon.stop().await;
    std::process::exit(0);
}

fn main() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |details| {
        report(details);
        std::process::exit(101);
    }));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the runtime starts");
    LocalSet::new().block_on(&runtime, run());
}
