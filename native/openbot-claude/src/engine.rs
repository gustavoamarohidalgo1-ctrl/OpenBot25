use crate::activity::Timing;
use crate::logic::{self, PlanState, Subagents, helper, helper_document, initial_state};
use crate::process::Cli;
use crate::stream::Stream;
use crate::wire::{self, Failure, flag, localized, notify, now_ms, record, text};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{oneshot, watch};

pub const NOT_RUNNING: &str = "Claude Agent SDK is not running.";
const IDLE_LIMIT: usize = 1;

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

pub fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct Host {
    pub fields: Value,
}

impl Host {
    pub fn text(&self, name: &str) -> &str {
        text(&self.fields, name).unwrap_or_default()
    }

    pub fn optional(&self, name: &str) -> Option<&str> {
        text(&self.fields, name).filter(|value| !value.is_empty())
    }

    pub fn user_setup(&self) -> bool {
        flag(&self.fields, "userSetup")
    }

    pub fn provider_environment(&self, on_api_key: bool) -> Map<String, Value> {
        let mut environment = record(self.fields.get("agentEnvironment"));
        if on_api_key && let Some(key) = self.optional("fallbackApiKey") {
            environment.insert("ANTHROPIC_API_KEY".to_string(), json!(key));
        }
        environment
    }

    pub fn cli_environment(&self, on_api_key: bool) -> Map<String, Value> {
        let mut environment = record(self.fields.get("cliEnvironment"));
        environment.extend(self.provider_environment(on_api_key));
        environment
    }

    pub fn sign_in_key(&self) -> String {
        record(self.fields.get("agentEnvironment"))
            .get("CLAUDE_CONFIG_DIR")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    pub fn config_directory(&self) -> PathBuf {
        PathBuf::from(self.text("configDirectory"))
    }

    pub fn state_directory(&self) -> Option<PathBuf> {
        self.optional("stateDirectory").map(PathBuf::from)
    }
}

pub struct Prompt {
    pub requested_id: Option<String>,
    pub message: Value,
    pub retries: u32,
}

pub enum HostCallEnd {
    Stopped,
    Stalled,
}

pub struct Turn {
    pub id: String,
    pub unprompted: bool,
    pub flags: Map<String, Value>,
    pub stream: Stream,
    pub tool_calls: IndexMap<String, (String, Value)>,
    pub message_ids: IndexSet<String>,
    pub untaken_steers: IndexSet<String>,
    pub prompt: Option<Prompt>,
    pub host_calls: HashMap<u64, oneshot::Sender<HostCallEnd>>,
    pub host_requests: i64,
    pub person_requests: i64,
    pub last_activity: i64,
    pub host_calls_stopped_at: Option<i64>,
}

impl Turn {
    pub fn is(&self, name: &str) -> bool {
        self.flags.get(name) == Some(&Value::Bool(true))
    }

    pub fn set(&mut self, name: &str, value: Value) {
        self.flags.insert(name.to_string(), value);
    }
}

pub struct RefusedTurn {
    pub turn_id: String,
    pub prompt_uuid: String,
}

#[derive(Default)]
pub struct Recovery {
    pub servers: Vec<String>,
    pub retries: Vec<Value>,
    pub running: bool,
    pub primed: bool,
}

pub struct UnreadSteer {
    pub delivery_id: String,
    pub turn_id: String,
}

pub enum Control {
    Pending,
    Asked(String),
    Cancelled,
}

pub struct Runtime {
    pub id: String,
    pub config: Value,
    pub first_party_api: bool,
    pub custom_api_host: Value,
    pub usage_counter_id: String,
    pub fields: Map<String, Value>,
    pub request_usage: Map<String, Value>,
    pub context_request: u64,
    pub applied_effort: Option<String>,
    pub applied_fast_mode: Option<bool>,
    pub cli: Arc<Cli>,
    pub turn: Option<Turn>,
    pub idle_timer: Option<u64>,
    pub idle_since: i64,
    pub plan: PlanState,
    pub subagents: Subagents,
    pub background_tasks: i64,
    pub background_roster: Value,
    pub unreported_tasks: Value,
    pub awaits_result_turn: bool,
    pub task_turns: IndexMap<String, Option<String>>,
    pub ended_task_turns: Vec<Value>,
    pub ended_task_reports: Vec<Value>,
    pub last_output: i64,
    pub prompt_ids: Vec<String>,
    pub unread_steers: IndexMap<String, UnreadSteer>,
    pub stream_id: Option<String>,
    pub thinking_blocks: HashMap<i64, String>,
    pub mcp_config_file: Option<PathBuf>,
    pub settings_file: Option<PathBuf>,
    pub open_id: String,
    pub refused_turn: Option<RefusedTurn>,
    pub verifying_drop: bool,
    pub recovery: Option<Recovery>,
    pub controls: HashMap<String, Control>,
}

impl Runtime {
    pub fn persists(&self) -> bool {
        flag(&self.config, "persistSession")
    }

