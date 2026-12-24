use crate::diagnostics::is_sandbox_failure;
use crate::failure::{Failure, Outcome};
use crate::history::Histories;
use crate::output::Output;
use crate::process::{Launch, Process};
use crate::sandbox::{Probe, probe};
use crate::schema::{TurnKey, is_request_id, nested_text, text, wire_params};
use crate::turns::{Observed, Turns};
use crate::{ids, lock};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{oneshot, watch};
use tokio::task::AbortHandle;
use tokio::time;

const INTERRUPT_WAIT: Duration = Duration::from_secs(10);
const CLOSE_WAIT: Duration = Duration::from_secs(10);
const STALL_CHECK: Duration = Duration::from_secs(60);
const ABANDONED_LIMIT_MS: u64 = 10 * 60_000;
const STOPPED_TURN_CODE: i64 = -32_000;
const TOOL_CALL: &str = "item/tool/call";
const REGISTERED_CORE_VARIABLE: &str = "CODEX_WINDOWS_REGISTERED_CORE";
const THREAD_WORK: [&str; 6] = [
    "thread/start",
    "thread/resume",
    "thread/fork",
    "thread/compact/start",
    "turn/start",
    "turn/steer",
];

struct Timer(AbortHandle);

impl Timer {
    fn after(wait: Duration, run: impl FnOnce() + Send + 'static) -> Self {
        let task = tokio::spawn(async move {
            time::sleep(wait).await;
            run();
        });
        Timer(task.abort_handle())
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct StartedTurn {
    thread: String,
    unsandboxed: bool,
    probe_folder: Option<String>,
}

struct Call {
    method: String,
    timeout: Duration,
    answer: oneshot::Sender<Outcome>,
    turn: Option<StartedTurn>,
    steer: Option<TurnKey>,
    checks_answer: bool,
    _timer: Timer,
}

struct StopWatch {
    interrupts: Vec<i64>,
    _timer: Timer,
}

#[derive(Default)]
struct Settings {
    launch: Launch,
    timeout: Duration,
    sandbox_warning: String,
    stall_message: String,
}

struct State {
    codex: Weak<Codex>,
    output: Output,
    settings: Settings,
    process: Option<Process>,
    ended: Option<watch::Receiver<bool>>,
    stopping: bool,
    next_id: i64,
    calls: HashMap<i64, Call>,
    checks_answer: bool,
    requests: HashMap<String, Value>,
    tool_calls: IndexMap<String, TurnKey>,
    turns: Turns,
    interrupted: HashSet<TurnKey>,
    live: IndexSet<TurnKey>,
    open_threads: HashSet<String>,
    unsandboxed: HashSet<TurnKey>,
    abandoned: HashMap<TurnKey, u64>,
    stop_watches: HashMap<TurnKey, StopWatch>,
    closing: HashMap<String, watch::Sender<()>>,
    work: usize,
    warned: HashMap<String, String>,
    probe: Probe,
}

pub struct Codex {
    state: Mutex<State>,
    pub output: Output,
    pub histories: Histories,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

impl State {
    fn turn_context(&self, thread: &str, change: &str) {
        let event = json!({ "threadId": thread, "change": change });
        self.output.event("turnContext", event);
    }

    fn write(&self, message: &Value) {
        if let Some(process) = &self.process {
            process.write(message);
        }
    }

    fn later(&self, wait: Duration, run: impl FnOnce(&mut State) + Send + 'static) -> Timer {
        let codex = self.codex.clone();
        Timer::after(wait, move || {
            if let Some(codex) = codex.upgrade() {
                run(&mut lock(&codex.state));
            }
        })
    }

    fn is_busy(&self, thread: &str) -> bool {
        self.abandoned.keys().any(|turn| turn.thread == thread)
    }

    fn send(
        &mut self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
        checks_answer: bool,
    ) -> Result<oneshot::Receiver<Outcome>, Failure> {
        if self.process.is_none() {
            return Err(Failure::not_running());
        }
        let given = params.as_ref().unwrap_or(&Value::Null);
        let thread = text(given, "threadId");
        if matches!(method, "turn/start" | "turn/steer")
            && thread.is_some_and(|thread| self.is_busy(thread))
        {
            return Err(Failure::known("busy"));
        }
        let id = self.next_id;
        self.next_id += 1;
        let steer = (method == "turn/steer")
            .then(|| self.turns.steer(id, given))
            .flatten();
        let turn = thread
            .filter(|_| method == "turn/start")
            .map(|thread| started_turn(thread, given));
        let interrupted = thread
            .zip(text(given, "turnId"))
            .filter(|_| method == "turn/interrupt")
            .map(|(thread, turn)| TurnKey::new(thread, turn));
        let (answer, answered) = oneshot::channel();
        let call = Call {
            method: method.to_owned(),
            timeout,
            answer,
            turn,
            steer,
            checks_answer,
            _timer: self.later(timeout, move |state| state.time_out(id)),
        };
        self.work += usize::from(THREAD_WORK.contains(&method));
        self.calls.insert(id, call);
        let mut message = json!({ "method": method, "id": id });
        if let Some(params) = wire_params(method, params) {
            message["params"] = params;
        }
        self.write(&message);
        if let Some(turn) = interrupted {
            self.note_interrupt(turn, id);
        }
        Ok(answered)
    }

    fn settle(&mut self, id: i64, outcome: Outcome) {
        let Some(call) = self.calls.remove(&id) else {
            return;
        };
        self.work -= usize::from(THREAD_WORK.contains(&call.method.as_str()));
        if call.checks_answer {
            self.checks_answer = false;
        }
        if let (Some(turn), Ok(answer)) = (call.turn, &outcome) {
            self.note_started(turn, answer.as_ref());
        }
        if let Some(TurnKey { thread, turn }) = call.steer
            && let Some(unread) = self.turns.settle_steer(id, outcome.is_ok())
        {
            let params = json!({ "threadId": thread, "turnId": turn, "unreadSteers": [unread] });
            self.notify_client("openbot/unread-steers", Some(params));
        }
        let _ = call.answer.send(outcome);
    }

    fn time_out(&mut self, id: i64) {
        let Some(call) = self.calls.get(&id) else {
            return;
        };
        let (checks_answer, timeout) = (call.checks_answer, call.timeout);
        let failure = Failure::timeout(&call.method);
        self.settle(id, Err(failure));
        if checks_answer {
            self.fail(Failure::known("unresponsive"));
        } else if timeout >= self.settings.timeout && !self.checks_answer {
            let params = json!({ "includeLayers": false });
            let sent = self.send("config/read", Some(params), self.settings.timeout, true);
            self.checks_answer = sent.is_ok();
        }
    }

    fn note_started(&mut self, started: StartedTurn, answer: Option<&Value>) {
        let StartedTurn {
            thread,
            unsandboxed,
            probe_folder,
        } = started;
        self.turn_context(&thread, "started");
        self.open_threads.insert(thread.clone());
        let Some(turn) = answer.and_then(|answer| nested_text(answer, "turn", "id")) else {
            return;
        };
        let key = TurnKey::new(&thread, turn);
        self.live.insert(key.clone());
        if unsandboxed {
            self.unsandboxed.insert(key.clone());
        }
        if let Some(folder) = probe_folder {
            self.check_sandbox(key, folder);
        }
    }

    fn check_sandbox(&mut self, turn: TurnKey, folder: String) {
        match &mut self.probe {
            Probe::Working => {}
            Probe::Failing => self.warn_sandbox(&turn),
            Probe::Running(turns) => turns.push(turn),
            Probe::Unknown => {
                self.probe = Probe::Running(vec![turn]);
                let launch = self.settings.launch.clone();
                let codex = self.codex.clone();
                tokio::spawn(async move {
                    let result = probe(&launch, &folder).await;
                    if let Some(codex) = codex.upgrade() {
                        lock(&codex.state).end_probe(result);
                    }
                });
            }
        }
    }

    fn end_probe(&mut self, result: Probe) {
        let fails = matches!(result, Probe::Failing);
        let Probe::Running(turns) = std::mem::replace(&mut self.probe, result) else {
            return;
        };
        for turn in turns {
            if fails && self.live.contains(&turn) {
                self.warn_sandbox(&turn);
            }
        }
    }

    fn warn_sandbox(&mut self, TurnKey { thread, turn }: &TurnKey) {
        if self.warned.get(thread) == Some(turn) {
            return;
        }
        self.warned.insert(thread.clone(), turn.clone());
        let message = &self.settings.sandbox_warning;
        let params = json!({ "threadId": thread, "turnId": turn, "message": message });
        self.notify_client("warning", Some(params));
    }

    fn note_interrupt(&mut self, turn: TurnKey, call: i64) {
        self.interrupted.insert(turn.clone());
        self.end_tool_calls(&turn);
        if let Some(watch) = self.stop_watches.get_mut(&turn) {
            watch.interrupts.push(call);
        } else {
            let watched = turn.clone();
            let timer = self.later(INTERRUPT_WAIT, move |state| {
                state.abandon(&watched, "interrupted");
            });
            let watch = StopWatch {
                interrupts: vec![call],
                _timer: timer,
            };
            self.stop_watches.insert(turn.clone(), watch);
        }
        let threads = self.turns.stop_subagents(&turn.thread);
        self.interrupt_threads(&threads);
    }

    fn end_tool_calls(&mut self, turn: &TurnKey) {
        let output = &self.output;
        self.tool_calls.retain(|id, of_turn| {
            let ends = of_turn == turn;
            if ends {
                output.event("toolAbort", json!({ "id": id }));
            }
            !ends
        });
    }

    fn interrupt_threads(&mut self, threads: &[String]) {
        for thread in threads {
            let turns = self.live.iter().filter(|turn| turn.thread == *thread);
            for turn in turns.cloned().collect::<Vec<TurnKey>>() {
                self.interrupt(&turn);
            }
        }
    }

    fn interrupt(&mut self, turn: &TurnKey) {
        if self.interrupted.contains(turn) {
            return;
        }
        let params = json!({ "threadId": turn.thread, "turnId": turn.turn });
        let _ = self.send("turn/interrupt", Some(params), self.settings.timeout, false);
    }

    fn abandon(&mut self, turn: &TurnKey, status: &str) {
        let watch = self.stop_watches.remove(turn);
        if !self.live.contains(turn) {
            return;
        }
        let params = json!({
            "threadId": turn.thread,
            "turn": { "id": turn.turn, "status": status },
        });
        self.receive_notification("turn/completed", Some(params));
        self.abandoned.insert(turn.clone(), now_ms());
        self.turn_context(&turn.thread, "failed");
        for call in watch.map_or_else(Vec::new, |watch| watch.interrupts) {
            self.settle(call, Ok(Some(json!({}))));
        }
    }

    fn end_stalled_turns(&mut self, last_check: u64, now: u64) {
        for stalled in self.turns.stalled(last_check, now, &self.interrupted) {
            let TurnKey { thread, turn } = &stalled.key;
            eprintln!(
                "OpenBot ended a silent Codex turn. threadId={thread} silentForMinutes={} openItems={}",
                stalled.silent_minutes, stalled.open_items
            );
            self.interrupt(&stalled.key);
            let params = json!({
                "threadId": thread,
                "turnId": turn,
                "message": self.settings.stall_message,
                "causeCode": "stalled",
            });
            self.receive_notification("error", Some(params));
            self.abandon(&stalled.key, "failed");
        }
    }

    fn notify_client(&self, method: &str, params: Option<Value>) {
        let mut event = json!({ "method": method });
        if let Some(params) = params {
            event["params"] = params;
        }
        self.output.event("notification", event);
    }

    fn receive(&mut self, mut message: Value) {
        let params = message.get_mut("params").map(Value::take);
        let id = message.get_mut("id").map(Value::take);
        match (text(&message, "method"), id) {
            (Some(method), Some(id)) => self.receive_request(method, id, params),
            (Some(method), None) => self.receive_notification(method, params),
            (None, id) => {
                let id = id.as_ref().and_then(Value::as_f64);
                let Some(id) = id.filter(|id| id.fract() == 0.0) else {
                    return;
                };
                let outcome = match message.get("error").and_then(Value::as_object) {
                    Some(error) => Err(Failure::provider(error)),
                    None => Ok(message.get_mut("result").map(Value::take)),
                };
                self.settle(id as i64, outcome);
            }
        }
    }

    fn receive_request(&mut self, method: &str, id: Value, params: Option<Value>) {
        let given = params.as_ref().unwrap_or(&Value::Null);
        let turn = TurnKey::of(given);
        if turn
            .as_ref()
            .is_some_and(|turn| self.abandoned.contains_key(turn))
        {
            let error =
                json!({ "code": STOPPED_TURN_CODE, "message": "OpenBot stopped this turn." });
            return self.write(&json!({ "id": id, "error": error }));
        }
        let request = ids::mint();
        let signal = method == TOOL_CALL && turn.is_some() && text(given, "turnId").is_some();
        let mut aborted = false;
        if let Some(turn) = turn {
            aborted = signal && self.interrupted.contains(&turn);
            if signal && !aborted {
                self.tool_calls.insert(request.clone(), turn.clone());
            }
            self.turns.request(&request, turn);
        }
        if is_request_id(Some(&id)) {
            self.requests.insert(request.clone(), id);
        }
        let mut event = json!({
            "id": request,
            "method": method,
            "signal": signal,
            "aborted": aborted,
        });
        if let Some(params) = params {
            event["params"] = params;
        }
        self.output.event("request", event);
    }

    fn receive_notification(&mut self, method: &str, params: Option<Value>) {
        let completed = method == "turn/completed";
        let given = params.as_ref().unwrap_or(&Value::Null);
        let turn = TurnKey::of(given);
        if let Some(turn) = turn
            .as_ref()
            .filter(|turn| self.abandoned.contains_key(*turn))
        {
            if completed {
                self.abandoned.remove(turn);
            }
            return;
        }
        if let Some(turn) = turn.as_ref().filter(|_| method == "turn/started") {
            self.live.insert(turn.clone());
        }
        let mut unread = Vec::new();
        if let Some(thread) = text(given, "threadId") {
            unread = self.observe(method, thread, turn.as_ref(), given);
            self.note_turn_context(method, thread, given);
            if method == "thread/closed" {
                self.closing.remove(thread);
            }
        }
        let sandbox_failed = turn
            .as_ref()
            .is_some_and(|turn| self.sandbox_failed(method, turn, given));
        self.notify_client(method, with_unread_steers(params, unread));
        match turn {
            Some(turn) if sandbox_failed => self.warn_sandbox(&turn),
            Some(turn) if completed && self.warned.get(&turn.thread) == Some(&turn.turn) => {
                self.warned.remove(&turn.thread);
            }
            _ => {}
        }
    }

    fn observe(
        &mut self,
        method: &str,
        thread: &str,
        turn: Option<&TurnKey>,
        params: &Value,
    ) -> Vec<String> {
        let own_turn = nested_text(params, "turn", "id").map(|id| TurnKey::new(thread, id));
        let started = own_turn.as_ref().filter(|_| method == "turn/started");
        let interrupted = started
            .or(turn)
            .is_some_and(|turn| self.interrupted.contains(turn));
        let Observed {
            unread,
            stop_threads,
            stop_turn,
        } = self
            .turns
            .observe(method, thread, params, interrupted, now_ms());
        if method == "turn/completed" {
            if let Some(turn) = turn {
                self.stop_watches.remove(turn);
                self.live.shift_remove(turn);
                self.unsandboxed.remove(turn);
            }
            if let Some(turn) = &own_turn {
                self.end_tool_calls(turn);
                self.interrupted.remove(turn);
            }
        }
        if let Some(turn) = started.filter(|_| stop_turn) {
            self.interrupt(turn);
        }
        self.interrupt_threads(&stop_threads);
        unread
    }

    fn note_turn_context(&mut self, method: &str, thread: &str, params: &Value) {
        let compacted = method == "thread/compacted"
            || (method == "item/completed"
                && nested_text(params, "item", "type") == Some("contextCompaction"));
        if compacted {
            self.turn_context(thread, "compacted");
        }
        if method == "turn/completed" {
            self.open_threads.remove(thread);
            let failed = nested_text(params, "turn", "status") == Some("failed");
            self.turn_context(thread, if failed { "failed" } else { "completed" });
        }
    }

    fn sandbox_failed(&self, method: &str, turn: &TurnKey, params: &Value) -> bool {
        let item = params.get("item").unwrap_or(&Value::Null);
        method == "item/completed"
            && text(params, "turnId").is_some()
            && text(item, "type") == Some("commandExecution")
            && text(item, "status") == Some("failed")
            && text(item, "aggregatedOutput").is_some_and(is_sandbox_failure)
            && !self.unsandboxed.contains(turn)
    }

    fn holds_only_abandoned_turns(&self) -> bool {
        self.process.is_some()
            && !self.abandoned.is_empty()
            && self.live.is_empty()
            && self.open_threads.is_empty()
            && self.work == 0
    }

    fn end_process(&mut self) {
        let Some(process) = self.process.take() else {
            return;
        };
        self.ended = Some(process.end());
        self.calls.clear();
        self.stop_watches.clear();
        self.closing.clear();
        self.abandoned.clear();
    }

    fn fail(&mut self, failure: Failure) {
        if self.process.is_some() && !self.stopping {
            self.output.event("exit", failure.to_value());
        }
        self.end_process();
    }
}

fn started_turn(thread: &str, params: &Value) -> StartedTurn {
    let policy = nested_text(params, "sandboxPolicy", "type");
    let probes = cfg!(target_os = "linux") && policy == Some("workspaceWrite");
    StartedTurn {
        thread: thread.to_owned(),
        unsandboxed: policy == Some("dangerFullAccess"),
        probe_folder: text(params, "cwd").filter(|_| probes).map(str::to_owned),
    }
}

fn with_unread_steers(params: Option<Value>, unread: Vec<String>) -> Option<Value> {
    let mut params = params?;
    if !unread.is_empty() && params.get("turn").is_some_and(Value::is_object) {
        params["turn"]["unreadSteers"] = json!(unread);
    }
    Some(params)
}

fn settings(params: &Value) -> Settings {
    let target = params.get("target").unwrap_or(&Value::Null);
    let args = target.get("args").and_then(Value::as_array);
    let environment = params.get("environment").and_then(Value::as_object);
    let message = |key: &str| text(params, key).unwrap_or_default().to_owned();
    Settings {
        launch: Launch {
            command: text(target, "command").unwrap_or_default().to_owned(),
            args: args
                .into_iter()
                .flatten()
                .filter_map(|arg| arg.as_str().map(str::to_owned))
                .collect(),
            #[cfg(windows)]
            verbatim_args: target.get("windowsVerbatimArguments") == Some(&Value::Bool(true)),
            environment: environment
                .into_iter()
                .flatten()
                .filter(|(key, _)| !key.eq_ignore_ascii_case(REGISTERED_CORE_VARIABLE))
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect(),
        },
        timeout: milliseconds(params.get("timeoutMs")).unwrap_or_default(),
        sandbox_warning: message("sandboxWarning"),
        stall_message: message("stallMessage"),
    }
}

fn milliseconds(value: Option<&Value>) -> Option<Duration> {
    let milliseconds = value?.as_f64()?;
    Duration::try_from_secs_f64(milliseconds / 1000.0).ok()
}

fn stopped() -> Failure {
    Failure::plain("Codex App Server stopped.")
}

impl Codex {
    pub fn new(output: Output) -> Arc<Self> {
        Arc::new_cyclic(|codex| Codex {
            state: Mutex::new(State {
                codex: codex.clone(),
                output: output.clone(),
                settings: Settings::default(),
                process: None,
                ended: None,
                stopping: false,
                next_id: 1,
                calls: HashMap::new(),
                checks_answer: false,
                requests: HashMap::new(),
                tool_calls: IndexMap::new(),
                turns: Turns::default(),
                interrupted: HashSet::new(),
                live: IndexSet::new(),
                open_threads: HashSet::new(),
                unsandboxed: HashSet::new(),
                abandoned: HashMap::new(),
                stop_watches: HashMap::new(),
                closing: HashMap::new(),
                work: 0,
                warned: HashMap::new(),
                probe: Probe::Unknown,
            }),
            output,
            histories: Histories::default(),
        })
    }

    pub fn start(self: &Arc<Self>, params: &Value) -> Value {
        let mut state = lock(&self.state);
        state.settings = settings(params);
        match Process::start(&state.settings.launch, self) {
            Ok(process) => state.process = Some(process),
            Err(failure) => self.output.event("exit", failure.to_value()),
        }
        let process_id = state.process.as_ref().and_then(|process| process.pid);
        drop(state);
        tokio::spawn(check_stalls(Arc::downgrade(self)));
        json!({ "processId": process_id })
    }

    pub fn receive(&self, message: Value) {
        lock(&self.state).receive(message);
    }

    pub fn process_failed(&self, failure: Failure) {
        lock(&self.state).fail(failure);
    }

    pub fn diagnostic(&self, message: &str) {
        self.output
            .event("diagnostic", json!({ "message": message }));
    }

    pub fn begin(
        &self,
        method: &str,
        params: Option<Value>,
        timeout: Option<Duration>,
    ) -> Result<oneshot::Receiver<Outcome>, Failure> {
        let mut state = lock(&self.state);
        let timeout = timeout.unwrap_or(state.settings.timeout);
        state.send(method, params, timeout, false)
    }

    pub async fn read(&self, method: &str, params: Value) -> Result<Value, Failure> {
        record(self.begin(method, Some(params), None)).await
    }

    pub fn request(
        self: &Arc<Self>,
        params: &Value,
    ) -> impl Future<Output = Outcome> + Send + use<> {
        let method = text(params, "method").unwrap_or_default().to_owned();
        let timeout = milliseconds(params.get("timeoutMs"));
        let given = params.get("params").cloned();
        let sent = self.begin(&method, given.clone(), timeout);
        let codex = self.clone();
        async move {
            let first = answer(sent).await;
            let resumes = method == "thread/resume";
            let thread = given.as_ref().and_then(|given| text(given, "threadId"));
            let Some(thread) = thread.filter(|_| resumes).map(str::to_owned) else {
                return first;
            };
            let outcome = match first {
                Err(failure) if failure.is_closing(&thread) => {
                    codex.wait_until_closed(&thread).await;
                    answer(codex.begin(&method, given, timeout)).await
                }
                outcome => outcome,
            };
            if outcome.is_ok() {
                lock(&codex.state).closing.remove(&thread);
            }
            outcome
        }
    }

    async fn wait_until_closed(&self, thread: &str) {
        let closed = lock(&self.state)
            .closing
            .get(thread)
            .map(watch::Sender::subscribe);
        if let Some(mut closed) = closed {
            let _ = time::timeout(CLOSE_WAIT, closed.changed()).await;
        }
    }

    pub fn release_thread(
        self: &Arc<Self>,
        params: &Value,
    ) -> impl Future<Output = Outcome> + Send + use<> {
        let thread = text(params, "threadId").unwrap_or_default().to_owned();
        let was_closing = {
            let mut state = lock(&self.state);
            let was_closing = state.closing.contains_key(&thread);
            if !was_closing {
                let closing = watch::channel(()).0;
                state.closing.insert(thread.clone(), closing);
            }
            was_closing
        };
        let unsubscribe = json!({ "threadId": thread });
        let sent = self.begin("thread/unsubscribe", Some(unsubscribe), None);
        let codex = self.clone();
        async move {
            let released = record(sent).await;
            let closed = match &released {
                Ok(answer) => match text(answer, "status") {
                    Some("notLoaded") => true,
                    Some("notSubscribed") => !was_closing,
                    _ => false,
                },
                Err(_) => !was_closing,
            };
            if closed {
                lock(&codex.state).closing.remove(&thread);
            }
            released.map(|_| None)
        }
    }

    pub fn check_turn(&self, params: &Value) -> Outcome {
        let thread = text(params, "threadId").unwrap_or_default();
        if lock(&self.state).is_busy(thread) {
            return Err(Failure::known("busy"));
        }
        Ok(None)
    }

    pub async fn replace_for_next_turn(&self, params: &Value) -> Outcome {
        Ok(Some(Value::Bool(self.may_replace(params).await)))
    }

    async fn may_replace(&self, params: &Value) -> bool {
        let checks: Vec<_> = {
            let mut state = lock(&self.state);
            if !state.holds_only_abandoned_turns() {
                return false;
            }
            let first = state.abandoned.values().min().copied().unwrap_or(0);
            if now_ms().saturating_sub(first) >= ABANDONED_LIMIT_MS {
                return true;
            }
            let threads = params.get("threadIds").and_then(Value::as_array);
            let threads = threads.into_iter().flatten().filter_map(Value::as_str);
            let threads: Vec<&str> = threads.filter(|thread| !state.is_busy(thread)).collect();
            let timeout = state.settings.timeout;
            threads
                .into_iter()
                .map(|thread| {
                    let params = json!({ "threadId": thread, "limit": 1 });
                    let method = "thread/backgroundTerminals/list";
                    state.send(method, Some(params), timeout, false)
                })
                .collect()
        };
        for check in checks {
            let terminals = answer(check).await.ok().flatten();
            let terminals = terminals.as_ref().and_then(|answer| answer.get("data"));
            if terminals
                .and_then(Value::as_array)
                .is_none_or(|all| !all.is_empty())
            {
                return false;
            }
        }
        lock(&self.state).holds_only_abandoned_turns()
    }

    pub fn notify(&self, params: &Value) {
        let mut message = json!({ "method": params.get("method") });
        if let Some(given) = params.get("params") {
            message["params"] = given.clone();
        }
        lock(&self.state).write(&message);
    }

    pub fn respond(&self, params: &Value) {
        let mut state = lock(&self.state);
        let request = text(params, "id").unwrap_or_default();
        state.tool_calls.shift_remove(request);
        state.turns.respond(request, now_ms());
        let Some(id) = state.requests.remove(request) else {
            return;
        };
        let mut message = json!({ "id": id });
        for field in ["result", "error"] {
            if let Some(value) = params.get(field) {
                message[field] = value.clone();
            }
        }
        state.write(&message);
    }

    pub async fn stop(&self) {
        let ended = {
            let mut state = lock(&self.state);
            state.stopping = true;
            state.end_process();
            state.ended.clone()
        };
        if let Some(mut ended) = ended {
            let _ = ended.wait_for(|ended| *ended).await;
        }
    }
}

async fn answer(sent: Result<oneshot::Receiver<Outcome>, Failure>) -> Outcome {
    sent?.await.unwrap_or_else(|_| Err(stopped()))
}

async fn record(sent: Result<oneshot::Receiver<Outcome>, Failure>) -> Result<Value, Failure> {
    answer(sent)
        .await?
        .filter(Value::is_object)
        .ok_or_else(|| Failure::plain("Invalid response."))
}

async fn check_stalls(codex: Weak<Codex>) {
    let mut last_check = now_ms();
    loop {
        time::sleep(STALL_CHECK).await;
        let Some(codex) = codex.upgrade() else { return };
        let now = now_ms();
        lock(&codex.state).end_stalled_turns(last_check, now);
        last_check = now;
    }
}
