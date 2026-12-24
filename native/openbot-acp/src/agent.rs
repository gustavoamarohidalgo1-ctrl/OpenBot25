use crate::base::{
    FRAME_REFUSED, Fault, Outcome, Rec, Settled, now_ms, owned_text, read_envelope, read_json,
    strings_of, text_of, within,
};
use crate::client::Client;
use crate::diagnostics::DiagSplitter;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::process::Stdio;
use std::rc::{Rc, Weak};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::task::spawn_local;

const LINE_LIMIT_BYTES: usize = 256 * 1024 * 1024;
const LINE_LIMIT_MIB: usize = 256;
const END_WAIT_MS: f64 = 2000.0;
const DRAIN_MS: f64 = 1000.0;
const ANSWER_HOLD_MS: f64 = 10.0;
const CLOSED: &str = "ACP connection closed";
pub const NOT_RUNNING: &str = "ACP client is not running.";

#[derive(Clone)]
pub struct End {
    pub ending: String,
    pub detail: Option<String>,
}

pub struct Agent {
    client: Weak<Client>,
    pub main: bool,
    pub key: u64,
    process: RefCell<Option<Rc<Process>>>,
    connection: RefCell<Option<Rc<Connection>>>,
    ended: RefCell<Option<Settled<End>>>,
    stopping: Cell<bool>,
    pub last_output_at: Cell<f64>,
    pub permission_requests: RefCell<Vec<(Value, String)>>,
}

struct Process {
    pid: Option<u32>,
    exited: Settled<()>,
    during_stop: Cell<bool>,
    input: RefCell<Option<mpsc::UnboundedSender<String>>>,
}

pub struct Connection {
    pub id: u64,
    client: Weak<Client>,
    agent: Weak<Agent>,
    process: Rc<Process>,
    next: Cell<u64>,
    pending: RefCell<HashMap<u64, Pending>>,
    held_answers: RefCell<Vec<(Settled<Outcome<Value>>, Outcome<Value>)>>,
    held_until: Cell<f64>,
    closed: RefCell<Option<Fault>>,
}

struct Pending {
    answer: Settled<Outcome<Value>>,
    prompt: bool,
}

struct Waiting<'a>(&'a Connection, u64);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.pending.borrow_mut().remove(&self.1);
    }
}

fn next_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn is_closed(fault: &Fault) -> bool {
    fault.message == CLOSED || fault.message == NOT_RUNNING
}

fn spawn_failure(command: &str, error: &std::io::Error) -> String {
    let code = match error.kind() {
        std::io::ErrorKind::NotFound => "ENOENT".to_owned(),
        std::io::ErrorKind::PermissionDenied => "EACCES".to_owned(),
        _ => error
            .raw_os_error()
            .map_or_else(|| "UNKNOWN".to_owned(), |code| format!("errno {code}")),
    };
    format!("spawn {command} {code}")
}

#[cfg(unix)]
fn signal_group(pid: u32, signal: i32) {
    unsafe {
        if libc::kill(-(pid as i32), signal) != 0 {
            libc::kill(pid as i32, signal);
        }
    }
}

#[cfg(windows)]
async fn windows_kill_tree(pid: u32) {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let taskkill = format!("{root}\\System32\\taskkill.exe");
    let _ = Command::new(taskkill)
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

fn signal_name(number: i32) -> String {
    const NAMES: [(i32, &str); 14] = [
        (1, "SIGHUP"),
        (2, "SIGINT"),
        (3, "SIGQUIT"),
        (4, "SIGILL"),
        (5, "SIGTRAP"),
        (6, "SIGABRT"),
        (8, "SIGFPE"),
        (9, "SIGKILL"),
        (11, "SIGSEGV"),
        (13, "SIGPIPE"),
        (14, "SIGALRM"),
        (15, "SIGTERM"),
        (24, "SIGXCPU"),
        (25, "SIGXFSZ"),
    ];
    if number == if cfg!(target_os = "macos") { 10 } else { 7 } {
        return "SIGBUS".to_owned();
    }
    NAMES
        .iter()
        .find(|(code, _)| *code == number)
        .map_or_else(|| number.to_string(), |(_, name)| (*name).to_owned())
}

fn crash_line(text: &str) -> bool {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(?:F[0-9]{4} [0-9]{2}:[0-9]{2}:[0-9]{2}|FATAL ERROR:|Fatal Python error:|\*\*\* SIG[A-Z]+ .*received)")
            .expect("valid pattern")
    });
    PATTERN.is_match(text)
}