    pub fn is(&self, name: &str) -> bool {
        self.fields.get(name) == Some(&Value::Bool(true))
    }

    pub fn holds_background_work(&self) -> bool {
        self.background_tasks > 0 || self.awaits_result_turn
    }

    pub fn take_prompt(&mut self, uuid: &str) {
        if let Ok(kept) = logic::pure(
            "takePrompt",
            json!({ "ids": self.prompt_ids, "uuid": uuid }),
        ) {
            self.prompt_ids = wire::strings(Some(&kept));
        }
    }

    pub fn prompt_uuid(&self, requested: Option<&str>) -> String {
        helper(
            "claudePromptUuid",
            json!({ "requested": requested, "promptIds": self.prompt_ids }),
        )
        .ok()
        .and_then(|uuid| uuid.as_str().map(str::to_string))
        .unwrap_or_else(wire::random_uuid)
    }

    fn task_origins(&self) -> Vec<Value> {
        self.task_turns
            .iter()
            .map(|(task_id, origin)| json!({ "taskId": task_id, "origin": origin }))
            .collect()
    }

    fn lost_background_work(&self) -> Option<Value> {
        helper_document(
            "lostBackgroundWork",
            json!({
                "hasActiveTurn": self.turn.is_some(),
                "persistSession": self.persists(),
                "profileGeneration": flag(&self.config, "profileGeneration"),
                "backgroundRoster": self.background_roster,
                "unreportedTasks": self.unreported_tasks,
                "endedTaskTurns": self.ended_task_turns,
                "taskTurns": self.task_origins(),
            }),
        )
        .ok()
        .filter(|work| !work.is_null())
    }

    pub fn plan_input(&self) -> Value {
        let mut input = self.fields.clone();
        for (name, value) in [
            ("id", json!(self.id)),
            (
                "outputSchema",
                json!(
                    self.config
                        .get("outputSchema")
                        .is_some_and(Value::is_object)
                ),
            ),
            ("workspaceOnly", json!(flag(&self.config, "workspaceOnly"))),
            (
                "appliedFastMode",
                json!(self.applied_fast_mode == Some(true)),
            ),
            ("requestUsage", Value::Object(self.request_usage.clone())),
            ("streamId", json!(self.stream_id)),
            ("taskTurns", Value::Array(self.task_origins())),
            (
                "background",
                json!({
                    "count": self.background_tasks,
                    "roster": self.background_roster,
                    "unreported": self.unreported_tasks,
                }),
            ),
            (
                "activeTurn",
                self.turn.as_ref().map_or(Value::Null, Turn::plan_input),
            ),
        ] {
            input.insert(name.to_string(), value);
        }
        Value::Object(input)
    }
}

impl Turn {
    fn plan_input(&self) -> Value {
        let mut input = self.flags.clone();
        for (name, value) in [
            ("id", json!(self.id)),
            ("unprompted", json!(self.unprompted)),
            ("streamHasText", json!(self.stream.has_text())),
            ("promptPresent", json!(self.prompt.is_some())),
            (
                "promptUuid",
                self.prompt
                    .as_ref()
                    .and_then(|prompt| prompt.message.get("uuid"))
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
            ("messageIds", self.message_ids.iter().cloned().collect()),
            ("untakenSteerIdsCount", json!(self.untaken_steers.len())),
            (
                "toolCalls",
                self.tool_calls
                    .iter()
                    .map(|(id, (name, input))| json!({ "id": id, "name": name, "input": input }))
                    .collect(),
            ),
        ] {
            input.insert(name.to_string(), value);
        }
        Value::Object(input)
    }
}

pub enum TurnError {
    None,
    Text(String),
    Localized(Value),
    Thrown(Failure),
}

impl TurnError {
    pub fn text(message: impl Into<String>) -> Self {
        let message = message.into();
        if message.is_empty() {
            Self::None
        } else {
            Self::Text(message)
        }
    }

