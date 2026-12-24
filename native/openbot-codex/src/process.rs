use crate::codex::Codex;
use crate::diagnostics::{LastRecords, Splitter};
use crate::failure::Failure;
use crate::schema::{is_rpc_message, js_trim};
use crate::{group, lock};
use serde_json::Value;
use std::collections::BTreeMap;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time;

const LINE_LIMIT_BYTES: usize = 256 * 1024 * 1024;
const REUSED_LINE_BYTES: usize = 1024 * 1024;
const LAST_OUTPUT_WAIT: Duration = Duration::from_millis(250);
const TERMINATE_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    #[cfg(windows)]
    pub verbatim_args: bool,
    pub environment: BTreeMap<String, String>,
}

impl Launch {
    pub fn command(&self, args: &[String]) -> Command {
        let mut command = Command::new(&self.command);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(windows)]
        if self.verbatim_args {
            for arg in args {
                command.raw_arg(arg);
            }
            return command;
        }
        command.args(args);
        command
    }
}

pub struct Process {
    pub pid: Option<u32>,
    stdin: mpsc::UnboundedSender<String>,
    writer: Option<JoinHandle<Option<ChildStdin>>>,
    ended: watch::Receiver<bool>,
}

impl Process {
    pub fn start(launch: &Launch, codex: &Arc<Codex>) -> Result<Self, Failure> {
        let mut command = launch.command(&launch.args);
        command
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
        let mut child = command
            .spawn()
            .map_err(|error| Failure::spawn(&launch.command, &error))?;
        let (stdin, lines) = mpsc::unbounded_channel();
        let (end, ended) = watch::channel(false);
        let pid = child.id();
        let writer = child
            .stdin
            .take()
            .map(|pipe| tokio::spawn(write_lines(codex.clone(), pipe, lines)));
        tokio::spawn(watch_child(codex.clone(), child, pid, end));
        Ok(Process {
            pid,
            stdin,
            writer,
            ended,
        })
    }

    pub fn write(&self, message: &Value) {
        let _ = self.stdin.send(format!("{message}\n"));
    }

    pub fn end(self) -> watch::Receiver<bool> {
        let ended = self.ended.clone();
        tokio::spawn(async move {
            let Process {
                pid,
                stdin,
                writer,
                ended,
            } = self;
            drop(stdin);
            let pipe = match writer {
                Some(writer) => time::timeout(LAST_OUTPUT_WAIT, writer).await.ok(),
                None => None,
            };
            group::terminate(pid).await;
            drop(pipe);
            if !is_ended(ended.clone(), TERMINATE_WAIT).await {
                group::kill(pid).await;
            }
        });
        ended
    }
}

async fn is_ended(mut ended: watch::Receiver<bool>, wait: Duration) -> bool {
    let end = ended.wait_for(|ended| *ended);
    matches!(time::timeout(wait, end).await, Ok(Ok(_)))
}

async fn write_lines(
    codex: Arc<Codex>,
    mut stdin: ChildStdin,
    mut lines: mpsc::UnboundedReceiver<String>,
) -> Option<ChildStdin> {
    while let Some(line) = lines.recv().await {
        if let Err(error) = stdin.write_all(line.as_bytes()).await {
            time::sleep(LAST_OUTPUT_WAIT * 2).await;
            codex.process_failed(Failure::plain(error.to_string()));
            return None;
        }
    }
    Some(stdin)
}

async fn watch_child(
    codex: Arc<Codex>,
    mut child: Child,
    pid: Option<u32>,
    ended: watch::Sender<bool>,
) {
    let records = Arc::new(Mutex::new(LastRecords::default()));
    let stdout = child
        .stdout
        .take()
        .map(|pipe| tokio::spawn(read_messages(codex.clone(), pipe)));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| tokio::spawn(read_diagnostics(codex.clone(), pipe, records.clone())));
    let status = child.wait().await;
    let last_output = async {
        for reader in [stdout, stderr].into_iter().flatten() {
            let _ = reader.await;
        }
    };
    let _ = time::timeout(LAST_OUTPUT_WAIT, last_output).await;
    codex.process_failed(match status {
        Ok(status) => exit_failure(status, lock(&records).exit_detail()),
        Err(error) => Failure::plain(error.to_string()),
    });
    group::end_remaining(pid).await;
    ended.send_replace(true);
}

