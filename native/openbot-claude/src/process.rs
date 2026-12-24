use crate::wire::{self, Failure, flag, line_text, strings, text};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{sleep, timeout};

const CLOSED: &str = "Query closed before response received";
const STDERR_KEPT: usize = 8_192;
const OUTPUT_GRACE: Duration = Duration::from_secs(1);
const INPUT_GRACE: Duration = Duration::from_secs(1);
const TERMINATE_GRACE: Duration = Duration::from_secs(2);
const FIRST_PROMPT_GRACE: Duration = Duration::from_secs(1);

pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    pub verbatim: bool,
    pub cwd: String,
    pub env: Vec<(String, String)>,
}

pub enum CliEvent {
    Message(Value),
    Control { id: String, request: Value },
    Cancel(String),
    Ended(Option<Failure>),
}

type Answer = Result<Value, String>;

async fn answered(answer: oneshot::Receiver<Answer>) -> Answer {
    answer.await.unwrap_or_else(|_| Err(CLOSED.to_string()))
}

pub struct Cli {
    input: Mutex<Option<mpsc::UnboundedSender<String>>>,
    waiting: Mutex<HashMap<String, oneshot::Sender<Answer>>>,
    next: AtomicU64,
    initialized: watch::Sender<Option<Answer>>,
    exited: watch::Sender<bool>,
    stderr: Mutex<Vec<u8>>,
    result_error: Mutex<Option<String>>,
    end_reason: Mutex<String>,
    pid: Option<u32>,
}