    pub fn localized(key: &str, params: Value) -> Self {
        Self::Localized(localized(key, params))
    }

    pub fn stalled() -> Self {
        Self::localized("error.agent.turnStalled", json!({ "provider": "claude" }))
    }

    fn message(&self) -> String {
        match self {
            Self::None | Self::Localized(_) => String::new(),
            Self::Text(message) => message.clone(),
            Self::Thrown(failure) => format!("Error: {}", failure.message_text()),
        }
    }
}

#[derive(Default)]
pub struct State {
    pub running: bool,
    pub settings: Value,
    pub timing: Timing,
    pub host: Arc<Host>,
    pub runtimes: HashMap<u64, Runtime>,
    pub threads: IndexMap<String, u64>,
    pub released: HashMap<String, Value>,
    pub closing: HashMap<String, watch::Receiver<bool>>,
    pub openings: HashMap<String, watch::Receiver<Option<Result<(), Failure>>>>,
    pub resumes: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    pub turn_starts: HashMap<String, u32>,
    pub lost: HashMap<String, (u64, Value)>,
    pub capabilities: HashMap<String, Value>,
    pub sdk_values: HashMap<String, String>,
    pub listed_models: HashSet<String>,
    pub missing: HashSet<String>,
    pub sandboxless: HashSet<String>,
    pub drops: HashMap<String, Value>,
    pub taken_prompts: HashMap<String, Vec<String>>,
    pub sign_ins: HashMap<String, Value>,
    pub restarts: u64,
    pub on_api_key: bool,
    pub cli_api_key: bool,
    pub account_read: bool,
    next_key: u64,
}

impl State {
    pub fn next_key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    pub fn setting(&self, name: &str) -> Value {
        self.settings.get(name).cloned().unwrap_or(Value::Null)
    }

    pub fn key_of(&self, thread_id: &str) -> Option<u64> {
        self.threads.get(thread_id).copied()
    }

    pub fn current(&self, thread_id: &str) -> Option<&Runtime> {
        self.runtimes.get(&self.key_of(thread_id)?)
    }

    pub fn is_current(&self, key: u64) -> bool {
        self.runtimes.contains_key(&key)
    }

    pub fn require(&self, thread_id: &str) -> Result<u64, Failure> {
        if let Some(key) = self.key_of(thread_id) {
            return Ok(key);
        }
        if self.sandboxless.contains(thread_id) {
            return Err(Failure::localized(
                "failed",
                "error.agent.claudeNoSandbox",
                json!({}),
            ));
        }
        Err(Failure::plain(format!(
            "Unknown Claude thread: {thread_id}"
        )))
    }

    pub fn is_released(&self, thread_id: &str) -> bool {
        self.released.contains_key(thread_id) && !self.threads.contains_key(thread_id)
    }

    fn is_idle(&self, runtime: &Runtime) -> bool {
        runtime.turn.is_none() && !self.turn_starts.contains_key(&runtime.id)
    }

    pub fn add(&mut self, key: u64, runtime: Runtime) {
        self.released.remove(&runtime.id);
        self.threads.insert(runtime.id.clone(), key);
        self.runtimes.insert(key, runtime);
        self.arm(key);
    }

    pub fn disarm(&mut self, key: u64) {
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            runtime.idle_timer = None;
        }
    }

