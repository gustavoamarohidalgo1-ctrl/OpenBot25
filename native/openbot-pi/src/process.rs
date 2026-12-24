use crate::diagnostics::{DiagSplitter, extension_failure};
use crate::protocol::{Answer, Failure, Output, failure};
use crate::values::{Record, flag, parse_json, text, utf16_length, uuid};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::timeout;

pub const REQUEST_LIMIT: Duration = Duration::from_secs(30);
const RECORD_LIMIT_BYTES: usize = 256 * 1024 * 1024;
const GROUP_GRACE: Duration = Duration::from_secs(2);
const INPUT_GRACE: Duration = Duration::from_secs(1);
const INVALID_RECORD: &str = "Pi returned an invalid RPC record.";

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub command: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub windows_verbatim_arguments: bool,
}

#[derive(Clone, Deserialize)]
pub struct Spawn {
    pub target: Target,
    pub cwd: String,
    pub env: HashMap<String, String>,
}

pub enum ProcessEvent {
    Record(Value),
    Diagnostic(String),
    Skipped(usize),
    Closed(Failure),
}

pub type Listener = Arc<dyn Fn(&Arc<Process>, ProcessEvent) + Send + Sync>;
type OnReply = Box<dyn FnOnce(&Answer) + Send>;

struct Waiting {
    reply: oneshot::Sender<Answer>,
    on_reply: OnReply,
}

pub struct Process {
    group: Option<u32>,
    input: Mutex<Option<mpsc::UnboundedSender<String>>>,
    waiting: Mutex<HashMap<String, Waiting>>,
    extension_error: Mutex<Option<String>>,
    stopping: AtomicBool,
    ended: AtomicBool,
    closed: watch::Sender<bool>,
}

pub fn command(spawn: &Spawn) -> Command {
    let target = &spawn.target;
    let mut command = Command::new(&target.command);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        if target.windows_verbatim_arguments {
            for argument in &target.args {
                command.raw_arg(argument);
            }
        } else {
            command.args(&target.args);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = target.windows_verbatim_arguments;
        command.args(&target.args);
    }
    command
        .env_clear()
        .envs(&spawn.env)
        .current_dir(&spawn.cwd)
        .kill_on_drop(true);
    command
}

pub fn spawn_failure(command: &str, error: &std::io::Error) -> Failure {
    let code = match error.kind() {
        std::io::ErrorKind::NotFound => "ENOENT".to_string(),
        std::io::ErrorKind::PermissionDenied => "EACCES".to_string(),
        _ => error.to_string(),
    };
    failure("failed", format!("spawn {command} {code}"))
}

#[cfg(unix)]
fn signal_group(group: Option<u32>, signal: i32) -> bool {
    group.is_some_and(|group| unsafe { libc::kill(-(group as i32), signal) } == 0)
}

