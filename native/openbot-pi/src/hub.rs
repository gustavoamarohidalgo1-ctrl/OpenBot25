use crate::model::Choice;
use crate::process::{
    Listener, Process, ProcessEvent, REQUEST_LIMIT, Spawn, Target, command, kill_windows_tree,
    spawn_failure,
};
use crate::protocol::{Answer, Failure, Output, failure, refusal};
use crate::questions::{self, ConfirmLabels, Question, question};
use crate::session;
use crate::thread::{Settings, Thread, refuse_busy};
use crate::turn::context_share;
use crate::values::{filled_text, flag, list, uuid};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::timeout;

const IDLE_THREADS_KEPT: usize = 1;
const START_LIMIT_FACTOR: u32 = 4;
const FULL_CONTEXT_SHARE: f64 = 0.8;
const START_LIMIT: Duration = Duration::from_secs(120);
const TURN_END_LIMIT: Duration = Duration::from_secs(2);
const REFRESH_LIMIT: Duration = Duration::from_secs(4);
const COMPACTION_NO_OP: &str =
    r"(?i)^\s*(?:nothing to compact \(session too small\)|already compacted)\s*$";
const CONTEXT_TOO_SMALL: &str = r"(?i)\bcannot be reduced further without losing the latest exchange\b|\bnothing to compact yet\b|\bnothing to compact \(session too small\)|\bgreater than the context length\b|\blonger than the context length\b|\bexceeds the available context size\b|\bexceed_context_size_error\b|\bcontext_length_exceeded\b|\bleaves no room for generation\b";

struct Callback {
    thread: Arc<Thread>,
    turn_id: Option<String>,
    question_id: String,
    method: String,
}

#[derive(Default)]
struct Registry {
    live: Vec<Arc<Thread>>,
    closing: HashMap<String, watch::Sender<bool>>,
    processes: Vec<Weak<Process>>,
    callbacks: HashMap<String, Callback>,
    saves: HashMap<String, oneshot::Sender<()>>,
    stopping: bool,
}