    fn arm(&mut self, key: u64) {
        let timer = self.next_key();
        let delay = u64::try_from(self.timing.idle_release).unwrap_or_default();
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        if !runtime.persists() || runtime.background_tasks > 0 {
            runtime.idle_timer = None;
            return;
        }
        runtime.idle_timer = Some(timer);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let mut state = state();
            let due = state
                .runtimes
                .get(&key)
                .is_some_and(|runtime| runtime.idle_timer == Some(timer));
            if !due {
                return;
            }
            state.disarm(key);
            let idle = state
                .runtimes
                .get(&key)
                .is_some_and(|runtime| state.is_idle(runtime));
            if idle {
                state.release(key);
            }
        });
    }

    pub fn await_own_turn(&mut self, key: u64) {
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            runtime.idle_since = 0;
        }
        self.arm(key);
    }

    pub fn mark_idle(&mut self, key: u64) {
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            runtime.idle_since = now_ms();
        }
        self.arm(key);
        self.release_idle_over(IDLE_LIMIT);
    }

    pub fn release_idle_over(&mut self, limit: usize) {
        let mut idle: Vec<(i64, u64)> = self
            .threads
            .values()
            .filter_map(|key| {
                let runtime = self.runtimes.get(key)?;
                (runtime.idle_timer.is_some() && runtime.idle_since > 0 && self.is_idle(runtime))
                    .then_some((runtime.idle_since, *key))
            })
            .collect();
        idle.sort_by_key(|(since, _)| *since);
        let released = idle.len().saturating_sub(limit);
        for (_, key) in idle.into_iter().take(released) {
            self.release(key);
        }
    }

    pub fn release_quiet(&mut self, quiet_for: i64) {
        let now = now_ms();
        let quiet: Vec<u64> = self
            .threads
            .values()
            .copied()
            .filter(|key| {
                self.runtimes.get(key).is_some_and(|runtime| {
                    self.is_idle(runtime)
                        && runtime.persists()
                        && runtime.background_tasks > 0
                        && now.saturating_sub(runtime.last_output) >= quiet_for
                })
            })
            .collect();
        for key in quiet {
            let Some(runtime) = self.runtimes.get(&key) else {
                continue;
            };
            let fields = json!({
                "threadId": runtime.id,
                "backgroundTasks": runtime.background_tasks,
                "quietForMinutes": now.saturating_sub(runtime.last_output).div_euclid(60_000),
            });
            self.release(key);
            wire::warn(
                "Closed a Claude thread with quiet background work, because memory is low.",
                fields,
            );
        }
    }

    pub fn begin_turn_start(&mut self, thread_id: &str) {
        *self.turn_starts.entry(thread_id.to_string()).or_default() += 1;
    }

    pub fn end_turn_start(&mut self, thread_id: &str) {
        if let Some(count) = self.turn_starts.get_mut(thread_id) {
            *count -= 1;
            if *count == 0 {
                self.turn_starts.remove(thread_id);
            }
        }
        if let Some(key) = self.key_of(thread_id)
            && self
                .runtimes
                .get(&key)
                .is_some_and(|runtime| runtime.turn.is_none() && runtime.idle_timer.is_none())
        {
            self.arm(key);
        }
    }

    pub fn release(&mut self, key: u64) {
        if let Some(runtime) = self.runtimes.get(&key) {
            self.released
                .insert(runtime.id.clone(), runtime.config.clone());
        }
        self.close(key);
    }

    pub fn release_or_close(&mut self, key: u64) {
        if self.runtimes.get(&key).is_some_and(Runtime::persists) {
            self.release(key);
        } else {
            self.close(key);
        }
    }

    pub fn close(&mut self, key: u64) {
        let Some(id) = self.runtimes.get(&key).map(|runtime| runtime.id.clone()) else {
            return;
        };
        if self.threads.get(&id) == Some(&key) {
            self.threads.shift_remove(&id);
        }
        self.stop_background(key);
        let mut stopped = false;
        if let Some(turn) = self
            .runtimes
            .get(&key)
            .and_then(|runtime| runtime.turn.as_ref())
        {
            stopped = turn.is("stopRequested");
            let stalled = turn.is("stalled");
            self.settle_tool_calls(key);
            if stalled {
                self.complete_turn(key, "failed", TurnError::stalled(), true);
            } else {
                self.complete_turn(key, "interrupted", TurnError::None, true);
            }
        }
        let Some(mut runtime) = self.runtimes.remove(&key) else {
            return;
        };
        if !stopped {
            report_unread(&mut runtime);
        }
        self.report_state(&id);
        self.end_process(id, runtime);
    }

    fn stop_background(&mut self, key: u64) {
        let changes = self
            .runtimes
            .get_mut(&key)
            .map(|runtime| runtime.subagents.stop())
            .unwrap_or_default();
        for change in changes {
            self.report_subagents(key, Some(change));
        }
        if self
            .runtimes
            .get(&key)
            .is_some_and(Runtime::holds_background_work)
        {
            if let Some(runtime) = self.runtimes.get_mut(&key) {
                runtime.background_tasks = 0;
                runtime.awaits_result_turn = false;
            }
            self.report_background(key, true);
        }
    }

    pub fn stop_all(&mut self) {
        self.threads.clear();
        self.released.clear();
        self.lost.clear();
        self.sandboxless.clear();
        let runtimes: Vec<Runtime> = self.runtimes.drain().map(|(_, runtime)| runtime).collect();
        for runtime in runtimes {
            self.end_process(runtime.id.clone(), runtime);
        }
    }

    fn end_process(&mut self, id: String, mut runtime: Runtime) {
        let (ended, closing) = watch::channel(false);
        let earlier = self.closing.insert(id.clone(), closing);
        for (_, control) in runtime.controls.drain() {
            if let Control::Asked(callback_id) = control {
                wire::cancel(&callback_id);
            }
        }
        let files: Vec<PathBuf> = [runtime.mcp_config_file.take(), runtime.settings_file.take()]
            .into_iter()
            .flatten()
            .collect();
        let open_id = runtime.open_id.clone();
        let cli = runtime.cli.clone();
        drop(runtime);
        tokio::spawn(async move {
            if let Some(mut earlier) = earlier {
                let _ = earlier.wait_for(|ended| *ended).await;
            }
            for file in files {
                let _ = std::fs::remove_file(file);
            }
            cli.close().await;
            notify("openbot/claude/closed", json!({ "openId": open_id }));
            ended.send_replace(true);
            let mut state = state();
            if state
                .closing
                .get(&id)
                .is_some_and(|closing| *closing.borrow())
            {
                state.closing.remove(&id);
            }
        });
    }

    pub fn end_failed_query(&mut self, key: u64, failure: &Failure) -> bool {
        let Some(runtime) = self.runtimes.get(&key) else {
            return false;
        };
        let id = runtime.id.clone();
        let message = failure.message_text();
        if logic::reports_missing_session(&message) {
            self.missing.insert(id.clone());
        }
        let sandbox_unavailable =
            helper("errorFlags", json!({ "text": format!("Error: {message}") }))
                .is_ok_and(|flags| flag(&flags, "sandboxUnavailable"));
        if !sandbox_unavailable && !runtime.is("answered") {
            self.complete_turn(key, "failed", TurnError::Thrown(failure.clone()), false);
            return true;
        }
        wire::warn(
            if sandbox_unavailable {
                "Claude cannot start its sandbox for a Workspace only thread."
            } else {
                "A Claude query failed."
            },
            json!({ "threadId": id, "error": format!("Error: {message}") }),
        );
        let has_turn = runtime.turn.is_some();
        if let Some(work) = runtime.lost_background_work() {
            self.lost.insert(id.clone(), (key, work));
        }
        if sandbox_unavailable && !has_turn && !runtime.persists() {
            self.sandboxless.insert(id);
        }
        self.stop_background(key);
        self.settle_tool_calls(key);
        self.complete_turn(key, "failed", TurnError::Thrown(failure.clone()), true);
        self.release_or_close(key);
        false
    }

    pub fn exit(&mut self, failure: &Failure) {
        if self.running {
            self.running = false;
            wire::exit(failure);
        }
    }

    pub fn report_background(&mut self, key: u64, closed: bool) {
        let Some(runtime) = self.runtimes.get(&key) else {
            return;
        };
        let mut params = Map::new();
        params.insert("threadId".to_string(), json!(runtime.id));
        params.insert("running".to_string(), json!(runtime.background_tasks > 0));
        if closed {
            params.insert("closed".to_string(), json!(true));
            if self
                .lost
                .get(&runtime.id)
                .is_some_and(|(owner, _)| *owner == key)
            {
                params.insert("lost".to_string(), json!(true));
            } else {
                self.lost.remove(&runtime.id);
            }
        }
        notify("openbot/background-work", Value::Object(params));
    }

    pub fn report_state(&self, thread_id: &str) {
        let runtime = self.current(thread_id);
        notify(
            "openbot/claude/state",
            json!({
                "threadId": thread_id,
                "open": runtime.is_some(),
                "turnId": runtime.and_then(|runtime| runtime.turn.as_ref()).map(|turn| &turn.id),
                "backgroundTasks": runtime.map_or(0, |runtime| runtime.background_tasks),
                "awaitsResultTurn": runtime.is_some_and(|runtime| runtime.awaits_result_turn),
            }),
        );
    }

    pub fn report_subagents(&self, key: u64, change: Option<Value>) {
        let (Some(runtime), Some(change)) = (self.runtimes.get(&key), change) else {
            return;
        };
        if change.is_null() {
            return;
        }
        notify(
            "turn/subagents/updated",
            json!({
                "threadId": runtime.id,
                "turnId": change["turnId"],
                "subagents": change["subagents"],
            }),
        );
    }

    pub fn update_stream(&mut self, key: u64, update: Value) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        let Some(turn) = runtime.turn.as_mut() else {
            return;
        };
        for event in turn.stream.update(update) {
            let mut params = Map::new();
            params.insert("threadId".to_string(), json!(runtime.id));
            params.insert("turnId".to_string(), json!(turn.id));
            params.extend(record(event.get("params")));
            notify(
                text(&event, "method").unwrap_or_default(),
                Value::Object(params),
            );
        }
    }

    pub fn begin_turn(&mut self, key: u64, turn_id: &str, unprompted: bool) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        let started = helper(
            "beginTurnPlan",
            json!({
                "threadId": runtime.id,
                "turnId": turn_id,
                "unprompted": unprompted,
                "endedTaskTurns": std::mem::take(&mut runtime.ended_task_turns),
                "endedTaskReports": std::mem::take(&mut runtime.ended_task_reports),
            }),
        );
        if !unprompted {
            runtime
                .fields
                .insert("subagentLimit".to_string(), Value::Null);
        }
        runtime.turn = Some(Turn {
            id: turn_id.to_string(),
            unprompted,
            flags: initial_state("claudeTurn"),
            stream: Stream::new(turn_id),
            tool_calls: IndexMap::new(),
            message_ids: IndexSet::new(),
            untaken_steers: IndexSet::new(),
            prompt: None,
            host_calls: HashMap::new(),
            host_requests: 0,
            person_requests: 0,
            last_activity: now_ms(),
            host_calls_stopped_at: None,
        });
        runtime.fields.insert("nextTurnId".to_string(), Value::Null);
        runtime.awaits_result_turn = false;
        runtime.unreported_tasks = json!([]);
        runtime.plan.start_turn();
        let id = runtime.id.clone();
        self.disarm(key);
        self.report_state(&id);
        if let Ok(started) = started {
            notify("turn/started", started["params"].clone());
        }
    }

    pub fn output_turn(&mut self, key: u64) {
        let Some(runtime) = self.runtimes.get(&key) else {
            return;
        };
        if runtime.turn.is_none() {
            let turn_id = runtime
                .fields
                .get("nextTurnId")
                .and_then(Value::as_str)
                .map_or_else(wire::random_uuid, str::to_string);
            self.begin_turn(key, &turn_id, true);
        }
    }

    pub fn report_tool_call(
        &self,
        key: u64,
        id: &str,
        name: &str,
        completed: bool,
        input: &Value,
        outcome: (Option<&str>, Option<&str>),
    ) {
        let Some(runtime) = self.runtimes.get(&key) else {
            return;
        };
        let Some(turn) = &runtime.turn else { return };
        if let Ok(event) = helper(
            "toolCallNotification",
            json!({
                "threadId": runtime.id,
                "turnId": turn.id,
                "id": id,
                "name": name,
                "completed": completed,
                "input": input,
                "failure": outcome.0,
                "output": outcome.1,
                "identifierLimit": self.setting("identifierLimit"),
                "messageTextLimit": self.setting("messageTextLimit"),
            }),
        ) {
            notify(
                text(&event, "method").unwrap_or_default(),
                event["params"].clone(),
            );
        }
    }

    pub fn settle_tool_calls(&mut self, key: u64) {
        let calls = self
            .runtimes
            .get_mut(&key)
            .and_then(|runtime| runtime.turn.as_mut())
            .map(|turn| std::mem::take(&mut turn.tool_calls))
            .unwrap_or_default();
        for (id, (name, _)) in calls {
            self.report_tool_call(key, &id, &name, true, &Value::Null, (None, None));
        }
    }

    fn uses_api_key(&self) -> bool {
        self.cli_api_key
            || self
                .host
                .cli_environment(self.on_api_key)
                .get("ANTHROPIC_API_KEY")
                .and_then(Value::as_str)
                .is_some_and(|key| !key.is_empty())
    }

    fn on_claude_account(&self) -> bool {
        self.sign_ins
            .get(&self.host.sign_in_key())
            .is_some_and(|status| {
                flag(status, "loggedIn") && text(status, "authMethod") == Some("claude.ai")
            })
    }

    fn completion_plan(
        &self,
        runtime: &Runtime,
        turn: &Turn,
        status: &str,
        error: &TurnError,
        process_ends: bool,
    ) -> Result<Value, Failure> {
        let present = !matches!(error, TurnError::None);
        let failed = present && status == "failed";
        let message = error.message();
        let exited = matches!(error, TurnError::Thrown(failure) if failure.process_exited);
        let mut flags = turn.flags.clone();
        flags.insert("id".to_string(), json!(turn.id));
        helper(
            "completeTurnAction",
            json!({
                "status": status,
                "runtimeCompacting": runtime.is("compacting"),
                "errorPresent": present,
                "errorText": message,
                "errorClasses": if exited { json!(["process_exited_nonzero"]) } else { json!([]) },
                "apiKey": failed && self.uses_api_key(),
                "firstPartyApi": runtime.first_party_api,
                "onClaudeAccount": failed && self.on_claude_account(),
                "openBotKey": failed
                    && self
                        .host
                        .provider_environment(self.on_api_key)
                        .get("ANTHROPIC_API_KEY")
                        .and_then(Value::as_str)
                        .is_some_and(|key| !key.is_empty()),
                "balanceDiagnostic": failed && logic::is_balance(&message),
                "customApiHost": runtime.custom_api_host,
                "turn": flags,
                "unread": {
                    "processEnds": process_ends,
                    "stopRequested": turn.is("stopRequested"),
                    "turnId": turn.id,
                    "entries": runtime
                        .unread_steers
                        .iter()
                        .map(|(message_id, steer)| json!({
                            "messageId": message_id,
                            "deliveryId": steer.delivery_id,
                            "turnId": steer.turn_id,
                        }))
                        .collect::<Vec<_>>(),
                },
            }),
        )
    }

    fn report_turn_error(&self, runtime: &Runtime, turn_id: &str, error: &TurnError, plan: &Value) {
        let raw = error.message();
        if flag(plan, "blocked") {
            wire::warn(
                "Cloudflare blocked a Claude request.",
                json!({ "error": raw }),
            );
        }
        let message = if text(plan, "errorKind") == Some("customBilling") {
            localized(
                "error.provider.claudeCustomEndpointBilling",
                json!({
                    "host": runtime.custom_api_host.as_str().unwrap_or_default(),
                    "detail": raw,
                }),
            )
        } else {
            let answer = logic::pure(
                "turnErrorMessage",
                json!({ "code": text(plan, "code"), "text": raw }),
            )
            .unwrap_or(Value::Null);
            match (text(&answer, "raw"), text(&answer, "key"), error) {
                (Some(_), _, TurnError::Localized(message)) => message.clone(),
                (None, Some(key), _) => localized(key, json!({ "provider": answer["provider"] })),
                _ => json!(raw),
            }
        };
        let mut params = Map::new();
        params.insert("threadId".to_string(), json!(runtime.id));
        params.insert("turnId".to_string(), json!(turn_id));
        if let Some(cause) = text(plan, "baseCauseCode") {
            params.insert("causeCode".to_string(), json!(cause));
        } else if flag(plan, "processExited") && message == json!(raw) {
            params.insert("processExited".to_string(), json!(true));
        }
        params.insert("message".to_string(), message);
        if flag(plan, "contentBlocked") {
            params.insert("contentBlocked".to_string(), json!(true));
        }
        if let Some(attempts) = plan.get("retryAttempts").filter(|value| !value.is_null()) {
            params.insert("retryAttempts".to_string(), attempts.clone());
        }
        notify("error", Value::Object(params));
    }

    pub fn complete_turn(&mut self, key: u64, status: &str, error: TurnError, process_ends: bool) {
        let Some(runtime) = self.runtimes.get(&key) else {
            return;
        };
        let Some(turn) = &runtime.turn else { return };
        let turn_id = turn.id.clone();
        let id = runtime.id.clone();
        let plan = self
            .completion_plan(runtime, turn, status, &error, process_ends)
            .unwrap_or_else(|_| {
                json!({
                    "completedTurn": { "id": turn_id, "status": status },
                    "error": Value::Null,
                })
            });
        if flag(&plan, "compactionFailed") {
            if let Some(runtime) = self.runtimes.get_mut(&key) {
                runtime
                    .fields
                    .insert("compacting".to_string(), json!(false));
            }
            notify(
                "openbot/context-compaction",
                json!({ "threadId": id, "status": "failed" }),
            );
        }
        self.update_stream(key, json!({ "kind": "finish" }));
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            runtime.refused_turn = plan
                .get("refusedTurn")
                .filter(|refused| refused.is_object())
                .map(|refused| RefusedTurn {
                    turn_id: text(refused, "turnId").unwrap_or_default().to_string(),
                    prompt_uuid: text(refused, "promptUuid").unwrap_or_default().to_string(),
                });
        }
        if status == "failed"
            && let (Some(runtime), Some(details)) = (
                self.runtimes.get(&key),
                plan.get("error").filter(|details| details.is_object()),
            )
        {
            self.report_turn_error(runtime, &turn_id, &error, details);
        }
        if status == "failed" || process_ends {
            turn_context("resend", &id);
        }
        let change = self
            .runtimes
            .get_mut(&key)
            .and_then(|runtime| runtime.subagents.end_turn(&turn_id));
        self.report_subagents(key, change);
        let mut unread_left = false;
        if let Some(runtime) = self.runtimes.get_mut(&key) {
            for message_id in wire::strings(plan.get("removeIds")) {
                runtime.unread_steers.shift_remove(&message_id);
            }
            unread_left = !runtime.unread_steers.is_empty();
            runtime.turn = None;
        }
        self.report_state(&id);
        notify(
            "turn/completed",
            json!({ "threadId": id, "turn": plan["completedTurn"] }),
        );
        if process_ends {
            return;
        }
        if unread_left {
            self.await_own_turn(key);
        } else {
            self.mark_idle(key);
        }
    }
}

fn report_unread(runtime: &mut Runtime) {
    let unread: Vec<Value> = runtime
        .unread_steers
        .drain(..)
        .map(|(_, steer)| json!({ "deliveryId": steer.delivery_id, "turnId": steer.turn_id }))
        .collect();
    let Ok(plan) = helper("unreadSteerGroups", json!({ "unread": unread })) else {
        return;
    };
    for group in plan["groups"].as_array().into_iter().flatten() {
        notify(
            "openbot/unread-steers",
            json!({
                "threadId": runtime.id,
                "turnId": group["turnId"],
                "unreadSteers": group["unreadSteers"],
            }),
        );
    }
}

pub fn turn_context(action: &str, thread_id: &str) {
    notify(
        "openbot/claude/turn-context",
        json!({ "threadId": thread_id, "action": action }),
    );
}