fn command_of(target: &Value) -> Command {
    let mut command = Command::new(text_of(target, "command").unwrap_or(""));
    #[cfg(windows)]
    if crate::base::flag_of(target, "windowsVerbatimArguments") {
        for argument in strings_of(target, "args") {
            command.raw_arg(argument);
        }
    } else {
        command.args(strings_of(target, "args"));
    }
    #[cfg(not(windows))]
    command.args(strings_of(target, "args"));
    let env = target
        .get("env")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    command
        .env_clear()
        .envs(env.iter().filter_map(|(name, value)| {
            value.as_str().map(|text| (name.clone(), text.to_owned()))
        }));
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    command
}

impl Agent {
    pub fn new(client: &Rc<Client>, main: bool) -> Rc<Self> {
        let agent = Rc::new(Agent {
            client: Rc::downgrade(client),
            main,
            key: next_id(),
            process: RefCell::default(),
            connection: RefCell::default(),
            ended: RefCell::default(),
            stopping: Cell::new(false),
            last_output_at: Cell::new(0.0),
            permission_requests: RefCell::default(),
        });
        let mut agents = client.agents.borrow_mut();
        agents.retain(|_, held| held.strong_count() > 0);
        agents.insert(agent.key, Rc::downgrade(&agent));
        agent
    }
    pub fn running(&self) -> bool {
        !self.stopping.get()
            && self
                .process
                .borrow()
                .as_ref()
                .is_some_and(|process| process.exited.peek().is_none())
    }
    pub fn ended(&self) -> Option<Settled<End>> {
        self.ended.borrow().clone()
    }
    pub fn connection(&self) -> Option<Rc<Connection>> {
        self.connection.borrow().clone()
    }
    pub fn require(&self) -> Outcome<Rc<Connection>> {
        self.connection()
            .ok_or_else(|| Fault::text("ACP connection is not running."))
    }
    pub fn start(self: &Rc<Self>, target: &Value) {
        if self.running() {
            return;
        }
        self.stopping.set(false);
        self.last_output_at.set(now_ms());
        let Some(client) = self.client.upgrade() else {
            return;
        };
        let ended = Settled::new();
        *self.ended.borrow_mut() = Some(ended.clone());
        let program = text_of(target, "command").unwrap_or("").to_owned();
        let spawned = command_of(target)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let temp = owned_text(target, "temp");
        let release_temp = move |client: &Client| {
            if let Some(path) = temp {
                client.link.tell("releaseTemp", json!({ "path": path }));
            }
        };
        let (input, mut lines) = mpsc::unbounded_channel::<String>();
        let process = Rc::new(Process {
            pid: spawned.as_ref().ok().and_then(tokio::process::Child::id),
            exited: Settled::new(),
            during_stop: Cell::new(false),
            input: RefCell::new(Some(input)),
        });
        let connection = Rc::new(Connection {
            id: next_id(),
            client: self.client.clone(),
            agent: Rc::downgrade(self),
            process: process.clone(),
            next: Cell::new(0),
            pending: RefCell::default(),
            held_answers: RefCell::default(),
            held_until: Cell::default(),
            closed: RefCell::new(None),
        });
        *self.process.borrow_mut() = Some(process.clone());
        *self.connection.borrow_mut() = Some(connection.clone());
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                let message = spawn_failure(&program, &error);
                process.exited.done(());
                ended.done(End {
                    ending: "it could not start".to_owned(),
                    detail: Some(message.clone()),
                });
                connection.close(Fault::text(CLOSED));
                release_temp(&client);
                let agent = self.clone();
                spawn_local(async move { agent.exit(Fault::text(message), &process).await });
                return;
            }
        };
        let begun = now_ms();
        let facts = json!({ "provider": client.provider(), "command": client.command_name(), "pid": process.pid });
        client
            .link
            .log("info", "An ACP agent process started.", facts.clone());
        client
            .link
            .tell("process", json!({ "pid": process.pid, "running": true }));
        if let Some(mut stdin) = child.stdin.take() {
            spawn_local(async move {
                while let Some(line) = lines.recv().await {
                    if stdin.write_all(line.as_bytes()).await.is_err()
                        || stdin.flush().await.is_err()
                    {
                        break;
                    }
                }
            });
        }
        let details = Rc::new(RefCell::new([None::<String>, None, None]));
        let mut readers = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            readers.push(spawn_local(connection.clone().read(
                stdout,
                begun,
                facts.clone(),
            )));
        }
        if let Some(stderr) = child.stderr.take() {
            readers.push(spawn_local(self.clone().read_diagnostics(
                stderr,
                process.clone(),
                details.clone(),
            )));
        }
        let (agent, running) = (self.clone(), connection.clone());
        spawn_local(async move {
            let status = child.wait().await.ok();
            process.exited.done(());
            client
                .link
                .tell("process", json!({ "pid": process.pid, "running": false }));
            process.input.borrow_mut().take();
            #[cfg(unix)]
            let signal = status
                .and_then(|status| std::os::unix::process::ExitStatusExt::signal(&status))
                .map(signal_name);
            #[cfg(not(unix))]
            let signal: Option<String> = None;
            let code = status.and_then(|status| status.code());
            let failure = match &signal {
                Some(signal) => format!("signal {signal}"),
                None => format!(
                    "code {}",
                    code.map_or_else(|| "unknown".to_owned(), |code| code.to_string())
                ),
            };
            #[cfg(unix)]
            if let Some(pid) = process.pid {
                signal_group(pid, libc::SIGTERM);
                spawn_local(async move {
                    crate::base::sleep_ms(END_WAIT_MS).await;
                    unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
                });
            }
            let drained = async {
                for reader in readers {
                    let _ = reader.await;
                }
            };
            within(DRAIN_MS, drained).await;
            let ending = match &signal {
                Some(signal) => format!("signal {signal}"),
                None => format!(
                    "exit code {}",
                    code.map_or_else(|| "unknown".to_owned(), |code| code.to_string())
                ),
            };
            client.link.log(
                "info",
                "An ACP agent process ended.",
                crate::base::merged(
                    facts,
                    json!({ "code": code, "signal": signal, "durationMs": now_ms() - begun }),
                ),
            );
            let detail = details.borrow().iter().flatten().next().cloned();
            ended.done(End { ending, detail });
            running.close(Fault::text(CLOSED));
            release_temp(&client);
            agent
                .exit(
                    Fault::text(format!("ACP process exited with {failure}.")),
                    &process,
                )
                .await;
        });
    }
    async fn read_diagnostics(
        self: Rc<Self>,
        mut stderr: tokio::process::ChildStderr,
        process: Rc<Process>,
        details: Rc<RefCell<[Option<String>; 3]>>,
    ) {
        let Some(client) = self.client.upgrade() else {
            return;
        };
        let mut splitter = DiagSplitter::new(64 * 1024);
        let mut buffer = [0u8; 8192];
        let mut held: Vec<u8> = Vec::new();
        loop {
            let count = stderr.read(&mut buffer).await.unwrap_or(0);
            let mut records = Vec::new();
            if count == 0 {
                splitter.push(&String::from_utf8_lossy(&held), &mut records);
                splitter.flush(&mut records);
            } else {
                self.last_output_at.set(now_ms());
                held.extend_from_slice(&buffer[..count]);
                let whole = match std::str::from_utf8(&held) {
                    Ok(_) => held.len(),
                    Err(error) if error.error_len().is_none() => error.valid_up_to(),
                    Err(_) => held.len(),
                };
                let text: Vec<u8> = held.drain(..whole).collect();
                splitter.push(&String::from_utf8_lossy(&text), &mut records);
            }
            for text in records {
                let answer = client.diagnostic(&text, process.during_stop.get()).await;
                let mut kept = details.borrow_mut();
                if kept[0].is_none() && crash_line(&text) {
                    kept[0] = Some(text.clone());
                }
                if kept[1].is_none() && crate::base::flag_of(&answer, "cause") {
                    kept[1] = Some(text.clone());
                }
                kept[2] = Some(text);
            }
            if count == 0 {
                return;
            }
        }
    }
    async fn exit(self: &Rc<Self>, fault: Fault, process: &Rc<Process>) {
        let current = self
            .process
            .borrow()
            .as_ref()
            .is_some_and(|held| Rc::ptr_eq(held, process));
        if !current {
            return;
        }
        self.process.borrow_mut().take();
        if self.stopping.get() {
            return;
        }
        if let Some(client) = self.client.upgrade() {
            client.agent_exited(self, fault).await;
        }
    }
    pub fn begin_stop(&self) -> impl Future<Output = ()> + 'static {
        self.stopping.set(true);
        let process = self.process.borrow_mut().take();
        self.connection.borrow_mut().take();
        if let Some(process) = process
            .as_ref()
            .filter(|process| process.exited.peek().is_none())
        {
            process.during_stop.set(true);
        }
        async move {
            if let Some(process) = process {
                process.end().await;
            }
        }
    }
    pub async fn stop(&self) {
        self.begin_stop().await;
    }
    pub async fn explain_end(
        &self,
        fault: Fault,
        ended: Option<Settled<End>>,
        always: bool,
    ) -> Fault {
        let Some(ended) = ended else { return fault };
        if self.stopping.get() || (!always && !is_closed(&fault)) {
            return fault;
        }
        let Some(end) = within(END_WAIT_MS, ended.wait()).await else {
            return fault;
        };
        let Some(client) = self.client.upgrade() else {
            return fault;
        };
        Fault::new(
            "processExit",
            format!(
                "{} stopped before it answered ({}).",
                client.label(),
                end.ending
            ),
        )
        .with(json!({ "detail": end.detail, "cause": fault.wire() }))
    }
    pub async fn explain_close(&self, fault: Fault) -> Fault {
        if self.ended().is_none() || self.stopping.get() || !is_closed(&fault) {
            return fault;
        }
        let Some(client) = self.client.upgrade() else {
            return fault;
        };
        let message = client.t_label("error.provider.acpProcessStopped");
        Fault::new("processExit", message).with(json!({ "detail": null, "cause": fault.wire() }))
    }
}

