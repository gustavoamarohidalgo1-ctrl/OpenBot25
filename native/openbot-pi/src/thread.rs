use crate::hub::Hub;
use crate::process::{Process, ProcessEvent, REQUEST_LIMIT};
use crate::protocol::{Answer, Failure, failure, refusal};
use crate::questions::{self, ConfirmLabels, question};
use crate::session;
use crate::turn::{Change, Ending, Status, Turn, usage_changes};
use crate::values::{Record, flag, list, now_ms, text, uuid};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::sleep;

const STATS_LIMIT: Duration = Duration::from_secs(2);
const STEER_CHANGED: &str = "steerChanged";

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Limits {
    request_ms: u64,
    stall_ms: u64,
    idle_release_ms: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            request_ms: 30_000,
            stall_ms: 10 * 60_000,
            idle_release_ms: 5 * 60_000,
        }
    }
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub profile_generation: bool,
    pub saves_turns: bool,
    pub servers: HashMap<String, String>,
    pub confirm: ConfirmLabels,
    pub home: String,
    pub limits: Limits,
}

#[derive(Default)]
pub struct State {
    pub registered: bool,
    pub closed: bool,
    pub turn: Option<Turn>,
    held: Option<Vec<Value>>,
    operations: usize,
    pub idle_since: u64,
    idle_wait: u64,
}

pub struct Thread {
    id: OnceLock<String>,
    process: OnceLock<Arc<Process>>,
    cwd: String,
    pub settings: Settings,
    hub: Arc<Hub>,
    state: Mutex<State>,
    turn_ended: Notify,
}

pub struct Operation(Arc<Thread>);

impl Drop for Operation {
    fn drop(&mut self) {
        self.0.state().operations -= 1;
    }
}

pub fn refuse_busy(state: &State) -> Result<(), Failure> {
    match &state.turn {
        Some(turn) if turn.unprompted => Err(refusal("turnActive")),
        Some(_) => Err(refusal("busy")),
        None => Ok(()),
    }
}

fn steer_input(message: &str) -> Value {
    json!({ "type": "steer", "message": message })
}