pub fn command_for(launch: &Launch) -> Command {
    let mut command = Command::new(&launch.command);
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
        if launch.verbatim {
            for argument in &launch.args {
                command.raw_arg(argument);
            }
        } else {
            command.args(&launch.args);
        }
    }
    #[cfg(unix)]
    {
        command.args(&launch.args);
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    command
        .env_clear()
        .envs(launch.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !launch.cwd.is_empty() {
        command.current_dir(&launch.cwd);
    }
    command
}

fn report_process(pid: u32, running: bool) {
    wire::notify(
        "openbot/claude/process",
        json!({ "pid": pid, "running": running }),
    );
}

#[cfg(unix)]
static GROUPS: Mutex<std::collections::BTreeSet<u32>> =
    Mutex::new(std::collections::BTreeSet::new());

#[cfg(unix)]
fn signal_group(pid: u32, signal: i32) -> bool {
    i32::try_from(pid).is_ok_and(|group| unsafe { libc::kill(-group, signal) } == 0)
}

#[cfg(unix)]
fn track_group(pid: Option<u32>) {
    if let (Some(pid), Ok(mut groups)) = (pid, GROUPS.lock()) {
        groups.insert(pid);
        report_process(pid, true);
    }
}

#[cfg(unix)]
fn forget_group(pid: u32) {
    if let Ok(mut groups) = GROUPS.lock() {
        groups.remove(&pid);
        report_process(pid, false);
    }
}

#[cfg(unix)]
fn end_group_of(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    if !signal_group(pid, libc::SIGTERM) {
        forget_group(pid);
        return;
    }
    tokio::spawn(async move {
        sleep(TERMINATE_GRACE).await;
        signal_group(pid, libc::SIGKILL);
        forget_group(pid);
    });
}

#[cfg(unix)]
pub fn end_all_groups() {
    if let Ok(mut groups) = GROUPS.lock() {
        for pid in std::mem::take(&mut *groups) {
            signal_group(pid, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn track_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        report_process(pid, true);
    }
}

#[cfg(not(unix))]
fn end_group_of(pid: Option<u32>) {
    if let Some(pid) = pid {
        report_process(pid, false);
    }
}

#[cfg(not(unix))]
pub fn end_all_groups() {}

#[cfg(unix)]
async fn end_process_tree(pid: u32, force: bool) {
    signal_group(pid, if force { libc::SIGKILL } else { libc::SIGTERM });
}

#[cfg(windows)]
async fn end_process_tree(pid: u32, _force: bool) {
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

#[cfg(unix)]
fn signal_name(status: std::process::ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    let name = match status.signal()? {
        libc::SIGHUP => "SIGHUP",
        libc::SIGINT => "SIGINT",
        libc::SIGQUIT => "SIGQUIT",
        libc::SIGILL => "SIGILL",
        libc::SIGTRAP => "SIGTRAP",
        libc::SIGABRT => "SIGABRT",
        libc::SIGBUS => "SIGBUS",
        libc::SIGFPE => "SIGFPE",
        libc::SIGKILL => "SIGKILL",
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGPIPE => "SIGPIPE",
        libc::SIGTERM => "SIGTERM",
        other => return Some(other.to_string()),
    };
    Some(name.to_string())
}

#[cfg(not(unix))]
fn signal_name(_status: std::process::ExitStatus) -> Option<String> {
    None
}

fn exit_failure(status: std::io::Result<std::process::ExitStatus>) -> Option<Failure> {
    let message = match status {
        Err(error) => error.to_string(),
        Ok(status) => {
            if let Some(signal) = signal_name(status) {
                format!("Claude Code process terminated by signal {signal}")
            } else {
                match status.code() {
                    Some(0) => return None,
                    Some(code) => format!("Claude Code process exited with code {code}"),
                    None => "Claude Code process exited with code unknown".to_string(),
                }
            }
        }
    };
    let mut failure = Failure::plain(message);
    failure.process_exited = true;
    Some(failure)
}

fn is_surrogate_escape(bytes: &[u8], at: usize, first: u8) -> bool {
    bytes.len() >= at + 6
        && bytes[at] == b'\\'
        && bytes[at + 1] == b'u'
        && bytes[at + 2].eq_ignore_ascii_case(&b'd')
        && match first {
            b'8' => matches!(bytes[at + 3], b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => matches!(
                bytes[at + 3],
                b'c' | b'd' | b'e' | b'f' | b'C' | b'D' | b'E' | b'F'
            ),
        }
}

pub fn without_lone_surrogates(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut kept = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if is_surrogate_escape(bytes, at, b'8') && is_surrogate_escape(bytes, at + 6, b'c') {
            kept.extend_from_slice(&bytes[at..at + 12]);
            at += 12;
        } else if is_surrogate_escape(bytes, at, b'8') || is_surrogate_escape(bytes, at, b'c') {
            kept.extend_from_slice(b"\\ufffd");
            at += 6;
        } else if bytes[at] == b'\\' && at + 1 < bytes.len() {
            kept.extend_from_slice(&bytes[at..at + 2]);
            at += 2;
        } else {
            kept.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

pub fn parse_line(line: &str) -> Option<Value> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed)
        .or_else(|_| serde_json::from_str(&without_lone_surrogates(trimmed)))
        .ok()
        .filter(Value::is_object)
}

fn readable_result(line: &str) -> Option<Value> {
    let fields: BTreeMap<String, Box<RawValue>> = serde_json::from_str(line.trim()).ok()?;
    let readable: Map<String, Value> = fields
        .into_iter()
        .filter_map(|(name, field)| Some((name, parse_field(&field)?)))
        .collect();
    let result = Value::Object(readable);
    (text(&result, "type") == Some("result")).then_some(result)
}

fn parse_field(field: &RawValue) -> Option<Value> {
    serde_json::from_str(field.get())
        .or_else(|_| serde_json::from_str(&without_lone_surrogates(field.get())))
        .ok()
}

fn read_message(line: &str) -> Option<Value> {
    parse_line(line).or_else(|| {
        let result = readable_result(line)?;
        wire::warn(
            "Claude sent a result with fields that OpenBot cannot read.",
            json!({}),
        );
        Some(result)
    })
}

fn result_error(message: &Value) -> Option<String> {
    if text(message, "type") != Some("result") || !flag(message, "is_error") {
        return None;
    }
    if text(message, "subtype") == Some("success") {
        return Some(text(message, "result").unwrap_or_default().to_string());
    }
    Some(strings(message.get("errors")).join("; "))
}

impl Cli {
    fn new(input: Option<mpsc::UnboundedSender<String>>, pid: Option<u32>) -> Arc<Self> {
        Arc::new(Self {
            input: Mutex::new(input),
            waiting: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            initialized: watch::channel(None).0,
            exited: watch::channel(pid.is_none()).0,
            stderr: Mutex::new(Vec::new()),
            result_error: Mutex::new(None),
            end_reason: Mutex::new(CLOSED.to_string()),
            pid,
        })
    }

    pub fn launch<Handler>(launch: &Launch, initialize: Value, handle: Handler) -> Arc<Self>
    where
        Handler: Fn(CliEvent) + Send + Sync + 'static,
    {
        let mut child = match command_for(launch).spawn() {
            Ok(child) => child,
            Err(error) => {
                let (input, mut lines) = mpsc::unbounded_channel::<String>();
                let cli = Self::new(Some(input), None);
                let failure = format!("Failed to spawn Claude Code process: {error}");
                cli.initialized.send_replace(Some(Err(failure.clone())));
                tokio::spawn(async move {
                    let _ = timeout(FIRST_PROMPT_GRACE, lines.recv()).await;
                    handle(CliEvent::Ended(Some(Failure::plain(failure))));
                });
                return cli;
            }
        };
        let (input, mut lines) = mpsc::unbounded_channel::<String>();
        if let Some(mut stdin) = child.stdin.take() {
            tokio::spawn(async move {
                while let Some(line) = lines.recv().await {
                    if stdin.write_all(line.as_bytes()).await.is_err()
                        || stdin.flush().await.is_err()
                    {
                        break;
                    }
                }
            });
        }
        track_group(child.id());
        let cli = Self::new(Some(input), child.id());
        let started = cli.clone();
        let answer = cli.request(initialize);
        tokio::spawn(async move {
            started
                .initialized
                .send_replace(Some(answered(answer).await));
        });
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(cli.clone().keep_stderr(stderr));
        }
        tokio::spawn(cli.clone().serve(child, handle));
        cli
    }

    async fn keep_stderr(self: Arc<Self>, mut stderr: tokio::process::ChildStderr) {
        let mut buffer = [0u8; 4_096];
        while let Ok(count) = stderr.read(&mut buffer).await {
            if count == 0 {
                break;
            }
            let Ok(mut kept) = self.stderr.lock() else {
                break;
            };
            kept.extend_from_slice(&buffer[..count]);
            if kept.len() > 2 * STDERR_KEPT {
                let removed = kept.len() - STDERR_KEPT;
                let partial = kept[removed..]
                    .iter()
                    .take_while(|byte| **byte & 0b1100_0000 == 0b1000_0000)
                    .count();
                kept.drain(..removed + partial);
            }
        }
    }

    async fn serve<Handler>(self: Arc<Self>, mut child: Child, handle: Handler)
    where
        Handler: Fn(CliEvent) + Send + Sync + 'static,
    {
        let Some(stdout) = child.stdout.take() else {
            handle(CliEvent::Ended(None));
            return;
        };
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        let mut status = None;
        loop {
            line.clear();
            let read = if status.is_some() {
                timeout(OUTPUT_GRACE, reader.read_until(b'\n', &mut line))
                    .await
                    .unwrap_or(Ok(0))
            } else {
                tokio::select! {
                    biased;
                    read = reader.read_until(b'\n', &mut line) => read,
                    ended = child.wait() => {
                        end_group_of(self.pid);
                        status = Some(ended);
                        if line.is_empty() {
                            continue;
                        }
                        timeout(OUTPUT_GRACE, reader.read_until(b'\n', &mut line))
                            .await
                            .unwrap_or(Ok(line.len()))
                    }
                }
            };
            if !matches!(read, Ok(count) if count > 0) {
                break;
            }
            if let Some(message) = read_message(&String::from_utf8_lossy(&line)) {
                self.route(message, &handle);
            }
        }
        let status = match status {
            Some(status) => status,
            None => {
                let ended = child.wait().await;
                end_group_of(self.pid);
                ended
            }
        };
        let failure = exit_failure(status).map(|mut failure| {
            if let Some(error) = self.result_error() {
                failure.message = json!(format!("Claude Code returned an error result: {error}"));
            }
            failure
        });
        if let (Some(failure), Ok(mut reason)) = (&failure, self.end_reason.lock()) {
            *reason = failure.message_text();
        }
        self.exited.send_replace(true);
        self.end_input();
        self.fail_waiting();
        handle(CliEvent::Ended(failure));
    }

    fn route<Handler>(&self, message: Value, handle: &Handler)
    where
        Handler: Fn(CliEvent),
    {
        match message.get("type").and_then(Value::as_str) {
            Some("control_response") => self.settle(&message["response"]),
            Some("control_request") => {
                if let Some(id) = message.get("request_id").and_then(Value::as_str) {
                    handle(CliEvent::Control {
                        id: id.to_string(),
                        request: message.get("request").cloned().unwrap_or(Value::Null),
                    });
                }
            }
            Some("control_cancel_request") => {
                if let Some(id) = message.get("request_id").and_then(Value::as_str) {
                    handle(CliEvent::Cancel(id.to_string()));
                }
            }
            Some("keep_alive") => {}
            _ => {
                if text(&message, "subtype") != Some("session_state_changed")
                    && let Ok(mut error) = self.result_error.lock()
                {
                    *error = result_error(&message);
                }
                handle(CliEvent::Message(message));
            }
        }
    }

    fn settle(&self, response: &Value) {
        let Some(sender) = response
            .get("request_id")
            .and_then(Value::as_str)
            .and_then(|id| self.waiting.lock().ok()?.remove(id))
        else {
            return;
        };
        let answer = if response.get("subtype").and_then(Value::as_str) == Some("success") {
            Ok(response.get("response").cloned().unwrap_or(Value::Null))
        } else {
            Err(response
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Claude Code refused the request.")
                .to_string())
        };
        let _ = sender.send(answer);
    }

    pub fn result_error(&self) -> Option<String> {
        self.result_error.lock().ok()?.clone()
    }

    fn closed_reason(&self) -> String {
        self.end_reason
            .lock()
            .map(|reason| reason.clone())
            .unwrap_or_else(|_| CLOSED.to_string())
    }

    fn fail_waiting(&self) {
        let reason = self.closed_reason();
        let Ok(mut waiting) = self.waiting.lock() else {
            return;
        };
        for (_, sender) in waiting.drain() {
            let _ = sender.send(Err(reason.clone()));
        }
    }

    pub fn write(&self, message: &Value) -> bool {
        let line = format!("{}\n", line_text(message));
        self.input
            .lock()
            .ok()
            .and_then(|input| input.as_ref().map(|sender| sender.send(line).is_ok()))
            .unwrap_or(false)
    }

    fn request(&self, request: Value) -> oneshot::Receiver<Answer> {
        let id = format!("openbot-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (sender, answer) = oneshot::channel();
        if let Ok(mut waiting) = self.waiting.lock() {
            waiting.insert(id.clone(), sender);
        }
        if *self.exited.borrow()
            || !self.write(&json!({
                "request_id": id,
                "type": "control_request",
                "request": request,
            }))
        {
            self.fail_waiting();
        }
        answer
    }

    pub async fn control(&self, request: Value) -> Result<Value, Failure> {
        answered(self.request(request))
            .await
            .map_err(Failure::plain)
    }

    pub async fn initialized(&self) -> Result<Value, Failure> {
        let mut ready = self.initialized.subscribe();
        let answer = match ready.wait_for(Option::is_some).await {
            Ok(answer) => answer.clone(),
            Err(_) => None,
        };
        answer
            .unwrap_or_else(|| Err(CLOSED.to_string()))
            .map_err(Failure::plain)
    }

    pub fn stderr_text(&self) -> String {
        self.stderr
            .lock()
            .map(|kept| String::from_utf8_lossy(&kept).into_owned())
            .unwrap_or_default()
    }

    pub fn end_input(&self) {
        if let Ok(mut input) = self.input.lock() {
            input.take();
        }
    }

    async fn exits_within(&self, limit: Duration) -> bool {
        let mut exited = self.exited.subscribe();
        timeout(limit, exited.wait_for(|ended| *ended))
            .await
            .is_ok()
    }

    pub async fn close(&self) {
        self.end_input();
        self.fail_waiting();
        let Some(pid) = self.pid else { return };
        if self.exits_within(INPUT_GRACE).await {
            return;
        }
        end_process_tree(pid, false).await;
        if self.exits_within(TERMINATE_GRACE).await {
            return;
        }
        end_process_tree(pid, true).await;
        self.exits_within(TERMINATE_GRACE).await;
    }
}
