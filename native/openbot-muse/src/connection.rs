use crate::failure::{Failure, Outcome};
use crate::muse::Muse;
use crate::schema::{integer, text};
use crate::{group, ids, lock};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time;

const FRAME_LIMIT_BYTES: usize = 10_485_760;
const TERMINATE_WAIT: Duration = Duration::from_secs(2);
const INTERNAL_ERROR: i64 = -32_603;
const METHOD_NOT_FOUND: i64 = -32_601;

pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    pub environment: BTreeMap<String, String>,
}

struct Command {
    id: String,
    turn_compacts: Option<bool>,
}

struct Call {
    method: String,
    reply: oneshot::Sender<Outcome>,
    command: Option<Command>,
}

impl Call {
    fn check_echo(&self, answer: Value) -> Outcome {
        match (&self.command, answer.get("commandId")) {
            (Some(command), Some(echo)) if echo.as_str() != Some(&command.id) => {
                let shown = echo
                    .as_str()
                    .map_or_else(|| echo.to_string(), str::to_owned);
                Err(Failure::protocol(format!(
                    "{} ack commandId {shown} did not echo {}",
                    self.method, command.id
                )))
            }
            _ => Ok(answer),
        }
    }

    fn settle(self, muse: &Muse, outcome: Outcome) {
        let mut outcome = outcome.and_then(|answer| self.check_echo(answer));
        if let Some(Command {
            id,
            turn_compacts: Some(compact),
        }) = &self.command
        {
            outcome = muse.turn_answered(id, *compact, outcome);
        }
        let _ = self.reply.send(outcome);
    }
}

struct Calls {
    next_id: i64,
    open: bool,
    waiting: HashMap<i64, Call>,
}

pub struct Connection {
    calls: Mutex<Calls>,
    stdin: Mutex<Option<mpsc::UnboundedSender<String>>>,
    exited: watch::Receiver<bool>,
    closing: AtomicBool,
    pub pid: Option<u32>,
    read_timeout: Duration,
}

impl Connection {
    pub fn open(
        launch: Launch,
        read_timeout: Duration,
        muse: &Arc<Muse>,
    ) -> Result<Arc<Self>, Failure> {
        let program = launch.command.clone();
        let mut child = process(launch)
            .spawn()
            .map_err(|error| Failure::spawn(&program, &error))?;
        let (stdin, lines) = mpsc::unbounded_channel();
        let (exited_sender, exited) = watch::channel(false);
        if let Some(pipe) = child.stdin.take() {
            tokio::spawn(write_lines(pipe, lines));
        }
        let connection = Arc::new(Connection {
            calls: Mutex::new(Calls {
                next_id: 1,
                open: true,
                waiting: HashMap::new(),
            }),
            stdin: Mutex::new(Some(stdin)),
            exited,
            closing: AtomicBool::new(false),
            pid: child.id(),
            read_timeout,
        });
        if let Some(pipe) = child.stdout.take() {
            tokio::spawn(read_frames(connection.clone(), muse.clone(), pipe));
        }
        if let Some(pipe) = child.stderr.take() {
            tokio::spawn(read_diagnostics(muse.clone(), pipe));
        }
        tokio::spawn(wait_for_exit(connection.clone(), child, exited_sender));
        Ok(connection)
    }

    pub async fn initialize(&self) -> Outcome {
        let result = self
            .request(
                "initialize",
                json!({
                    "clientInfo": { "name": "openbot", "version": "1" },
                    "capabilities": { "requestedCapabilities": ["sessionMcp"] },
                }),
            )
            .await?;
        let fingerprint = result
            .get("schema")
            .and_then(|schema| text(schema, "fingerprint"));
        if fingerprint.is_none() {
            return Err(Failure::protocol(
                "initialize result has no schema fingerprint",
            ));
        }
        self.write(json!({ "jsonrpc": "2.0", "method": "initialized" }));
        Ok(result)
    }

    pub async fn read(&self, method: &str, params: Value) -> Outcome {
        time::timeout(self.read_timeout, self.request(method, params))
            .await
            .unwrap_or_else(|_| Err(Failure::timeout(method)))
    }

    pub async fn command(&self, method: &str, params: Value) -> Outcome {
        self.send_command(method, params, ids::mint(), None).await
    }