impl Thread {
    pub fn new(hub: Arc<Hub>, cwd: String, settings: Settings) -> Arc<Thread> {
        Arc::new(Thread {
            id: OnceLock::new(),
            process: OnceLock::new(),
            cwd,
            settings,
            hub,
            state: Mutex::new(State::default()),
            turn_ended: Notify::new(),
        })
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn id(&self) -> &str {
        self.id.get().map_or("", String::as_str)
    }

    pub fn name(&self, id: &str) {
        let _ = self.id.set(id.to_string());
    }

    pub fn attach(&self, process: &Arc<Process>) {
        self.process.get_or_init(|| process.clone());
    }

    pub fn process(&self) -> &Arc<Process> {
        self.process
            .get()
            .expect("a thread has a process before it is used")
    }

    pub fn begin(self: &Arc<Self>) -> Operation {
        self.state().operations += 1;
        Operation(self.clone())
    }

    fn notify(&self, turn: Option<&Turn>, method: &str, more: Record) {
        let mut params = Record::new();
        params.insert("threadId".into(), json!(self.id()));
        if let Some(turn) = turn {
            params.insert("turnId".into(), json!(turn.id));
        }
        params.extend(more);
        self.hub.output.event(
            "notification",
            json!({ "method": method, "params": params }),
        );
    }

    fn report(&self, turn: Option<&Turn>, changes: Vec<Change>) -> Option<Ending> {
        let mut ending = None;
        for change in changes {
            match change {
                Change::Notify(method, params) => self.notify(turn, method, params),
                Change::CacheTtl(ttl) => self
                    .hub
                    .output
                    .event("cacheTtl", json!({ "threadId": self.id(), "ttlMs": ttl })),
                Change::Settled(settled) => ending = Some(settled),
            }
        }
        ending
    }

    pub fn on_event(self: &Arc<Self>, process: &Arc<Process>, event: ProcessEvent) {
        self.attach(process);
        match event {
            ProcessEvent::Record(record) => self.on_record(record),
            ProcessEvent::Diagnostic(message) => {
                let during_stop = self.state().closed;
                self.hub.diagnostic(&message, during_stop);
            }
            ProcessEvent::Skipped(length) => self.hub.skipped(length),
            ProcessEvent::Closed(reason) => self.on_closed(reason),
        }
    }

    fn on_record(self: &Arc<Self>, record: Value) {
        let asks = text(&record, "type") == Some("extension_ui_request");
        if asks && text(&record, "method") == Some("notify") {
            self.report_server_failures(text(&record, "message").unwrap_or(""));
        }
        let mut state = self.state();
        let ready = self.id.get().is_some() && !state.closed;
        if asks {
            self.ask(&mut state, &record, ready);
        } else if ready {
            self.apply(&mut state, record);
        }
    }

    fn report_server_failures(&self, message: &str) {
        let name_of = |key: &str| self.settings.servers.get(key).cloned();
        for params in questions::server_failures(message, name_of) {
            self.hub.output.event(
                "notification",
                json!({ "method": "mcpServer/startupStatus/updated", "params": params }),
            );
        }
    }

    fn ask(self: &Arc<Self>, state: &mut State, record: &Value, ready: bool) {
        let Some(asked) = question(record, Some(&self.settings.confirm)) else {
            return;
        };
        if !ready || self.settings.profile_generation {
            let _ = self.process().send(&questions::cancelled(&asked.id));
            return;
        }
        let turn_id = state.turn.as_mut().map(|turn| {
            turn.waiting_on_user += 1;
            turn.id.clone()
        });
        self.hub.ask(self, turn_id, asked);
    }

    pub fn answered(&self, turn_id: Option<&str>, answer: &Value) {
        let mut state = self.state();
        if let Some(turn) = state
            .turn
            .as_mut()
            .filter(|turn| turn_id == Some(turn.id.as_str()))
        {
            turn.waiting_on_user -= 1;
            turn.last_activity = now_ms();
        }
        let _ = self.process().send(answer);
    }

    fn apply(self: &Arc<Self>, state: &mut State, record: Value) {
        if let Some(held) = &mut state.held {
            held.push(record);
            return;
        }
        let kind = text(&record, "type").unwrap_or("");
        if kind == "compaction_end" {
            self.hub
                .output
                .event("compactionEnd", json!({ "threadId": self.id() }));
        }
        if kind == "agent_start" && state.registered && !self.settings.profile_generation {
            match &state.turn {
                None => {
                    self.open_turn(state, Turn::new(uuid(), true));
                    return;
                }
                Some(turn) if turn.finishing => {
                    state.held = Some(vec![record]);
                    return;
                }
                Some(_) => {}
            }
        }
        let Some(turn) = state.turn.as_mut().filter(|turn| !turn.finishing) else {
            return;
        };
        let changes = turn.apply(kind, &record, &self.cwd, &self.settings.home);
        if let Some(ending) = self.report(state.turn.as_ref(), changes) {
            state.held = Some(Vec::new());
            self.finish(state, ending);
        }
    }

    fn open_turn(self: &Arc<Self>, state: &mut State, turn: Turn) {
        state.idle_wait += 1;
        let mut params = Record::new();
        params.insert(
            "turn".into(),
            json!({ "id": turn.id, "status": "inProgress" }),
        );
        if turn.unprompted {
            params.insert("unprompted".into(), json!(true));
        }
        self.notify(Some(&turn), "turn/started", params);
        tokio::spawn(self.clone().watch_stall(turn.id.clone()));
        state.turn = Some(turn);
    }

    async fn watch_stall(self: Arc<Self>, turn_id: String) {
        let limit = self.settings.limits.stall_ms;
        let mut wait = limit;
        loop {
            sleep(Duration::from_millis(wait)).await;
            let mut state = self.state();
            let Some(turn) = state
                .turn
                .as_mut()
                .filter(|turn| turn.id == turn_id && !turn.finishing && !turn.stopped)
            else {
                return;
            };
            let silent = now_ms().saturating_sub(turn.last_activity);
            if silent >= limit && !turn.is_busy() {
                turn.stalled = true;
                self.hub.diagnostic(
                    &format!("Pi sent nothing for {silent} ms; ending turn {turn_id}."),
                    false,
                );
                break;
            }
            wait = if silent < limit {
                limit - silent
            } else {
                limit
            };
        }
        for command in ["clear_queue", "abort"] {
            let _ = self
                .process()
                .request(json!({ "type": command }), Some(REQUEST_LIMIT))
                .await;
        }
        self.finish_turn(
            &turn_id,
            Ending::new(Status::Failed, Some(failure("stalled", ""))),
        );
    }

    fn finish_turn(self: &Arc<Self>, turn_id: &str, ending: Ending) {
        let mut state = self.state();
        if state.turn.as_ref().is_some_and(|turn| turn.id == turn_id) {
            self.finish(&mut state, ending);
        }
    }

    fn finish(self: &Arc<Self>, state: &mut State, ending: Ending) {
        let Some(turn) = state.turn.as_mut().filter(|turn| !turn.finishing) else {
            return;
        };
        turn.finishing = true;
        self.hub.turn_ending();
        let changes = turn.complete_open_answers();
        self.report(state.turn.as_ref(), changes);
        if let Some(reason) = &ending.failure {
            let mut params = Record::new();
            params.insert("failure".into(), json!(reason));
            params.insert("exited".into(), json!(ending.exited));
            self.notify(state.turn.as_ref(), "error", params);
        }
        let thread = self.clone();
        tokio::spawn(async move {
            let stats = thread
                .process()
                .request(json!({ "type": "get_session_stats" }), Some(STATS_LIMIT))
                .await;
            if let Some(finished) = thread.finished_turn(stats, &ending) {
                thread.hub.save_turn(finished).await;
            }
            let idle = thread.end_turn(&ending);
            thread.turn_ended.notify_waiters();
            thread.hub.turn_ended();
            if idle {
                thread.hub.release_surplus();
            }
        });
    }

    fn finished_turn(&self, stats: Answer, ending: &Ending) -> Option<Value> {
        let state = self.state();
        if let Ok(stats) = stats {
            self.report(state.turn.as_ref(), usage_changes(&stats));
        }
        let turn = state.turn.as_ref().filter(|_| self.settings.saves_turns)?;
        Some(json!({
            "threadId": self.id(),
            "turnId": turn.id,
            "status": ending.status.name(),
            "items": turn.items(),
            "startedAt": turn.started_at,
        }))
    }

    fn end_turn(self: &Arc<Self>, ending: &Ending) -> bool {
        let mut state = self.state();
        let Some(turn) = state.turn.take() else {
            return false;
        };
        let mut outcome = json!({ "id": turn.id, "status": ending.status.name() });
        if ending.handled_command {
            outcome["handledCommand"] = json!(true);
        }
        let mut params = Record::new();
        params.insert("turn".into(), outcome);
        self.notify(None, "turn/completed", params);
        for record in state.held.take().unwrap_or_default() {
            self.apply(&mut state, record);
        }
        self.mark_idle(&mut state)
    }

    async fn wait_for_turn_end(&self) {
        loop {
            let ended = self.turn_ended.notified();
            tokio::pin!(ended);
            ended.as_mut().enable();
            if self.state().turn.is_none() {
                return;
            }
            ended.await;
        }
    }

    fn mark_idle(self: &Arc<Self>, state: &mut State) -> bool {
        if state.turn.is_some() || !state.registered {
            return false;
        }
        state.idle_since = now_ms();
        self.release_later(state);
        true
    }

    pub fn hold_for_turn(self: &Arc<Self>) -> Result<(), Failure> {
        let mut state = self.state();
        refuse_busy(&state)?;
        state.idle_since = 0;
        self.release_later(&mut state);
        Ok(())
    }

    pub fn silence(self: &Arc<Self>) {
        let mut state = self.state();
        state.turn = None;
        state.held = None;
        self.leave(&mut state);
    }

    pub fn release_later(self: &Arc<Self>, state: &mut State) {
        state.idle_wait += 1;
        let wait = state.idle_wait;
        let thread = self.clone();
        tokio::spawn(async move {
            sleep(Duration::from_millis(
                thread.settings.limits.idle_release_ms,
            ))
            .await;
            if thread.state().idle_wait == wait {
                thread.release_idle();
            }
        });
    }

    pub fn release_idle(self: &Arc<Self>) {
        {
            let mut state = self.state();
            if state.turn.is_some() || !state.registered {
                return;
            }
            if state.operations > 0 {
                self.release_later(&mut state);
                return;
            }
            self.leave(&mut state);
        }
        self.hub
            .output
            .event("idleReleased", json!({ "threadId": self.id() }));
        tokio::spawn(self.clone().close(true));
    }

    pub fn leave(self: &Arc<Self>, state: &mut State) {
        state.registered = false;
        state.closed = true;
        state.idle_wait += 1;
        self.hub.leave(self);
    }

    pub async fn close(self: Arc<Self>, keep_empty: bool) {
        self.process().stop().await;
        if keep_empty {
            session::keep_empty(self.id());
        }
        self.hub.closed(self.id());
    }

    fn on_closed(self: &Arc<Self>, reason: Failure) {
        let mut state = self.state();
        if state.closed || self.process().is_stopping() {
            return;
        }
        if !state.registered {
            state.closed = true;
            self.hub.report_failed_start(&reason);
            return;
        }
        self.leave(&mut state);
        let ending = match &state.turn {
            Some(turn) if turn.stopped && reason.kind == "closed" => {
                Ending::new(Status::Interrupted, None)
            }
            _ => Ending {
                exited: true,
                ..Ending::new(Status::Failed, Some(reason.clone()))
            },
        };
        self.finish(&mut state, ending);
        let thread = self.clone();
        tokio::spawn(async move {
            session::keep_empty(thread.id());
            thread.hub.closed(thread.id());
            thread.wait_for_turn_end().await;
            thread.hub.report_exit(thread.id(), &reason);
        });
    }

    pub fn prompt(
        self: &Arc<Self>,
        turn_id: Option<String>,
        user_text: &str,
        mut prompt: Value,
    ) -> Answer {
        let mut state = self.state();
        refuse_busy(&state)?;
        if !state.registered {
            return Err(refusal("unknownSession"));
        }
        let mut turn = Turn::new(turn_id.unwrap_or_else(uuid), false);
        let turn_id = turn.id.clone();
        turn.add_user_message(user_text);
        self.open_turn(&mut state, turn);
        drop(state);
        prompt["type"] = json!("prompt");
        let answered = Arc::new(OnceLock::new());
        tokio::spawn(
            self.clone()
                .send_prompt(turn_id.clone(), prompt, answered.clone()),
        );
        tokio::spawn(self.clone().watch_prompt(turn_id.clone(), answered));
        Ok(json!({ "turn": { "id": turn_id, "status": "inProgress" }, "turnId": turn_id }))
    }

    fn fail_prompt(self: &Arc<Self>, turn_id: &str, reason: Failure) {
        let stopped = self.state().turn.as_ref().is_some_and(|turn| turn.stopped);
        let exited = reason.kind == "closed" && !self.process().is_stopping();
        let ending = if exited && stopped {
            Ending::new(Status::Interrupted, None)
        } else {
            Ending {
                exited,
                ..Ending::new(Status::Failed, Some(reason))
            }
        };
        self.finish_turn(turn_id, ending);
    }

    async fn send_prompt(
        self: Arc<Self>,
        turn_id: String,
        prompt: Value,
        answered: Arc<OnceLock<()>>,
    ) {
        let thread = self.clone();
        let _ = self
            .process()
            .request_then(prompt, None, move |answer| {
                let _ = answered.set(());
                match answer {
                    Ok(data) if text(data, "disposition") == Some("handled") => thread.finish_turn(
                        &turn_id,
                        Ending {
                            handled_command: true,
                            ..Ending::new(Status::Completed, None)
                        },
                    ),
                    Ok(_) => {}
                    Err(reason) => thread.fail_prompt(&turn_id, reason.clone()),
                }
            })
            .await;
    }

    async fn watch_prompt(self: Arc<Self>, turn_id: String, answered: Arc<OnceLock<()>>) {
        let limit = Duration::from_millis(self.settings.limits.request_ms);
        sleep(limit).await;
        let waiting_on_user = |thread: &Thread| {
            thread
                .state()
                .turn
                .as_ref()
                .filter(|turn| turn.id == turn_id)
                .map(|turn| turn.waiting_on_user > 0)
        };
        if answered.get().is_some() || waiting_on_user(&self).is_none() {
            return;
        }
        let state = self
            .process()
            .request(json!({ "type": "get_state" }), Some(limit))
            .await;
        if answered.get().is_some() {
            return;
        }
        match state {
            Ok(state) => {
                let working = flag(&state, "isStreaming") || flag(&state, "isCompacting");
                if !working && waiting_on_user(&self) != Some(true) {
                    self.fail_prompt(&turn_id, failure("timeout", "prompt"));
                }
            }
            Err(reason) => self.fail_prompt(&turn_id, reason),
        }
    }

    pub async fn steer(
        self: &Arc<Self>,
        expected: Option<String>,
        user_text: String,
        mut prompt: Value,
    ) -> Answer {
        let accepts = |state: &State| matches!(&state.turn, Some(turn) if turn.accepts_steer(expected.as_deref()));
        if !accepts(&self.state()) {
            return Err(refusal(STEER_CHANGED));
        }
        prompt["type"] = json!("steer");
        let message = text(&prompt, "message").unwrap_or("").to_string();
        let limit = Duration::from_millis(self.settings.limits.request_ms);
        let thread = self.clone();
        let turn_id = expected.clone();
        let kept = Arc::new(OnceLock::new());
        let keep = kept.clone();
        let answer = self
            .process()
            .request_then(prompt, Some(limit), move |answer| {
                let mut state = thread.state();
                if answer.is_ok()
                    && let Some(turn) = &mut state.turn
                    && turn.accepts_steer(turn_id.as_deref())
                {
                    turn.add_user_message(&user_text);
                    let _ = keep.set(());
                }
            })
            .await;
        if let Err(reason) = answer {
            if reason.kind == "timeout" {
                self.drop_steer(&message, || accepts(&self.state())).await;
            }
            return Err(reason);
        }
        if kept.get().is_none() {
            let _ = self.clear_queue().await;
            return Err(refusal(STEER_CHANGED));
        }
        Ok(json!({ "turn": { "id": expected, "status": "inProgress" }, "turnId": expected }))
    }

    async fn clear_queue(&self) -> Answer {
        self.process()
            .request(json!({ "type": "clear_queue" }), Some(REQUEST_LIMIT))
            .await
    }

    async fn drop_steer(&self, message: &str, accepts: impl Fn() -> bool) {
        let Ok(cleared) = self.clear_queue().await else {
            return;
        };
        let mut steering: Vec<&str> = list(&cleared, "steering")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        if let Some(index) = steering.iter().position(|steer| *steer == message) {
            steering.remove(index);
        }
        for steer in steering {
            if !accepts() {
                return;
            }
            let sent = self
                .process()
                .request(steer_input(steer), Some(REQUEST_LIMIT))
                .await;
            if let Err(reason) = sent {
                self.hub.diagnostic(&reason.describe(), false);
            }
        }
    }

    pub async fn interrupt(&self) -> Answer {
        match &mut self.state().turn {
            Some(turn) => turn.stopped = true,
            None => return Ok(json!({})),
        }
        self.clear_queue().await?;
        self.process()
            .request(json!({ "type": "abort" }), Some(REQUEST_LIMIT))
            .await?;
        Ok(json!({}))
    }

    pub async fn stats(&self) -> Answer {
        self.process()
            .request(json!({ "type": "get_session_stats" }), Some(STATS_LIMIT))
            .await
    }

    pub fn report_usage(&self, stats: &Value) {
        let state = self.state();
        self.report(state.turn.as_ref(), usage_changes(stats));
    }
}