pub struct Hub {
    pub output: Output,
    registry: Mutex<Registry>,
    ending_turns: watch::Sender<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStart {
    requested_id: Option<String>,
    starts_on_session: bool,
    spawn: Spawn,
    fallback: Option<Target>,
    choice: Choice,
    settings: Settings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnPrepare {
    thread_id: String,
    choice: Choice,
    has_images: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnStart {
    thread_id: String,
    turn_id: Option<String>,
    user_text: String,
    prompt: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnSteer {
    thread_id: String,
    expected_turn_id: Option<String>,
    user_text: String,
    prompt: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadCall {
    thread_id: String,
    #[serde(default)]
    timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCall {
    session_file: String,
    spawn: Option<Spawn>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelList {
    spawn: Spawn,
    timeout_ms: Option<u64>,
    request_ms: Option<u64>,
    waits_for_start: bool,
}

impl ModelList {
    fn state_limit(&self) -> Duration {
        let request = self.request_ms.map_or(REQUEST_LIMIT, Duration::from_millis);
        let list = self.list_limit();
        if self.waits_for_start || list >= request {
            let start = request * START_LIMIT_FACTOR;
            return self.timeout_ms.map_or(start, |_| list.max(start));
        }
        list
    }

    fn list_limit(&self) -> Duration {
        self.timeout_ms.map_or(REQUEST_LIMIT, Duration::from_millis)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnSaved {
    save_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallbackResult {
    callback_id: String,
    result: Value,
}

fn matches(pattern: &str, cell: &'static OnceLock<regex::Regex>, message: &str) -> bool {
    cell.get_or_init(|| regex::Regex::new(pattern).unwrap())
        .is_match(message)
}

fn is_compaction_no_op(message: &str) -> bool {
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    matches(COMPACTION_NO_OP, &PATTERN, message)
}

fn is_context_too_small(message: &str) -> bool {
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    matches(CONTEXT_TOO_SMALL, &PATTERN, message)
}

fn is_session_write_failure(message: &str) -> bool {
    message
        .strip_prefix("ENOENT: no such file or directory, open")
        .is_some_and(|rest| !rest.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_'))
}

async fn configure(process: &Process, choice: &Choice) -> Result<(), Failure> {
    for command in choice.commands()? {
        process.request(command, Some(REQUEST_LIMIT)).await?;
    }
    Ok(())
}

async fn switch_session(process: &Process, path: &str, limit: Duration) -> Result<(), Failure> {
    let command = json!({ "type": "switch_session", "sessionPath": path });
    if flag(&process.request(command, Some(limit)).await?, "cancelled") {
        return Err(refusal("resumeCancelled"));
    }
    Ok(())
}

async fn messages(process: &Process) -> Answer {
    process
        .request(json!({ "type": "get_messages" }), Some(REQUEST_LIMIT))
        .await
}

impl Hub {
    pub fn new(output: Output) -> Arc<Hub> {
        Arc::new(Hub {
            output,
            registry: Mutex::new(Registry::default()),
            ending_turns: watch::Sender::new(0),
        })
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap()
    }

    pub fn diagnostic(&self, message: &str, during_stop: bool) {
        self.output.event(
            "diagnostic",
            json!({ "message": message, "duringStop": during_stop }),
        );
    }

    pub fn skipped(&self, length: usize) {
        self.output
            .event("skippedLine", json!({ "length": length }));
    }

    pub fn report_failed_start(&self, reason: &Failure) {
        self.output.event(
            "threadExit",
            json!({ "threadId": "", "opening": true, "error": reason }),
        );
    }

    pub fn report_exit(&self, thread_id: &str, reason: &Failure) {
        let registry = self.registry();
        if registry.live.iter().any(|live| live.id() == thread_id) {
            return;
        }
        self.output.event(
            "threadExit",
            json!({ "threadId": thread_id, "opening": false, "error": reason }),
        );
    }

    pub async fn save_turn(&self, mut turn: Value) {
        let save_id = uuid();
        let (saved, answer) = oneshot::channel();
        self.registry().saves.insert(save_id.clone(), saved);
        turn["saveId"] = json!(save_id);
        self.output.event("saveTurn", turn);
        let _ = answer.await;
    }

    pub fn turn_saved(&self, params: TurnSaved) {
        self.registry().saves.remove(&params.save_id);
    }

    pub fn turn_ending(&self) {
        self.ending_turns.send_modify(|turns| *turns += 1);
    }

    pub fn turn_ended(&self) {
        self.ending_turns.send_modify(|turns| *turns -= 1);
    }

    async fn wait_for_turn_ends(&self) {
        let mut ending = self.ending_turns.subscribe();
        let _ = timeout(TURN_END_LIMIT, ending.wait_for(|turns| *turns == 0)).await;
    }

    pub fn ask(&self, thread: &Arc<Thread>, turn_id: Option<String>, asked: Question) {
        let callback_id = uuid();
        let event = json!({
            "callbackId": callback_id,
            "threadId": thread.id(),
            "record": {
                "id": asked.id,
                "turnId": turn_id,
                "question": asked.text,
                "options": asked.options,
            },
        });
        self.registry().callbacks.insert(
            callback_id,
            Callback {
                thread: thread.clone(),
                turn_id,
                question_id: asked.id,
                method: asked.method,
            },
        );
        self.output.event("callback", event);
    }

    pub fn answer(&self, params: CallbackResult) {
        let found = self.registry().callbacks.remove(&params.callback_id);
        if let Some(callback) = found {
            let labels: &ConfirmLabels = &callback.thread.settings.confirm;
            let answer = questions::answer(
                &callback.question_id,
                &callback.method,
                &params.result,
                labels,
            );
            callback
                .thread
                .answered(callback.turn_id.as_deref(), &answer);
        }
    }

    pub fn leave(&self, thread: &Arc<Thread>) {
        let mut registry = self.registry();
        registry.live.retain(|live| !Arc::ptr_eq(live, thread));
        registry
            .callbacks
            .retain(|_, callback| !Arc::ptr_eq(&callback.thread, thread));
        registry
            .closing
            .insert(thread.id().to_string(), watch::Sender::new(false));
    }

    pub fn closed(&self, thread_id: &str) {
        if let Some(closing) = self.registry().closing.remove(thread_id) {
            closing.send_replace(true);
        }
    }

    pub async fn wait_closed(&self, session_file: &str) {
        let closing = self
            .registry()
            .closing
            .get(session_file)
            .map(watch::Sender::subscribe);
        if let Some(mut closing) = closing {
            let _ = closing.wait_for(|closed| *closed).await;
        }
    }

    fn live(&self, thread_id: &str) -> Result<Arc<Thread>, Failure> {
        self.registry()
            .live
            .iter()
            .find(|thread| thread.id() == thread_id)
            .cloned()
            .ok_or_else(|| refusal("unknownSession"))
    }

    pub fn release_surplus(&self) {
        let live = self.registry().live.clone();
        let mut idle: Vec<(u64, Arc<Thread>)> = live
            .into_iter()
            .filter_map(|thread| {
                let state = thread.state();
                let since = state.idle_since;
                let idle = state.turn.is_none() && since > 0;
                drop(state);
                idle.then_some((since, thread))
            })
            .collect();
        idle.sort_by_key(|(since, _)| *since);
        idle.truncate(idle.len().saturating_sub(IDLE_THREADS_KEPT));
        for (_, thread) in idle {
            thread.release_idle();
        }
    }

    fn spawn(&self, spawn: &Spawn, listener: Listener) -> Result<Arc<Process>, Failure> {
        let mut registry = self.registry();
        if registry.stopping {
            return Err(refusal("stopped"));
        }
        let process = Process::spawn(spawn, self.output.clone(), listener)?;
        registry.processes.retain(|known| known.strong_count() > 0);
        registry.processes.push(Arc::downgrade(&process));
        Ok(process)
    }

    fn spawn_helper(
        self: &Arc<Self>,
        spawn: &Spawn,
        finished: Arc<AtomicBool>,
    ) -> Result<Arc<Process>, Failure> {
        let hub = self.clone();
        let listener: Listener = Arc::new(move |process, event| match event {
            ProcessEvent::Record(record) => {
                if let Some(asked) = question(&record, None) {
                    let _ = process.send(&questions::cancelled(&asked.id));
                }
            }
            ProcessEvent::Diagnostic(message) => {
                hub.diagnostic(&message, finished.load(Ordering::SeqCst));
            }
            ProcessEvent::Skipped(length) => hub.skipped(length),
            ProcessEvent::Closed(_) => {}
        });
        self.spawn(spawn, listener)
    }

    pub async fn check_session(&self, call: SessionCall) -> Answer {
        self.wait_closed(&call.session_file).await;
        session::check(&call.session_file)?;
        Ok(json!({ "startsOnSession": session::opens_at_start(&call.session_file) }))
    }

    pub async fn thread_start(self: &Arc<Self>, params: ThreadStart) -> Answer {
        if let Some(session_file) = &params.requested_id {
            self.wait_closed(session_file).await;
        }
        if let Some(session_file) = self
            .open(&params, params.spawn.target.clone(), true)
            .await?
        {
            return Ok(json!({ "sessionFile": session_file, "usedFallback": false }));
        }
        let fallback = params.fallback.clone().ok_or_else(|| refusal("identity"))?;
        let session_file = self
            .open(&params, fallback, false)
            .await?
            .ok_or_else(|| refusal("identity"))?;
        Ok(json!({ "sessionFile": session_file, "usedFallback": true }))
    }

    async fn open(
        self: &Arc<Self>,
        params: &ThreadStart,
        target: Target,
        first: bool,
    ) -> Result<Option<String>, Failure> {
        let spawn = Spawn {
            target,
            ..params.spawn.clone()
        };
        let thread = Thread::new(self.clone(), spawn.cwd.clone(), params.settings.clone());
        let listening = thread.clone();
        let process = self
            .spawn(
                &spawn,
                Arc::new(move |process, event| listening.on_event(process, event)),
            )
            .inspect_err(|reason| self.report_failed_start(reason))?;
        thread.attach(&process);
        let opened = self
            .open_session(&thread, params, first && params.fallback.is_some())
            .await;
        if !matches!(opened, Ok(Some(_))) {
            thread.state().closed = true;
            process.stop().await;
        }
        opened
    }

    async fn open_session(
        &self,
        thread: &Arc<Thread>,
        params: &ThreadStart,
        checks_model: bool,
    ) -> Result<Option<String>, Failure> {
        let process = thread.process();
        let resumed = params.requested_id.as_deref();
        let mut state_limit = START_LIMIT;
        if let Some(path) = resumed.filter(|path| !path.is_empty() && !params.starts_on_session) {
            switch_session(process, path, START_LIMIT).await?;
            state_limit = REQUEST_LIMIT;
        }
        let state = process
            .request(json!({ "type": "get_state" }), Some(state_limit))
            .await?;
        let session_file = filled_text(&state, "sessionFile")
            .filter(|path| resumed.is_none_or(|resumed| resumed == *path))
            .ok_or_else(|| refusal("identity"))?;
        if checks_model && let Some(chosen) = params.choice.selection()? {
            let listed = process
                .request(
                    json!({ "type": "get_available_models" }),
                    Some(REQUEST_LIMIT),
                )
                .await?;
            if !chosen.is_listed(&listed) {
                return Ok(None);
            }
        }
        thread.name(session_file);
        configure(process, &params.choice).await?;
        let mut state = thread.state();
        if state.closed {
            return Err(failure("failed", "Pi is not running."));
        }
        state.registered = true;
        thread.release_later(&mut state);
        let mut registry = self.registry();
        if registry.stopping {
            return Err(refusal("stopped"));
        }
        registry.live.retain(|live| live.id() != session_file);
        registry.live.push(thread.clone());
        Ok(Some(session_file.to_string()))
    }

    pub async fn turn_prepare(&self, params: TurnPrepare) -> Answer {
        let thread = self.live(&params.thread_id)?;
        let operation = thread.begin();
        refuse_busy(&thread.state())?;
        if let Err(reason) = configure(thread.process(), &params.choice).await {
            if !is_session_write_failure(&reason.message) || !session::is_gone(thread.id()) {
                return Err(reason);
            }
            drop(operation);
            self.release(thread, false).await?;
            return Err(refusal("missingSession"));
        }
        if params.has_images {
            let state = thread
                .process()
                .request(json!({ "type": "get_state" }), Some(REQUEST_LIMIT))
                .await?;
            let input = list(&state["model"], "input");
            if !input.is_empty() && !input.contains(&json!("image")) {
                return Err(refusal("imageUnsupported"));
            }
        }
        thread.hold_for_turn()?;
        Ok(json!({}))
    }

    pub fn turn_start(&self, params: TurnStart) -> Answer {
        self.live(&params.thread_id)?
            .prompt(params.turn_id, &params.user_text, params.prompt)
    }

    pub async fn turn_steer(&self, params: TurnSteer) -> Answer {
        let thread = self.live(&params.thread_id)?;
        let _operation = thread.begin();
        thread
            .steer(params.expected_turn_id, params.user_text, params.prompt)
            .await
    }

    pub async fn turn_interrupt(&self, params: ThreadCall) -> Answer {
        match self.live(&params.thread_id) {
            Ok(thread) => thread.interrupt().await,
            Err(_) => Ok(json!({})),
        }
    }

    pub async fn compact(&self, params: ThreadCall) -> Answer {
        let thread = self.live(&params.thread_id)?;
        let _operation = thread.begin();
        let limit = Duration::from_millis(params.timeout_ms);
        let compacted = thread
            .process()
            .request(json!({ "type": "compact" }), Some(limit))
            .await;
        let already_compact = compacted.is_err();
        if let Err(reason) = compacted {
            let no_op = is_compaction_no_op(&reason.message);
            let too_small = is_context_too_small(&reason.message);
            if reason.kind != "failed" || !(no_op || too_small) {
                return Err(reason);
            }
            let share = thread.stats().await.ok().as_ref().and_then(context_share);
            match share {
                Some(share) if share >= FULL_CONTEXT_SHARE && too_small => {
                    return Err(failure("contextTooSmall", reason.message));
                }
                Some(share) if share < FULL_CONTEXT_SHARE && no_op => {}
                _ => return Err(reason),
            }
        }
        if let Ok(stats) = thread.stats().await {
            thread.report_usage(&stats);
        }
        Ok(json!({ "alreadyCompact": already_compact }))
    }

    pub async fn refresh_models(&self, spawn: Spawn) -> Answer {
        let mut command = command(&spawn);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|error| spawn_failure(&spawn.target.command, &error))?;
        let group = child.id();
        match timeout(REFRESH_LIMIT, child.wait()).await {
            Ok(Ok(status)) if status.success() => Ok(json!({})),
            Ok(Ok(status)) => Err(failure(
                "failed",
                format!("Pi model catalog refresh ended with {status}."),
            )),
            Ok(Err(error)) => Err(failure("failed", error.to_string())),
            Err(_) => {
                if cfg!(windows) {
                    kill_windows_tree(group).await;
                }
                let _ = child.kill().await;
                Err(failure("failed", "Pi model catalog refresh timed out."))
            }
        }
    }

    pub async fn model_list(self: &Arc<Self>, params: ModelList) -> Answer {
        let process = self.spawn_helper(&params.spawn, Arc::new(AtomicBool::new(false)))?;
        let listed = async {
            let state = process
                .request(json!({ "type": "get_state" }), Some(params.state_limit()))
                .await?;
            let models = process
                .request(
                    json!({ "type": "get_available_models" }),
                    Some(params.list_limit()),
                )
                .await?;
            Ok(json!({ "state": state, "models": models["models"] }))
        }
        .await;
        process.stop().await;
        listed
    }

    pub async fn read_messages(self: &Arc<Self>, params: SessionCall) -> Answer {
        if let Ok(thread) = self.live(&params.session_file) {
            return messages(thread.process()).await;
        }
        let spawn = params.spawn.ok_or_else(|| refusal("unknownSession"))?;
        self.wait_closed(&params.session_file).await;
        session::check(&params.session_file)?;
        let finished = Arc::new(AtomicBool::new(false));
        let process = self.spawn_helper(&spawn, finished.clone())?;
        let read = async {
            switch_session(&process, &params.session_file, REQUEST_LIMIT).await?;
            messages(&process).await
        }
        .await;
        finished.store(true, Ordering::SeqCst);
        process.stop().await;
        read
    }

    async fn release(&self, thread: Arc<Thread>, keep_empty: bool) -> Result<(), Failure> {
        {
            let mut state = thread.state();
            if state.turn.is_some() {
                return Err(refusal("busy"));
            }
            if !state.registered {
                return Ok(());
            }
            thread.leave(&mut state);
        }
        thread.close(keep_empty).await;
        Ok(())
    }

    pub async fn release_thread(&self, params: ThreadCall) -> Answer {
        if let Ok(thread) = self.live(&params.thread_id) {
            self.release(thread, true).await?;
        }
        self.wait_closed(&params.thread_id).await;
        Ok(json!({}))
    }

    pub async fn release_idle_threads(&self) -> Answer {
        let live = self.registry().live.clone();
        for thread in &live {
            thread.release_idle();
        }
        for thread in live {
            self.wait_closed(thread.id()).await;
        }
        Ok(json!({}))
    }

    pub async fn stop_all(&self) {
        let (live, processes) = {
            let mut registry = self.registry();
            registry.stopping = true;
            let processes: Vec<Arc<Process>> = registry
                .processes
                .iter()
                .filter_map(Weak::upgrade)
                .collect();
            (registry.live.clone(), processes)
        };
        let mut stops = JoinSet::new();
        for process in processes {
            stops.spawn(async move { process.stop().await });
        }
        stops.join_all().await;
        self.wait_for_turn_ends().await;
        for thread in live {
            thread.silence();
            session::keep_empty(thread.id());
            self.closed(thread.id());
        }
    }
}