pub async fn run_command(target: &Value, timeout_ms: f64) -> Outcome<()> {
    let mut child = command_of(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| {
            Fault::text(spawn_failure(
                text_of(target, "command").unwrap_or(""),
                &error,
            ))
        })?;
    match within(timeout_ms, child.wait()).await {
        Some(Ok(status)) if status.success() => Ok(()),
        _ => Err(Fault::text(format!(
            "Command failed: {}",
            text_of(target, "command").unwrap_or("")
        ))),
    }
}

impl Process {
    async fn end(&self) {
        self.input.borrow_mut().take();
        let Some(pid) = self.pid else { return };
        if self.exited.peek().is_some() {
            return;
        }
        #[cfg(windows)]
        {
            windows_kill_tree(pid).await;
            let _ = within(END_WAIT_MS, self.exited.wait()).await;
        }
        #[cfg(unix)]
        {
            signal_group(pid, libc::SIGTERM);
            if within(END_WAIT_MS, self.exited.wait()).await.is_none() {
                signal_group(pid, libc::SIGKILL);
                self.exited.wait().await;
            }
        }
    }
}

impl Connection {
    fn close(&self, fault: Fault) {
        if self.closed.borrow().is_some() {
            return;
        }
        *self.closed.borrow_mut() = Some(fault.clone());
        self.release_answers();
        let waiting: Vec<_> = self
            .pending
            .borrow_mut()
            .drain()
            .map(|(_, pending)| pending)
            .collect();
        for pending in waiting {
            pending.answer.done(Err(fault.clone()));
        }
    }
    fn write(&self, message: &Value) -> Outcome<()> {
        if let Some(fault) = self.closed.borrow().as_ref() {
            return Err(fault.clone());
        }
        if let Some(input) = self.process.input.borrow().as_ref() {
            let _ = input.send(format!("{message}\n"));
        }
        Ok(())
    }
    pub fn notify(&self, method: &str, params: Value) -> Outcome<()> {
        self.write(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }
    pub fn begin(&self, method: &str, params: Value) -> Outcome<Settled<Outcome<Value>>> {
        let id = self.next.replace(self.next.get() + 1);
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let answer = Settled::new();
        self.pending.borrow_mut().insert(
            id,
            Pending {
                answer: answer.clone(),
                prompt: method == "session/prompt",
            },
        );
        Ok(answer)
    }
    pub async fn request(&self, method: &str, params: Value) -> Outcome<Value> {
        let id = self.next.replace(self.next.get() + 1);
        let answer = Settled::new();
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        self.pending.borrow_mut().insert(
            id,
            Pending {
                answer: answer.clone(),
                prompt: false,
            },
        );
        let _waiting = Waiting(self, id);
        answer.wait().await
    }
    pub async fn request_record(&self, method: &str, params: Value) -> Outcome<Value> {
        Ok(match self.request(method, params).await? {
            Value::Null => Value::Object(Rec::new()),
            other => other,
        })
    }
    pub fn same(&self, other: &Connection) -> bool {
        std::ptr::eq(self, other)
    }
    async fn read(self: Rc<Self>, stdout: tokio::process::ChildStdout, begun: f64, facts: Value) {
        let mut reader = BufReader::with_capacity(64 * 1024, stdout);
        let mut line: Vec<u8> = Vec::new();
        let mut first = true;
        let mut too_long = false;
        loop {
            if !self.held_answers.borrow().is_empty() && !reader.buffer().contains(&b'\n') {
                let left = self.held_until.get() - now_ms();
                if left <= 0.0 || within(left, reader.fill_buf()).await.is_none() {
                    self.release_answers();
                }
            }
            let taken = {
                let available = match reader.fill_buf().await {
                    Ok([]) | Err(_) => break,
                    Ok(available) => available,
                };
                let end = available.iter().position(|byte| *byte == b'\n');
                line.extend_from_slice(&available[..end.unwrap_or(available.len())]);
                (end.map_or(available.len(), |at| at + 1), end.is_some())
            };
            reader.consume(taken.0);
            let (Some(client), Some(agent)) = (self.client.upgrade(), self.agent.upgrade()) else {
                return;
            };
            agent.last_output_at.set(now_ms());
            if std::mem::take(&mut first) {
                client.link.log(
                    "info",
                    "An ACP agent process wrote its first output.",
                    crate::base::merged(facts.clone(), json!({ "durationMs": now_ms() - begun })),
                );
            }
            if line.len() > LINE_LIMIT_BYTES {
                too_long = true;
                break;
            }
            if !taken.1 {
                continue;
            }
            self.read_line(&client, &agent, &line).await;
            line.clear();
        }
        if !too_long
            && !line.is_empty()
            && let (Some(client), Some(agent)) = (self.client.upgrade(), self.agent.upgrade())
        {
            self.read_line(&client, &agent, &line).await;
        }
        if too_long
            && let (Some(client), Some(agent)) = (self.client.upgrade(), self.agent.upgrade())
        {
            let params = json!({ "provider": client.label(), "limit": LINE_LIMIT_MIB });
            let fault = Fault::text(client.t("error.provider.messageTooLarge", params));
            self.close(fault.clone());
            agent.exit(fault, &self.process).await;
            self.process.end().await;
            return;
        }
        self.close(Fault::text(CLOSED));
    }
    fn release_answers(&self) {
        for (waiting, answer) in self.held_answers.take() {
            waiting.done(answer);
        }
    }
    async fn read_line(self: &Rc<Self>, client: &Rc<Client>, agent: &Rc<Agent>, line: &[u8]) {
        match read_json(line) {
            Some(message) if message.is_object() => self.receive(client, agent, message).await,
            Some(_) => {}
            None => self.refuse(client, line),
        }
    }
    fn refuse(&self, client: &Client, line: &[u8]) {
        let Some(envelope) = read_envelope(line) else {
            return;
        };
        let method = text_of(&envelope, "method");
        client.warn(
            "An ACP agent sent a frame that OpenBot ignored.",
            json!({ "method": method }),
        );
        let fault = Fault::text(FRAME_REFUSED);
        match (method, envelope.get("id")) {
            (Some(_), Some(id)) => {
                let _ = self
                    .write(&json!({ "jsonrpc": "2.0", "id": id, "error": error_answer(&fault) }));
            }
            (None, Some(id)) => {
                if let Some(pending) = id
                    .as_u64()
                    .and_then(|id| self.pending.borrow_mut().remove(&id))
                {
                    pending.answer.done(Err(fault));
                }
            }
            _ => {}
        }
    }
    async fn receive(self: &Rc<Self>, client: &Rc<Client>, agent: &Rc<Agent>, message: Value) {
        client.peek(agent, &message).await;
        let method = owned_text(&message, "method");
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match (method, id) {
            (Some(method), Some(id)) => {
                let connection = self.clone();
                let client = client.clone();
                let agent = agent.clone();
                spawn_local(async move {
                    let answer = match client.agent_request(&agent, &method, params).await {
                        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                        Err(fault) => {
                            json!({ "jsonrpc": "2.0", "id": id, "error": error_answer(&fault) })
                        }
                    };
                    let _ = connection.write(&answer);
                });
            }
            (Some(method), None) => {
                if method == "session/update" {
                    client.session_update(&params).await;
                } else if method != "$/cancel_request" {
                    client.agent_notification(&method, &params).await;
                }
            }
            (None, Some(id)) => {
                let pending = id
                    .as_u64()
                    .and_then(|id| self.pending.borrow_mut().remove(&id));
                if let Some(pending) = pending {
                    let answer = match message.get("error").filter(|error| !error.is_null()) {
                        Some(error) if message.get("result").is_none() => Err(Fault::rpc(
                            error.get("code").and_then(Value::as_i64).unwrap_or(0),
                            owned_text(error, "message").unwrap_or_default(),
                            error.get("data").cloned(),
                        )),
                        _ => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    if pending.prompt && client.reads_after_answer() {
                        self.held_until.set(now_ms() + ANSWER_HOLD_MS);
                        self.held_answers
                            .borrow_mut()
                            .push((pending.answer, answer));
                    } else {
                        pending.answer.done(answer);
                    }
                }
            }
            (None, None) => {}
        }
    }
}

fn error_answer(fault: &Fault) -> Value {
    if fault.is_rpc() {
        let mut answer = json!({ "code": fault.code, "message": fault.message });
        if let (Some(data), Some(fields)) = (&fault.data, answer.as_object_mut()) {
            fields.insert("data".to_owned(), data.clone());
        }
        return answer;
    }
    json!({ "code": -32603, "message": "Internal error", "data": { "details": fault.message } })
}