pub async fn kill_windows_tree(group: Option<u32>) {
    if let Some(group) = group {
        let _ = Command::new("taskkill")
            .args(["/PID", &group.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

fn report_group(output: &Output, group: Option<u32>, running: bool) {
    if let Some(pid) = group {
        output.event("processGroup", json!({ "pid": pid, "running": running }));
    }
}

async fn end_group(group: Option<u32>) {
    #[cfg(unix)]
    if signal_group(group, libc::SIGTERM) {
        tokio::time::sleep(GROUP_GRACE).await;
        signal_group(group, libc::SIGKILL);
    }
    #[cfg(windows)]
    kill_windows_tree(group).await;
}

#[cfg(unix)]
fn exit_detail(status: &ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    const NAMES: [(i32, &str); 12] = [
        (libc::SIGHUP, "SIGHUP"),
        (libc::SIGINT, "SIGINT"),
        (libc::SIGQUIT, "SIGQUIT"),
        (libc::SIGILL, "SIGILL"),
        (libc::SIGTRAP, "SIGTRAP"),
        (libc::SIGABRT, "SIGABRT"),
        (libc::SIGBUS, "SIGBUS"),
        (libc::SIGFPE, "SIGFPE"),
        (libc::SIGKILL, "SIGKILL"),
        (libc::SIGSEGV, "SIGSEGV"),
        (libc::SIGPIPE, "SIGPIPE"),
        (libc::SIGTERM, "SIGTERM"),
    ];
    match (status.signal(), status.code()) {
        (Some(signal), _) => NAMES
            .iter()
            .find(|(number, _)| *number == signal)
            .map_or_else(|| signal.to_string(), |(_, name)| name.to_string()),
        (None, Some(code)) => code.to_string(),
        (None, None) => "unknown".to_string(),
    }
}

#[cfg(not(unix))]
fn exit_detail(status: &ExitStatus) -> String {
    status
        .code()
        .map_or_else(|| "unknown".to_string(), |code| code.to_string())
}

async fn write_input(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<String>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
}

struct TextChunks {
    pending: Vec<u8>,
}

impl TextChunks {
    fn push(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let keep = match std::str::from_utf8(&self.pending) {
            Err(error) if error.error_len().is_none() => self.pending.len() - error.valid_up_to(),
            _ => 0,
        };
        let rest = self.pending.split_off(self.pending.len() - keep);
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending = rest;
        text
    }
}

impl Process {
    pub fn spawn(
        spawn: &Spawn,
        output: Output,
        listener: Listener,
    ) -> Result<Arc<Process>, Failure> {
        let mut command = command(spawn);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command
            .spawn()
            .map_err(|error| spawn_failure(&spawn.target.command, &error))?;
        let group = child.id();
        report_group(&output, group, true);
        let (input, lines) = mpsc::unbounded_channel();
        let process = Arc::new(Process {
            group,
            input: Mutex::new(Some(input)),
            waiting: Mutex::new(HashMap::new()),
            extension_error: Mutex::new(None),
            stopping: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            closed: watch::Sender::new(false),
        });
        if let Some(stdin) = child.stdin.take() {
            tokio::spawn(write_input(stdin, lines));
        }
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let reading = process.clone();
        let output_listener = listener.clone();
        let records = tokio::spawn(async move {
            if let Some(stdout) = stdout {
                reading.read_records(stdout, &output_listener).await;
            }
        });
        let reading = process.clone();
        let error_listener = listener.clone();
        let errors = tokio::spawn(async move {
            if let Some(stderr) = stderr {
                reading.read_diagnostics(stderr, &error_listener).await;
            }
        });
        let ending = process.clone();
        tokio::spawn(async move {
            let status = child.wait().await;
            tokio::spawn(async move {
                end_group(group).await;
                report_group(&output, group, false);
            });
            let _ = tokio::join!(records, errors);
            ending.close(ending.exit_failure(status), &listener);
        });
        Ok(process)
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    fn exit_failure(&self, status: std::io::Result<ExitStatus>) -> Failure {
        let status = match status {
            Ok(status) => status,
            Err(error) => return failure("closed", error.to_string()),
        };
        let extension_error = self.extension_error.lock().unwrap().clone();
        match extension_error {
            Some(detail) if status.code().is_some_and(|code| code != 0) => {
                failure("extensionFailed", detail)
            }
            _ => failure(
                "closed",
                format!("Pi process closed ({}).", exit_detail(&status)),
            ),
        }
    }

    fn close(self: &Arc<Self>, reason: Failure, listener: &Listener) {
        self.input.lock().unwrap().take();
        if !self.ended.swap(true, Ordering::SeqCst) {
            listener(self, ProcessEvent::Closed(reason.clone()));
        }
        let waiting: Vec<Waiting> = self
            .waiting
            .lock()
            .unwrap()
            .drain()
            .map(|(_, waiting)| waiting)
            .collect();
        for item in waiting {
            item.settle(Err(reason.clone()));
        }
        self.closed.send_replace(true);
    }

    async fn read_records(
        self: &Arc<Self>,
        mut stdout: impl AsyncRead + Unpin,
        listener: &Listener,
    ) {
        let mut buffer: Vec<u8> = Vec::with_capacity(64 * 1024);
        let mut skipped = false;
        loop {
            let scanned = buffer.len();
            match stdout.read_buf(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let mut start = 0;
            let mut from = scanned;
            while let Some(length) = buffer[from..].iter().position(|byte| *byte == b'\n') {
                let end = from + length;
                if end - start > RECORD_LIMIT_BYTES {
                    return self.refuse_output(listener).await;
                }
                self.read_line(
                    &String::from_utf8_lossy(&buffer[start..end]),
                    &mut skipped,
                    listener,
                );
                start = end + 1;
                from = start;
            }
            buffer.drain(..start);
            if buffer.len() > RECORD_LIMIT_BYTES {
                return self.refuse_output(listener).await;
            }
        }
    }

    async fn refuse_output(self: &Arc<Self>, listener: &Listener) {
        self.close(failure("failed", INVALID_RECORD), listener);
        end_group(self.group).await;
    }

    fn read_line(self: &Arc<Self>, line: &str, skipped: &mut bool, listener: &Listener) {
        let content = line.trim();
        if content.is_empty() {
            return;
        }
        let record = parse_json(content)
            .filter(|record| record.is_object() && text(record, "type").is_some());
        match record {
            None if !*skipped => {
                *skipped = true;
                listener(self, ProcessEvent::Skipped(utf16_length(line)));
            }
            None => {}
            Some(record) if text(&record, "type") == Some("response") => self.answer(record),
            Some(record) => listener(self, ProcessEvent::Record(record)),
        }
    }

    fn answer(&self, mut record: Value) {
        let Some(waiting) =
            text(&record, "id").and_then(|id| self.waiting.lock().unwrap().remove(id))
        else {
            return;
        };
        waiting.settle(if flag(&record, "success") {
            Ok(match record["data"].take() {
                data @ Value::Object(_) => data,
                _ => Value::Object(Record::new()),
            })
        } else {
            Err(failure(
                "failed",
                text(&record, "error").unwrap_or("Pi request failed."),
            ))
        });
    }

    async fn read_diagnostics(
        self: &Arc<Self>,
        mut stderr: impl AsyncRead + Unpin,
        listener: &Listener,
    ) {
        let mut splitter = DiagSplitter::new();
        let mut decoder = TextChunks {
            pending: Vec::new(),
        };
        let mut buffer = [0u8; 8192];
        let report = |records: Vec<String>| {
            for record in records {
                let mut found = self.extension_error.lock().unwrap();
                *found = found.take().or_else(|| extension_failure(&record));
                drop(found);
                listener(self, ProcessEvent::Diagnostic(record));
            }
        };
        loop {
            let count = match stderr.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => count,
            };
            let mut records = Vec::new();
            splitter.push(&decoder.push(&buffer[..count]), &mut records);
            report(records);
        }
        let mut records = Vec::new();
        splitter.flush(&mut records);
        report(records);
    }

    pub fn send(&self, record: &Value) -> Result<(), Failure> {
        let input = self.input.lock().unwrap();
        input
            .as_ref()
            .and_then(|input| input.send(format!("{record}\n")).ok())
            .ok_or_else(|| failure("failed", "Pi is not running."))
    }

    pub async fn request(&self, command: Value, limit: Option<Duration>) -> Answer {
        self.request_then(command, limit, |_| {}).await
    }

    pub async fn request_then(
        &self,
        mut command: Value,
        limit: Option<Duration>,
        on_reply: impl FnOnce(&Answer) + Send + 'static,
    ) -> Answer {
        let id = uuid();
        let name = text(&command, "type").unwrap_or("").to_string();
        command["id"] = json!(id);
        let (reply, answer) = oneshot::channel();
        self.waiting.lock().unwrap().insert(
            id.clone(),
            Waiting {
                reply,
                on_reply: Box::new(on_reply),
            },
        );
        if let Err(error) = self.send(&command) {
            let unsent = self.waiting.lock().unwrap().remove(&id);
            if let Some(waiting) = unsent {
                waiting.settle(Err(error.clone()));
            }
            return Err(error);
        }
        let received = match limit {
            Some(limit) => match timeout(limit, answer).await {
                Ok(received) => received,
                Err(_) => {
                    self.waiting.lock().unwrap().remove(&id);
                    return Err(failure("timeout", name));
                }
            },
            None => answer.await,
        };
        received.unwrap_or_else(|_| Err(failure("failed", "Pi is not running.")))
    }

    pub async fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.input.lock().unwrap().take();
        let mut closed = self.closed.subscribe();
        #[cfg(windows)]
        {
            kill_windows_tree(self.group).await;
            let _ = timeout(GROUP_GRACE, closed.wait_for(|closed| *closed)).await;
        }
        #[cfg(unix)]
        {
            for (grace, signal) in [
                (INPUT_GRACE, libc::SIGTERM),
                (GROUP_GRACE, libc::SIGKILL),
                (GROUP_GRACE, libc::SIGKILL),
            ] {
                if timeout(grace, closed.wait_for(|closed| *closed))
                    .await
                    .is_ok()
                {
                    break;
                }
                signal_group(self.group, signal);
            }
            signal_group(self.group, libc::SIGKILL);
        }
    }
}

impl Waiting {
    fn settle(self, answer: Answer) {
        (self.on_reply)(&answer);
        let _ = self.reply.send(answer);
    }
}