    pub async fn turn_command(&self, compact: bool, params: Value, turn_id: &str) -> Outcome {
        let method = if compact {
            "session/compact"
        } else {
            "turn/start"
        };
        self.send_command(method, params, turn_id.to_owned(), Some(compact))
            .await
    }

    async fn send_command(
        &self,
        method: &str,
        mut params: Value,
        id: String,
        turn_compacts: Option<bool>,
    ) -> Outcome {
        params["commandId"] = Value::from(id.as_str());
        self.call(method, params, Some(Command { id, turn_compacts }))
            .await
    }

    async fn request(&self, method: &str, params: Value) -> Outcome {
        self.call(method, params, None).await
    }

    async fn call(&self, method: &str, params: Value, command: Option<Command>) -> Outcome {
        let (reply, answer) = oneshot::channel();
        let id = {
            let mut calls = lock(&self.calls);
            if !calls.open {
                return Err(closed());
            }
            let id = calls.next_id;
            calls.next_id += 1;
            calls.waiting.insert(
                id,
                Call {
                    method: method.to_owned(),
                    reply,
                    command,
                },
            );
            id
        };
        self.write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        answer.await.unwrap_or_else(|_| Err(closed()))
    }

    fn write(&self, frame: Value) {
        if let Some(stdin) = lock(&self.stdin).as_ref() {
            let _ = stdin.send(format!("{frame}\n"));
        }
    }

    fn finish(&self, muse: &Arc<Muse>, message: &str) {
        let waiting = {
            let mut calls = lock(&self.calls);
            calls.open = false;
            std::mem::take(&mut calls.waiting)
        };
        let mut waiting: Vec<(i64, Call)> = waiting.into_iter().collect();
        waiting.sort_by_key(|(id, _)| *id);
        for (_, call) in waiting {
            call.settle(muse, Err(Failure::protocol(message)));
        }
    }

    fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    fn fail(&self, muse: &Muse) {
        if !self.is_closing() {
            muse.connection_failed();
        }
    }

    pub async fn close(&self, muse: &Arc<Muse>, timeout: Duration) {
        self.closing.store(true, Ordering::Release);
        self.finish(muse, "connection closed");
        lock(&self.stdin).take();
        if cfg!(windows) {
            group::terminate(self.pid).await;
        }
        if self.exits_within(timeout).await {
            return;
        }
        group::terminate(self.pid).await;
        if self.exits_within(TERMINATE_WAIT).await {
            return;
        }
        group::kill(self.pid).await;
        self.exits_within(TERMINATE_WAIT).await;
    }

    async fn exits_within(&self, timeout: Duration) -> bool {
        let mut exited = self.exited.clone();
        matches!(
            time::timeout(timeout, exited.wait_for(|done| *done)).await,
            Ok(Ok(_))
        )
    }

    fn receive(&self, muse: &Arc<Muse>, line: &[u8]) -> Result<(), Failure> {
        let line = String::from_utf8_lossy(line);
        if line.trim().is_empty() {
            return Ok(());
        }
        let frame: Value = serde_json::from_str(&line)
            .map_err(|_| Failure::protocol("inbound frame is not valid JSON"))?;
        let record = frame
            .as_object()
            .filter(|_| text(&frame, "jsonrpc") == Some("2.0"))
            .ok_or_else(|| Failure::protocol("inbound frame is not a JSON-RPC 2.0 object"))?;
        let Some(method) = text(&frame, "method") else {
            return self.receive_answer(muse, record);
        };
        let Some(id) = record.get("id") else {
            let params = record.get("params").cloned().unwrap_or(Value::Null);
            muse.receive_notification(method, params);
            return Ok(());
        };
        if integer(id).is_none_or(|id| id <= 0) {
            return Err(Failure::protocol(
                "server request id must be a positive integer",
            ));
        }
        self.write(answer_server_request(muse, id, method));
        Ok(())
    }

    fn receive_answer(&self, muse: &Arc<Muse>, frame: &Map<String, Value>) -> Result<(), Failure> {
        let id = frame
            .get("id")
            .filter(|id| id.is_number() || id.is_string())
            .ok_or_else(|| Failure::protocol("response has no usable id"))?;
        let call = integer(id)
            .and_then(|id| lock(&self.calls).waiting.remove(&id))
            .ok_or_else(|| Failure::protocol(format!("response for unknown request id {id}")))?;
        let (outcome, broken) = match (frame.get("result"), frame.get("error")) {
            (Some(result), None) if result.is_object() => (Ok(result.clone()), None),
            (Some(_), None) => (
                Err(Failure::protocol("response result must be an object")),
                None,
            ),
            (None, Some(error)) => (Err(provider_failure(error)), None),
            _ => {
                let failure =
                    Failure::protocol("response must carry exactly one of result or error");
                (Err(failure.clone()), Some(failure))
            }
        };
        call.settle(muse, outcome);
        broken.map_or(Ok(()), Err)
    }
}