fn exit_failure(status: ExitStatus, detail: Option<String>) -> Failure {
    if let Some(signal) = signal_name(status) {
        return Failure::plain(format!("Codex App Server exited with signal {signal}."));
    }
    #[cfg(windows)]
    let code = status.code().map(|code| code as u32);
    #[cfg(not(windows))]
    let code = status.code();
    match code {
        Some(0) => Failure::plain("Codex App Server exited with code 0."),
        Some(code) => Failure::exit(format!("Codex App Server exited with code {code}."), detail),
        None => Failure::exit(
            "Codex App Server exited with code unknown.".to_owned(),
            detail,
        ),
    }
}

#[cfg(unix)]
fn signal_name(status: ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    let signal = status.signal()?;
    let names = [
        (libc::SIGHUP, "SIGHUP"),
        (libc::SIGINT, "SIGINT"),
        (libc::SIGQUIT, "SIGQUIT"),
        (libc::SIGILL, "SIGILL"),
        (libc::SIGTRAP, "SIGTRAP"),
        (libc::SIGABRT, "SIGABRT"),
        (libc::SIGBUS, "SIGBUS"),
        (libc::SIGFPE, "SIGFPE"),
        (libc::SIGKILL, "SIGKILL"),
        (libc::SIGUSR1, "SIGUSR1"),
        (libc::SIGSEGV, "SIGSEGV"),
        (libc::SIGUSR2, "SIGUSR2"),
        (libc::SIGPIPE, "SIGPIPE"),
        (libc::SIGALRM, "SIGALRM"),
        (libc::SIGTERM, "SIGTERM"),
        (libc::SIGXCPU, "SIGXCPU"),
        (libc::SIGXFSZ, "SIGXFSZ"),
        (libc::SIGVTALRM, "SIGVTALRM"),
        (libc::SIGPROF, "SIGPROF"),
        (libc::SIGIO, "SIGIO"),
        (libc::SIGSYS, "SIGSYS"),
    ];
    let known = names.iter().find(|(number, _)| *number == signal);
    Some(known.map_or_else(|| signal.to_string(), |(_, name)| (*name).to_owned()))
}

#[cfg(not(unix))]
fn signal_name(_: ExitStatus) -> Option<String> {
    None
}

enum Line {
    Complete,
    TooLong,
    End,
}

async fn next_line(reader: &mut BufReader<ChildStdout>, line: &mut Vec<u8>) -> Line {
    if line.capacity() > REUSED_LINE_BYTES {
        *line = Vec::new();
    }
    line.clear();
    let mut limited = reader.take(LINE_LIMIT_BYTES as u64 + 1);
    let read = limited.read_until(b'\n', line).await;
    if line.last() == Some(&b'\n') {
        return Line::Complete;
    }
    if read.is_ok() && line.len() > LINE_LIMIT_BYTES {
        return Line::TooLong;
    }
    Line::End
}

fn decode_message(line: &str) -> Result<Value, Failure> {
    let invalid = |error: String| Failure::plain(format!("Codex protocol error: Error: {error}"));
    let message = serde_json::from_str(line)
        .map_err(|error| invalid(format!("Invalid JSONL from Codex App Server: {error}")))?;
    if is_rpc_message(&message) {
        Ok(message)
    } else {
        Err(invalid(
            "Invalid JSON-RPC message from Codex App Server.".to_owned(),
        ))
    }
}

async fn read_messages(codex: Arc<Codex>, stdout: ChildStdout) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        let failure = match next_line(&mut reader, &mut line).await {
            Line::End => return,
            Line::TooLong => Failure::known("tooLarge"),
            Line::Complete => {
                let text = String::from_utf8_lossy(&line);
                let text = js_trim(&text);
                if text.is_empty() {
                    continue;
                }
                match decode_message(text) {
                    Ok(message) => {
                        codex.receive(message);
                        continue;
                    }
                    Err(failure) => failure,
                }
            }
        };
        codex.process_failed(failure);
        return;
    }
}

async fn read_diagnostics(
    codex: Arc<Codex>,
    mut stderr: ChildStderr,
    last: Arc<Mutex<LastRecords>>,
) {
    let mut splitter = Splitter::default();
    let mut buffer = [0u8; 8192];
    loop {
        let count = stderr.read(&mut buffer).await.unwrap_or(0);
        let records = if count == 0 {
            splitter.flush()
        } else {
            splitter.push(&buffer[..count])
        };
        for record in records {
            lock(&last).note(&record);
            codex.diagnostic(&record);
        }
        if count == 0 {
            return;
        }
    }
}