fn closed() -> Failure {
    Failure::protocol("connection is closed")
}

fn provider_failure(error: &Value) -> Failure {
    let code = error.get("code").and_then(integer);
    let kind = error.get("data").and_then(|data| text(data, "kind"));
    match (code, text(error, "message"), kind) {
        (Some(code), Some(message), Some(kind)) => {
            Failure::provider(message.to_owned(), code, kind.to_owned())
        }
        _ => Failure::protocol("error response has an invalid error object"),
    }
}

fn answer_server_request(muse: &Muse, id: &Value, method: &str) -> Value {
    let refused = |code: i64, message: String, kind: &str| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message, "data": { "kind": kind } },
        })
    };
    match muse.unsupported_request_text() {
        None => refused(
            METHOD_NOT_FOUND,
            format!("method not found: {method}"),
            "methodNotFound",
        ),
        Some(_) if matches!(method, "approval/request" | "userInput/request") => {
            json!({ "jsonrpc": "2.0", "id": id, "result": {} })
        }
        Some(message) => refused(INTERNAL_ERROR, message, "internal"),
    }
}

fn process(launch: Launch) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(launch.command);
    command
        .args(launch.args)
        .env_clear()
        .envs(launch.environment.iter().rev())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    command
}

async fn write_lines(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<String>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
}

async fn wait_for_exit(connection: Arc<Connection>, mut child: Child, exited: watch::Sender<bool>) {
    let _ = child.wait().await;
    if !connection.is_closing() {
        group::end_remaining(connection.pid).await;
    }
    exited.send_replace(true);
}

enum Frame {
    Line,
    TooLong,
    Unfinished,
    End,
}

async fn next_frame(reader: &mut BufReader<ChildStdout>, line: &mut Vec<u8>) -> Frame {
    line.clear();
    let mut limited = reader.take(FRAME_LIMIT_BYTES as u64 + 1);
    let read = limited.read_until(b'\n', line).await;
    if line.pop_if(|last| *last == b'\n').is_some() {
        return Frame::Line;
    }
    match read {
        _ if line.len() > FRAME_LIMIT_BYTES => Frame::TooLong,
        Ok(_) if line.is_empty() => Frame::End,
        _ => Frame::Unfinished,
    }
}

async fn skip_frame(reader: &mut BufReader<ChildStdout>, line: &mut Vec<u8>) {
    while matches!(next_frame(reader, line).await, Frame::TooLong) {}
}

async fn read_frames(connection: Arc<Connection>, muse: Arc<Muse>, stdout: ChildStdout) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        match next_frame(&mut reader, &mut line).await {
            Frame::Line => {
                if connection.receive(&muse, &line).is_err() {
                    connection.fail(&muse);
                }
            }
            Frame::TooLong => {
                connection.fail(&muse);
                skip_frame(&mut reader, &mut line).await;
            }
            Frame::Unfinished => connection.fail(&muse),
            Frame::End => break,
        }
    }
    connection.fail(&muse);
    connection.finish(&muse, "connection reached EOF");
}

async fn read_diagnostics(muse: Arc<Muse>, mut stderr: ChildStderr) {
    let mut buffer = [0u8; 8192];
    let mut pending = Vec::new();
    while let Ok(count @ 1..) = stderr.read(&mut buffer).await {
        pending.extend_from_slice(&buffer[..count]);
        let rest = pending.split_off(pending.len() - unfinished_character(&pending));
        muse.diagnostic(&String::from_utf8_lossy(&pending));
        pending = rest;
    }
    muse.diagnostic(&String::from_utf8_lossy(&pending));
}

fn unfinished_character(bytes: &[u8]) -> usize {
    for (index, byte) in bytes.iter().rev().take(3).enumerate() {
        let needed = match byte {
            0x80..=0xbf => continue,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf7 => 4,
            _ => 1,
        };
        return if needed > index + 1 { index + 1 } else { 0 };
    }
    0
}
