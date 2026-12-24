use crate::agent::{Agent, Connection, NOT_RUNNING};
use crate::base::*;
use crate::configuration::Configuration;
use crate::history::Replay;
use crate::link::Link;
use crate::session::{Released, Thread, Turn};
use serde_json::{Value, json};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use tokio::task::{AbortHandle, spawn_local};

pub const TURN_STALL_MS: f64 = 300_000.0;
pub const FIRST_UPDATE_MS: f64 = 180_000.0;
const STEER_FIRST_ANSWER_MS: f64 = 10_000.0;
const CANCEL_DEADLINE_MS: f64 = 10_000.0;
const DELETE_THROWAWAY_MS: f64 = 3000.0;
const EXIT_TURN_MS: f64 = 1_000.0;
const SESSION_PROCESS_START_MS: f64 = 180_000.0;
const PARTIAL_LIST_RECHECK_MS: f64 = 5000.0;

pub type Boxed<T> = Pin<Box<dyn Future<Output = T>>>;

pub struct Task {
    abort: AbortHandle,
    pub done: Signal,
}

pub struct FireOnDrop(pub Signal);

impl Drop for FireOnDrop {
    fn drop(&mut self) {
        self.0.fire();
    }
}

impl Task {
    pub async fn interrupt(&self) {
        self.abort.abort();
        self.done.wait().await;
    }
}

#[derive(Default)]
pub struct Live {
    pub initialized: RefCell<Option<Settled<Outcome<()>>>>,
    pub capabilities: RefCell<Value>,
    pub start_timeout: Cell<Option<f64>>,
    pub models: RefCell<Vec<Value>>,
    pub listed_since: Cell<Option<f64>>,
    pub full_list_seen: Cell<bool>,
    pub signed_in: Cell<bool>,
    pub answered_once: Cell<bool>,
    pub probing: Cell<bool>,
    pub last_started: Cell<f64>,
}

pub struct Opening {
    pub turn: String,
    pub ended: Signal,
}

pub struct Client {
    pub link: Rc<Link>,
    pub config: Value,
    pub flavor_env: Value,
    pub turn_texts: Value,
    main: OnceCell<Rc<Agent>>,
    pub configuration: Configuration,
    scope: RefCell<Vec<AbortHandle>>,
    pub live: Live,
    pub threads: RefCell<indexmap::IndexMap<String, Rc<Thread>>>,
    pub released: RefCell<indexmap::IndexMap<String, Released>>,
    pub reopening: RefCell<HashMap<String, Settled<Outcome<()>>>>,
    pub starting: RefCell<HashMap<String, Settled<Outcome<Value>>>>,
    pub session_agents: RefCell<Vec<Rc<Agent>>>,
    pub agents: RefCell<HashMap<u64, std::rc::Weak<Agent>>>,
    pub replays: RefCell<HashMap<String, Rc<Replay>>>,
    pub usage_session: RefCell<Option<(Rc<Connection>, String)>>,
    pub usage_answer: RefCell<Option<Vec<String>>>,
    usage_lock: tokio::sync::Mutex<()>,
    usage_cancels: RefCell<HashMap<String, Signal>>,
    pub opening_turns: RefCell<HashMap<String, Opening>>,
    pub question_waits: RefCell<HashMap<String, Signal>>,
    pub permission_waits: RefCell<HashMap<String, Signal>>,
    pub permission_cancels: RefCell<HashSet<String>>,
    pub closed_sessions: RefCell<HashMap<String, f64>>,
    pub early_failures: RefCell<VecDeque<(f64, Value)>>,
    pub subagents: RefCell<Value>,
    pub subagent_threads: RefCell<indexmap::IndexMap<String, String>>,
    pub launches: RefCell<Value>,
    pub background_loads: RefCell<HashMap<String, (String, Vec<Value>)>>,
    discarded: RefCell<indexmap::IndexSet<String>>,
    pub turn_ended: tokio::sync::Notify,
    published: RefCell<Value>,
    pub closing: Cell<bool>,
}

pub fn native(module: &str, op: &str, input: Value) -> Value {
    let mut request = Rec::new();
    request.insert("op".to_owned(), json!(format!("{module}.{op}")));
    request.extend(record(input));
    let run = match module {
        "acpTurnLogic" => openbot_acp_logic::acp_turn_logic::run,
        "acpConfigurationFlow" => openbot_acp_logic::acp_configuration_flow::run,
        _ => openbot_acp_logic::acp_logic::run,
    };
    match run(Value::Object(request)) {
        Ok(Value::Object(mut answer)) => answer.remove("value").unwrap_or(Value::Null),
        _ => {
            eprintln!("ACP operation {op} failed.");
            Value::Null
        }
    }
}

pub fn logic(op: &str, input: Value) -> Value {
    native("acpLogic", op, input)
}

pub fn turn_logic(op: &str, input: Value) -> Value {
    native("acpTurnLogic", op, input)
}

pub fn helper(op: &str, input: Value) -> Value {
    let mut request = Rec::new();
    request.insert("op".to_owned(), json!(op));
    request.extend(record(input));
    let answer = openbot_acp_helpers::run(Value::Object(request)).ok();
    let value = answer
        .and_then(|answer| answer.get("value").cloned())
        .unwrap_or(Value::Null);
    match value.as_str() {
        Some(text) => serde_json::from_str(text).unwrap_or(Value::Null),
        None => value,
    }
}

pub fn failure_text(fault: &Fault) -> String {
    let text = logic(
        "failureText",
        json!({
            "isRequestError": fault.is_rpc(),
            "text": fault.shown(),
            "message": if fault.is_rpc() { fault.message.as_str() } else { "" },
            "data": fault.data,
        }),
    );
    text.as_str().map_or_else(|| fault.shown(), str::to_owned)
}

pub fn failure_detail(fault: &Fault) -> Option<String> {
    if !fault.is_rpc() {
        return None;
    }
    logic("failureDetail", json!({ "data": fault.data }))
        .as_str()
        .map(str::to_owned)
}

pub fn plain_failure_text(fault: &Fault) -> String {
    let text = failure_text(fault);
    text.strip_prefix("RequestError:")
        .map_or(text.clone(), |rest| js_trim_start(rest).to_owned())
}

fn plain_flavor(value: &Value) -> Value {
    match value {
        Value::Object(fields) if fields.contains_key("$fn") => Value::Bool(true),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, field)| (key.clone(), plain_flavor(field)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(plain_flavor).collect()),
        other => other.clone(),
    }
}

impl Client {
    pub fn new(link: Rc<Link>, config: Value) -> Rc<Self> {
        let flavor = config.get("flavor").cloned().unwrap_or(Value::Null);
        let flavor_env = turn_logic("flavorEnv", json!({ "flavor": plain_flavor(&flavor) }));
        let mut client = Client {
            link,
            configuration: Configuration::new(&flavor),
            config,
            flavor_env,
            turn_texts: Value::Null,
            main: OnceCell::new(),
            scope: RefCell::default(),
            live: Live::default(),
            threads: RefCell::default(),
            released: RefCell::default(),
            reopening: RefCell::default(),
            starting: RefCell::default(),
            session_agents: RefCell::default(),
            agents: RefCell::default(),
            replays: RefCell::default(),
            usage_session: RefCell::default(),
            usage_answer: RefCell::default(),
            usage_lock: tokio::sync::Mutex::new(()),
            usage_cancels: RefCell::default(),
            opening_turns: RefCell::default(),
            question_waits: RefCell::default(),
            permission_waits: RefCell::default(),
            permission_cancels: RefCell::default(),
            closed_sessions: RefCell::default(),
            early_failures: RefCell::default(),
            subagents: RefCell::new(crate::subagents::empty_state()),
            subagent_threads: RefCell::default(),
            launches: RefCell::new(json!([])),
            background_loads: RefCell::default(),
            discarded: RefCell::default(),
            turn_ended: tokio::sync::Notify::new(),
            published: RefCell::default(),
            closing: Cell::default(),
        };
        client.turn_texts = json!({
            "signInLost": client.t_label("error.provider.acpSignInLost"),
            "planUsedUp": client.t_label("error.provider.acpPlanUsedUp"),
            "connectionLost": client.t_label("error.provider.acpServerLost"),
            "noAnswer": client.t_label("error.provider.acpNoAnswer"),
            "retriedNote": client.t_label("status.provider.modelAttemptRetried"),
            "recovered": client.t("status.provider.modelRetryRecovered", json!({})),
        });
        let client = Rc::new(client);
        let _ = client.main.set(Agent::new(&client, true));
        client
    }
    pub fn main(&self) -> &Rc<Agent> {
        self.main.get().expect("the main agent is set in new")
    }
    pub fn provider(&self) -> String {
        owned_text(&self.config, "provider").unwrap_or_default()
    }
    pub fn command_name(&self) -> String {
        owned_text(&self.config, "command").unwrap_or_default()
    }
    pub fn label(&self) -> String {
        owned_text(&self.config, "label").unwrap_or_default()
    }
    pub fn setting(&self, name: &str) -> Option<f64> {
        number_of(&self.config, name)
    }
    pub fn request_timeout(&self) -> f64 {
        self.setting("requestTimeoutMs").unwrap_or(30_000.0)
    }
    pub fn open_limit(&self) -> f64 {
        self.setting("turnStallMs").unwrap_or(TURN_STALL_MS)
    }
    pub fn trait_of(&self, path: &str) -> &Value {
        let mut value = self.config.get("flavor").unwrap_or(&Value::Null);
        for name in path.split('.') {
            value = value.get(name).unwrap_or(&Value::Null);
        }
        value
    }
    pub fn has(&self, path: &str) -> bool {
        match self.trait_of(path) {
            Value::Null => false,
            Value::Bool(set) => *set,
            Value::String(text) => !text.is_empty(),
            Value::Number(number) => number.as_f64() != Some(0.0),
            _ => true,
        }
    }
    pub fn limit(&self, path: &str) -> Option<f64> {
        self.trait_of(path).as_f64()
    }
    pub fn matches(&self, path: &str, text: &str) -> bool {
        openbot_acp_logic::acp_logic::pattern_test(Some(self.trait_of(path)), text)
    }
    pub fn option(&self, name: &str) -> bool {
        self.config
            .get("options")
            .is_some_and(|options| flag_of(options, name.split('.').next().unwrap_or(name)))
    }
    pub async fn hook(&self, path: &str, args: Value) -> Outcome<Value> {
        if !self.has(path) {
            return Ok(Value::Null);
        }
        self.link
            .call("flavor", json!({ "name": path, "args": args }))
            .await
    }
    pub async fn error_hook(&self, path: &str, fault: &Fault, more: &[Value]) -> Value {
        let mut args = vec![json!({ "$error": fault.wire() })];
        args.extend_from_slice(more);
        self.hook(path, Value::Array(args))
            .await
            .unwrap_or(Value::Null)
    }
    pub async fn error_is(&self, path: &str, fault: &Fault) -> bool {
        self.error_hook(path, fault, &[]).await == Value::Bool(true)
    }
    pub async fn ask_option(
        &self,
        name: &str,
        args: Value,
        agent: Option<&Rc<Agent>>,
    ) -> Outcome<Value> {
        if !self.option(name) {
            return Ok(Value::Null);
        }
        self.link
            .call(
                "option",
                json!({ "name": name, "args": args, "agent": agent.map(|agent| agent.key) }),
            )
            .await
    }
    pub fn t(&self, key: &str, params: Value) -> String {
        let template = self
            .config
            .get("texts")
            .and_then(|texts| text_of(texts, key))
            .unwrap_or(key);
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let tail = &rest[start + 1..];
            let value = tail
                .find('}')
                .and_then(|end| params.get(&tail[..end]).map(|value| (end, value)));
            match value {
                Some((end, value)) => {
                    out.push_str(
                        &value
                            .as_str()
                            .map_or_else(|| js_number_text(value), str::to_owned),
                    );
                    rest = &tail[end + 1..];
                }
                None => {
                    out.push('{');
                    rest = tail;
                }
            }
        }
        out.push_str(rest);
        out
    }
    pub fn t_label(&self, key: &str) -> String {
        self.t(key, json!({ "provider": self.label() }))
    }
    pub fn text_fault(&self, key: &str) -> Fault {
        Fault::text(self.t_label(key))
    }
    pub fn warn(&self, message: &str, fields: Value) {
        self.link.log(
            "warn",
            message,
            merged(json!({ "provider": self.provider() }), fields),
        );
    }
    pub fn say(&self, text: String) {
        self.link.tell("diagnostic", json!({ "text": text }));
    }
    pub fn tell_exit(&self, fault: &Fault, ended: bool) {
        self.link
            .tell("exit", json!({ "fault": fault.wire(), "ended": ended }));
    }
    pub fn notify(&self, method: &str, params: Value) {
        self.link.notify(method, params);
    }
    pub async fn redacted(&self, text: &str) -> String {
        let answer = self.link.call("redact", json!({ "text": text })).await;
        answer
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| "[redacted]".to_owned())
    }
    pub fn fork(self: &Rc<Self>, work: impl Future<Output = ()> + 'static) -> Task {
        let done = Signal::default();
        let guard = FireOnDrop(done.clone());
        let handle = spawn_local(async move {
            let _guard = guard;
            work.await;
        });
        let abort = handle.abort_handle();
        let mut scope = self.scope.borrow_mut();
        scope.retain(|held| !held.is_finished());
        scope.push(abort.clone());
        Task { abort, done }
    }
    pub async fn shield<T: Clone + 'static>(work: impl Future<Output = T> + 'static) -> T {
        let answer = Settled::new();
        let inside = answer.clone();
        spawn_local(async move { inside.done(work.await) });
        answer.wait().await
    }
    pub fn thread(&self, id: &str) -> Option<Rc<Thread>> {
        self.threads.borrow().get(id).cloned()
    }
    pub fn need_thread(&self, id: &str) -> Outcome<Rc<Thread>> {
        self.thread(id)
            .ok_or_else(|| Fault::text(format!("Unknown ACP session: {id}")))
    }
    pub fn all_threads(&self) -> Vec<Rc<Thread>> {
        self.threads.borrow().values().cloned().collect()
    }
    pub fn holds(&self, thread: &Rc<Thread>) -> bool {
        self.thread(&thread.id)
            .is_some_and(|held| Rc::ptr_eq(&held, thread))
    }
    pub fn connection_of(&self, thread: &Thread) -> Outcome<Rc<Connection>> {
        match thread.transport() {
            Some(agent) => agent.require(),
            None => self.main().require(),
        }
    }
    pub fn capability(&self, path: &str) -> Value {
        let capabilities = self.live.capabilities.borrow();
        let mut value: &Value = &capabilities;
        for name in path.split('.') {
            value = value.get(name).unwrap_or(&Value::Null);
        }
        value.clone()
    }
    pub fn session_capability(&self, name: &str) -> bool {
        !self
            .capability(&format!("agentCapabilities.sessionCapabilities.{name}"))
            .is_null()
    }
    pub fn loads(&self) -> bool {
        self.capability("agentCapabilities.loadSession") == Value::Bool(true)
    }
    pub fn resumes(&self) -> bool {
        !self.has("loadInsteadOfResume") && self.session_capability("resume")
    }
    pub fn closes(&self) -> bool {
        self.session_capability("close")
    }
    pub fn deletes(&self) -> bool {
        self.session_capability("delete")
    }
    pub fn forces_close(&self) -> bool {
        let meta = self.capability("agentCapabilities.sessionCapabilities.close._meta");
        meta.get("cognition.ai/force") == Some(&Value::Bool(true))
    }
    pub fn close_params(&self, session: &str) -> Value {
        if self.forces_close() {
            return json!({ "sessionId": session, "_meta": { "cognition.ai/force": true } });
        }
        json!({ "sessionId": session })
    }
    pub fn takes_images(&self) -> bool {
        self.capability("agentCapabilities.promptCapabilities.image") == Value::Bool(true)
    }
    pub fn agent_version(&self) -> Option<String> {
        self.capability("agentInfo.version")
            .as_str()
            .map(str::to_owned)
    }
    pub fn reaches(&self, release: &str) -> bool {
        self.agent_version()
            .is_some_and(|version| crate::version::reaches_release(&version, release))
    }
    pub fn steers_by_prompt(&self) -> bool {
        if let Some(name) = self.trait_of("steerByPromptCapability").as_str()
            && self.capability("agentCapabilities._meta").get(name) == Some(&Value::Bool(true))
        {
            return true;
        }
        self.trait_of("steerByPromptSince")
            .as_str()
            .is_some_and(|since| self.reaches(since))
    }
    pub async fn steers(&self) -> bool {
        if !self.option("steer") {
            return false;
        }
        if !self.option("steers") {
            return true;
        }
        let capabilities = self.live.capabilities.borrow().clone();
        !capabilities.is_null()
            && self.ask_option("steers", json!([capabilities]), None).await == Ok(Value::Bool(true))
    }
    pub fn reads_after_answer(&self) -> bool {
        [
            "childSessionUpdates",
            "promptOpenForBackgroundTasks",
            "replyEvent",
        ]
        .iter()
        .any(|name| self.has(name))
    }
    pub fn uses_session_processes(&self) -> bool {
        if self.has("sessionProcesses") {
            return true;
        }
        match (
            self.trait_of("sessionProcessesBefore").as_str(),
            self.agent_version(),
        ) {
            (Some(before), Some(version)) => crate::version::older_version(&version, before),
            _ => false,
        }
    }
    pub fn takes_directories(&self) -> bool {
        self.has("workspaceAsAdditionalDirectory")
            || self.session_capability("additionalDirectories")
    }
    pub fn discard_session(&self, id: &str) {
        self.discarded.borrow_mut().insert(id.to_owned());
    }
    pub async fn timed<T>(
        &self,
        method: &str,
        work: impl Future<Output = Outcome<T>>,
    ) -> Outcome<T> {
        match within(self.request_timeout(), work).await {
            Some(answer) => answer,
            None => Err(self.late(method)),
        }
    }
    pub fn late(&self, method: &str) -> Fault {
        Fault::timeout(format!("{} request timed out: {method}", self.label()))
    }
    pub fn start_late(&self, timeout: f64) -> Fault {
        let seconds = js_round(timeout / 1000.0).to_string();
        Fault::timeout(self.t(
            "error.provider.acpStartTimedOut",
            json!({ "provider": self.label(), "seconds": seconds }),
        ))
    }
    pub async fn diagnostic(&self, text: &str, during_stop: bool) -> Value {
        if self.has("sdkHarness.failedSession") {
            let session = self
                .hook("sdkHarness.failedSession", json!([text]))
                .await
                .unwrap_or(Value::Null);
            let turn = session
                .as_str()
                .and_then(|id| self.thread(id))
                .and_then(|thread| thread.turn());
            if let Some(turn) = turn.filter(|turn| turn.data.is_null("sdkFailureAt")) {
                turn.data.set("sdkFailureAt", turn.data.count("text"));
            }
        }
        self.link
            .call(
                "agentDiagnostic",
                json!({ "text": text, "duringStop": during_stop }),
            )
            .await
            .unwrap_or(Value::Null)
    }
    pub async fn agent_exited(self: &Rc<Self>, agent: &Rc<Agent>, fault: Fault) {
        if agent.main {
            self.stop_all_subagents();
            let failed = async {
                while self
                    .all_threads()
                    .iter()
                    .any(|thread| thread.transport().is_none() && thread.turn().is_some())
                {
                    self.turn_ended.notified().await;
                }
            };
            within(EXIT_TURN_MS, failed).await;
            self.tell_exit(&fault, true);
            return;
        }
        for thread in self.all_threads() {
            if thread
                .transport()
                .is_some_and(|held| Rc::ptr_eq(&held, agent))
            {
                thread.needs_resume.set(true);
            }
        }
    }
    pub fn publish(&self) {
        let threads: Rec = self
            .all_threads()
            .iter()
            .map(|thread| {
                (
                    thread.id.clone(),
                    json!({
                        "turn": thread.turn().map(|turn| turn.id.clone()),
                        "model": thread.settings.borrow().model,
                        "work": self.works_until(thread),
                        "wait": thread.shows_command_wait.get(),
                    }),
                )
            })
            .collect();
        let opening: Vec<String> = self.opening_turns.borrow().keys().cloned().collect();
        let state = json!({
            "images": self.takes_images(),
            "reopens": self.resumes() || self.loads(),
            "opening": opening,
            "threads": threads,
        });
        if *self.published.borrow() != state {
            *self.published.borrow_mut() = state.clone();
            self.link.tell("state", state);
        }
    }
    pub fn start(self: &Rc<Self>, target: &Value) -> Outcome<Value> {
        if self.main().running() {
            return Ok(json!({}));
        }
        self.live.answered_once.set(false);
        self.main().start(target);
        Ok(json!({}))
    }
    pub async fn target(&self, argv: Option<Vec<String>>) -> Outcome<Value> {
        self.link.call("target", json!({ "argv": argv })).await
    }
    pub fn stop_turns_for_shutdown(&self) {
        for turn in self.all_threads().iter().filter_map(|thread| thread.turn()) {
            turn.data.set("stopped", true);
            turn.stop.fire();
        }
    }
    pub fn drop_open_turns(&self) {
        self.closing.set(true);
        for turn in self
            .all_threads()
            .iter()
            .filter_map(|thread| thread.turn())
            .filter(|turn| !turn.stopped() && !turn.completing.replace(true))
        {
            if let Some(task) = turn.task.borrow().as_ref() {
                task.abort.abort();
            }
        }
    }
    pub async fn stop(self: &Rc<Self>) {
        self.delete_throwaway_sessions().await;
        let leftovers = self.leftover_files().await;
        let main_ended = self.main().begin_stop();
        self.live.initialized.borrow_mut().take();
        let replays: Vec<_> = self
            .replays
            .borrow_mut()
            .drain()
            .map(|(_, replay)| replay)
            .collect();
        for replay in replays {
            replay.fail(None);
        }
        let released_threads: Vec<_> = self.released.borrow_mut().drain(..).collect();
        for (id, released) in released_threads {
            self.remember_prompts(&id, &released.prompts, released.throwaway);
        }
        let threads: Vec<Rc<Thread>> = self
            .threads
            .borrow_mut()
            .drain(..)
            .map(|(_, thread)| thread)
            .collect();
        for thread in &threads {
            thread.disarm();
            self.note_reload(thread);
            self.remember_thread_prompts(thread);
        }
        let closing = threads
            .iter()
            .map(|thread| thread.tools.close(self))
            .collect();
        each(closing).await;
        let mut agents: Vec<Rc<Agent>> = threads
            .iter()
            .filter_map(|thread| thread.transport())
            .collect();
        agents.append(&mut self.session_agents.borrow_mut());
        each(agents.iter().map(|agent| agent.stop()).collect()).await;
        self.starting.borrow_mut().clear();
        self.stop_all_subagents();
        self.link
            .call(
                "rejectRequests",
                json!({ "message": "ACP session stopped." }),
            )
            .await
            .ok();
        self.permission_cancels.borrow_mut().clear();
        self.link.call("tools.stop", json!({})).await.ok();
        main_ended.await;
        let tasks: Vec<_> = self.scope.borrow_mut().drain(..).collect();
        for task in tasks {
            task.abort();
        }
        for path in leftovers {
            let removed = tokio::fs::remove_dir_all(&path).await;
            if removed.is_err() {
                let _ = tokio::fs::remove_file(&path).await;
            }
        }
        self.live.capabilities.replace(Value::Null);
        self.publish();
    }
    async fn leftover_files(&self) -> Vec<String> {
        let mut ids: indexmap::IndexSet<String> = self.discarded.borrow_mut().drain(..).collect();
        if !self.has("sessionFiles") || self.deletes() {
            return Vec::new();
        }
        ids.extend(
            self.all_threads()
                .iter()
                .filter(|thread| thread.throwaway)
                .map(|thread| thread.id.clone()),
        );
        ids.extend(self.usage_session.borrow().iter().map(|(_, id)| id.clone()));
        ids.extend(self.configuration.take_probe());
        let mut files = Vec::new();
        for id in ids {
            let answer = self
                .link
                .call(
                    "flavor",
                    json!({ "name": "sessionFiles", "args": [{ "$argv": true }, id] }),
                )
                .await;
            files.extend(
                answer
                    .ok()
                    .and_then(|value| value.as_array().cloned())
                    .unwrap_or_default(),
            );
        }
        files
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    }
    async fn delete_throwaway_sessions(&self) {
        if !self.deletes() {
            return;
        }
        let threads: Vec<_> = self
            .all_threads()
            .into_iter()
            .filter(|thread| thread.throwaway)
            .collect();
        let deleting = threads.iter().filter_map(|thread| {
            self.connection_of(thread)
                .ok()
                .map(|connection| (connection, thread.id.clone()))
        });
        let work = deleting
            .map(|(connection, id)| async move {
                within(
                    DELETE_THROWAWAY_MS,
                    connection.request("session/delete", json!({ "sessionId": id })),
                )
                .await;
            })
            .collect();
        each(work).await;
    }
    pub async fn end_client(self: &Rc<Self>, message: String) {
        self.tell_exit(&Fault::text(message), true);
        let client = self.clone();
        spawn_local(async move { client.stop().await });
        tokio::task::yield_now().await;
    }
    pub async fn session_missing(&self, fault: &Fault, session: &str) -> bool {
        if !fault.is_rpc() {
            return false;
        }
        let flavored = self
            .error_hook("sessionNotFound", fault, &[json!(session)])
            .await;
        let input = json!({
            "isRequestError": true,
            "flavored": flavored,
            "code": fault.code,
            "data": fault.data,
            "message": fault.message,
            "sessionId": session,
        });
        logic("isSessionNotFoundError", input) == Value::Bool(true)
    }
    pub async fn is_auth_error(&self, fault: &Fault) -> bool {
        if fault.is_rpc() && fault.code == Some(-32000) {
            return true;
        }
        let text = failure_text(fault);
        if text.contains("API key not valid") || text.contains("API_KEY_INVALID") {
            return true;
        }
        self.link
            .call("classify", json!({ "text": text }))
            .await
            .is_ok_and(|answer| flag_of(&answer, "auth"))
    }
    async fn unusable_sign_in(&self, fault: &Fault) -> Option<String> {
        if !fault.is_rpc() {
            return None;
        }
        self.error_hook("signInUnusable", fault, &[])
            .await
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    }
    pub async fn option_text(&self, name: &str) -> Option<String> {
        let answer = self.ask_option(name, json!([]), None).await.ok()?;
        answer
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    }
    pub async fn redacted_detail(&self, fault: Fault) -> Fault {
        if failure_detail(&fault).is_none() {
            return fault;
        }
        Fault {
            message: self.redacted(&plain_failure_text(&fault)).await,
            held: None,
            ..fault
        }
    }
    pub async fn initialize_agent(&self, connection: &Connection) -> Outcome<Value> {
        let mut capabilities = self
            .config
            .get("capabilities")
            .cloned()
            .unwrap_or(Value::Null);
        let meta = if self.has("childSessionUpdates") {
            json!({ "opencode/child-session-updates": true })
        } else {
            self.trait_of("clientMeta").clone()
        };
        if let Some(fields) = capabilities.as_object_mut().filter(|_| !meta.is_null()) {
            fields.insert("_meta".to_owned(), meta);
        }
        let info = if self.has("clientInfo") {
            self.trait_of("clientInfo").clone()
        } else {
            self.config["clientInfo"].clone()
        };
        connection
            .request("initialize", json!({ "protocolVersion": 1, "clientCapabilities": capabilities, "clientInfo": info }))
            .await
    }
    pub async fn authenticate(&self, agent: &Rc<Agent>, initialization: &Value) -> Outcome<()> {
        self.ask_option(
            "authenticate",
            json!([{ "$agent": true }, initialization]),
            Some(agent),
        )
        .await
        .map(|_| ())
    }
    pub fn ensure_initialized(self: &Rc<Self>, timeout: Option<f64>) -> Boxed<Outcome<()>> {
        let client = self.clone();
        Box::pin(async move {
            let held = client.live.initialized.borrow().clone();
            if let Some(held) = held {
                return held.wait().await;
            }
            let initialized = Settled::new();
            *client.live.initialized.borrow_mut() = Some(initialized.clone());
            let timeout = timeout.unwrap_or_else(|| client.request_timeout());
            let inside = initialized.clone();
            let working = client.clone();
            spawn_local(async move {
                let answer = working.initialize(timeout).await;
                working.publish();
                inside.done(answer);
            });
            initialized.wait().await
        })
    }
    async fn initialize(self: &Rc<Self>, timeout: f64) -> Outcome<()> {
        let connection = self.main().require()?;
        self.live.start_timeout.set(Some(timeout));
        let initialization = within(timeout, self.initialize_agent(&connection))
            .await
            .unwrap_or_else(|| Err(self.start_late(timeout)))?;
        *self.live.capabilities.borrow_mut() = initialization.clone();
        match self.prepare_models(&initialization, timeout).await {
            Ok(signed_in) => {
                self.live.signed_in.set(signed_in);
                Ok(())
            }
            Err(fault) => self.refused_start(fault).await,
        }
    }
    async fn prepare_models(
        self: &Rc<Self>,
        initialization: &Value,
        timeout: f64,
    ) -> Outcome<bool> {
        let signed = within(timeout, self.authenticate(self.main(), initialization)).await;
        signed.unwrap_or_else(|| Err(self.start_late(timeout)))?;
        let mut discovered = self.discover_models(Some(timeout)).await;
        if let Err(fault) = &discovered
            && self.unusable_sign_in(fault).await.is_some()
        {
            discovered = self.discover_models(Some(timeout)).await;
        }
        let retries = self.has("noModelsAfterRetry");
        if retries && discovered.as_ref().is_ok_and(Vec::is_empty) {
            discovered = self.discover_models(Some(timeout)).await;
        }
        let models = discovered?;
        let empty = models.is_empty();
        *self.live.models.borrow_mut() = models;
        self.live.listed_since.set(None);
        self.live.full_list_seen.set(false);
        if empty && flag_of(&self.config, "noModelsWhenSignedOut") {
            return Ok(false);
        }
        if empty && !flag_of(&self.config, "allowNoModels") {
            let said = self.hook("noModelsAfterRetry", json!([])).await?;
            return Err(Fault::text(said.as_str().map_or_else(
                || self.t("error.provider.acpNoModels", json!({})),
                str::to_owned,
            )));
        }
        if self
            .ask_option("savedSignInCheck.refusedAtStart", json!([]), None)
            .await?
            == Value::Bool(true)
        {
            self.live.models.borrow_mut().clear();
            return Ok(false);
        }
        Ok(true)
    }
    async fn refused_start(&self, fault: Fault) -> Outcome<()> {
        if self.is_auth_error(&fault).await {
            if let Some(message) = self.option_text("savedKeyRefusedMessage").await {
                return Err(Fault::new("signIn", message));
            }
            if let Some(message) = self.option_text("authBlockedMessage").await {
                return Err(Fault::text(message));
            }
            self.warn(
                "An ACP agent reported no sign-in.",
                json!({ "message": failure_text(&fault) }),
            );
            self.live.signed_in.set(false);
            return Ok(());
        }
        if let Some(message) = self.unusable_sign_in(&fault).await {
            self.warn(
                "An ACP agent could not use its sign-in.",
                json!({ "message": failure_text(&fault) }),
            );
            return Err(Fault::new("signIn", message));
        }
        Err(self.redacted_detail(fault).await)
    }
    async fn discover_models(self: &Rc<Self>, timeout: Option<f64>) -> Outcome<Vec<Value>> {
        let (listed, extra) = tokio::join!(
            self.probe_models(timeout),
            self.ask_option("additionalModels", json!([]), None)
        );
        let mut listed = listed?;
        if listed.is_empty() {
            return Ok(listed);
        }
        if self.option("modelName") {
            let names: Vec<Value> = listed
                .iter()
                .map(|model| json!([model["id"], model["name"]]))
                .collect();
            let named = self.ask_option("modelName", json!(names), None).await?;
            for (model, name) in listed
                .iter_mut()
                .zip(named.as_array().cloned().unwrap_or_default())
            {
                model["name"] = name;
            }
        }
        let ids: HashSet<String> = listed
            .iter()
            .filter_map(|model| owned_text(model, "id"))
            .collect();
        let extra = extra?.as_array().cloned().unwrap_or_default();
        listed.extend(
            extra
                .into_iter()
                .filter(|model| !text_of(model, "id").is_some_and(|id| ids.contains(id))),
        );
        Ok(listed)
    }
    async fn list_models(self: &Rc<Self>, params: &Value, timeout: Option<f64>) -> Outcome<Value> {
        self.ensure_initialized(None).await?;
        if self.live.signed_in.get() && !flag_of(params, "openbotStartModels") {
            let first = self.live.listed_since.get().is_none();
            let since = self.live.listed_since.get().unwrap_or_else(now_ms);
            self.live.listed_since.set(Some(since));
            let read = match self.discover_models(timeout).await {
                Ok(models)
                    if models.is_empty()
                        && self.has("keepModelsOnRefreshFailure")
                        && !flag_of(&self.config, "allowNoModels") =>
                {
                    Err(Fault::text(self.t("error.provider.acpNoModels", json!({}))))
                }
                other => other,
            };
            match read {
                Ok(models) => {
                    *self.live.models.borrow_mut() = models;
                    if now_ms() - since >= PARTIAL_LIST_RECHECK_MS {
                        self.live.full_list_seen.set(true);
                    }
                }
                Err(fault) => {
                    let keeps = self.has("keepModelsOnRefreshFailure")
                        && !self.live.models.borrow().is_empty()
                        && (!self.has("partialModelsAtStart")
                            || first
                            || self.live.full_list_seen.get());
                    if !keeps || self.is_auth_error(&fault).await {
                        return Err(fault);
                    }
                    let kept = self.live.models.borrow().len();
                    self.warn(
                        "An ACP agent kept its last model list after a failed refresh.",
                        json!({ "models": kept, "reason": failure_text(&fault) }),
                    );
                }
            }
        }
        let steers = self.steers().await || self.steers_by_prompt();
        let models = self.live.models.borrow().clone();
        let encoding = text_of(&self.config, "encodesModelIds").unwrap_or("");
        Ok(turn_logic(
            "modelListResponse",
            json!({ "models": models, "steersTurns": steers, "encoding": encoding }),
        ))
    }
    async fn read_account(self: &Rc<Self>, timeout: Option<f64>) -> Value {
        let limit = timeout.unwrap_or_else(|| self.request_timeout());
        let read = within(
            limit,
            self.ask_option(
                "readAccount",
                json!([{ "$agent": true }]),
                Some(self.main()),
            ),
        )
        .await;
        let account = read.and_then(Result::ok).unwrap_or(Value::Null);
        let field = |name: &str| account.get(name).cloned().unwrap_or(Value::Null);
        json!({ "email": field("email"), "planType": field("planType") })
    }
    async fn read_limits(self: &Rc<Self>, params: &Value, timeout: Option<f64>) -> Outcome<Value> {
        let none = json!({ "rateLimits": null, "rateLimitsByLimitId": null });
        self.ensure_initialized(None).await?;
        if !self.live.signed_in.get() || !self.option("readRateLimits") {
            return Ok(none);
        }
        let limit = timeout.unwrap_or_else(|| self.request_timeout());
        let model = params.get("model").cloned().unwrap_or(Value::Null);
        let read = self.ask_option(
            "readRateLimits",
            json!([{ "$agent": true }, model]),
            Some(self.main()),
        );
        let answer = within(limit, read)
            .await
            .unwrap_or_else(|| Err(self.late("account/rateLimits/read")));
        match answer {
            Ok(limits) => Ok(limits),
            Err(fault) => Err(self.redacted_detail(fault).await),
        }
    }
    pub async fn read_usage_text(self: &Rc<Self>, prompt: &str, token: &str) -> Outcome<Value> {
        let cancel = Signal::default();
        self.usage_cancels
            .borrow_mut()
            .insert(token.to_owned(), cancel.clone());
        let answer = self.usage_text(prompt, &cancel).await;
        self.usage_cancels.borrow_mut().remove(token);
        answer
    }
    pub fn cancel_usage_text(&self, token: &str) {
        if let Some(cancel) = self.usage_cancels.borrow().get(token) {
            cancel.fire();
        }
    }
    async fn usage_text(self: &Rc<Self>, prompt: &str, cancel: &Signal) -> Outcome<Value> {
        if !self.main().running() {
            return Err(Fault::text(NOT_RUNNING));
        }
        self.ensure_initialized(None).await?;
        if !self.live.signed_in.get() {
            return Ok(Value::Null);
        }
        let _permit = self.usage_lock.lock().await;
        if cancel.fired() {
            return Ok(Value::Null);
        }
        let answered = tokio::select! {
            biased;
            answer = within(self.request_timeout(), self.private_prompt(prompt)) => answer,
            _ = cancel.wait() => None,
        };
        let answer = match answered {
            Some(answer) => answer?,
            None => {
                self.usage_answer.borrow_mut().take();
                let held = self.usage_session.borrow_mut().take();
                if let Some((connection, session)) = held {
                    self.discard_session(&session);
                    let _ = connection.notify("session/cancel", json!({ "sessionId": session }));
                }
                return Err(self.late("usage prompt"));
            }
        };
        let text = self.redacted(&answer).await;
        let text = js_trim(&text);
        Ok(if text.is_empty() {
            Value::Null
        } else {
            json!(text)
        })
    }
    async fn private_prompt(&self, text: &str) -> Outcome<String> {
        let connection = self.main().require()?;
        let held = self
            .usage_session
            .borrow()
            .as_ref()
            .map(|(held, id)| (held.same(&connection), id.clone()));
        let session = match held {
            Some((true, id)) => id,
            other => {
                if let Some((_, stale)) = other {
                    self.discard_session(&stale);
                }
                let cwd = self.discovery_cwd().await?;
                let created = connection
                    .request(
                        "session/new",
                        self.session_params(json!({ "cwd": cwd, "mcpServers": [] })),
                    )
                    .await?;
                let id = owned_text(&created, "sessionId").unwrap_or_default();
                *self.usage_session.borrow_mut() = Some((connection.clone(), id.clone()));
                id
            }
        };
        *self.usage_answer.borrow_mut() = Some(Vec::new());
        let answered = connection
            .request(
                "session/prompt",
                json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] }),
            )
            .await;
        let answer = self
            .usage_answer
            .borrow_mut()
            .take()
            .unwrap_or_default()
            .concat();
        answered.map(|_| answer)
    }
    pub fn session_params(&self, params: Value) -> Value {
        let meta = self.trait_of("sessionMeta");
        if meta.is_null() {
            params
        } else {
            merged(params, json!({ "_meta": meta }))
        }
    }
    pub async fn discovery_cwd(&self) -> Outcome<Value> {
        self.link.call("discoveryCwd", json!({})).await
    }
    pub async fn request(
        self: &Rc<Self>,
        method: &str,
        params: &Value,
        timeout: Option<f64>,
    ) -> Outcome<Value> {
        let session = owned_text(params, "threadId");
        let opens = method == "turn/start" || method == "thread/resume";
        let thread = session.as_deref().and_then(|id| self.thread(id));
        let agent = thread
            .and_then(|thread| thread.transport())
            .unwrap_or_else(|| self.main().clone());
        let ended = agent.ended();
        let mut result = self.run_request(method, params, timeout).await;
        if let (Err(fault), Some(id), true) = (&result, &session, opens)
            && self.discard_lost_turns(id, fault).await
        {
            result = self.run_request(method, params, timeout).await;
        }
        let fault = match result {
            Ok(value) => return Ok(value),
            Err(fault) => fault,
        };
        let held = || session.as_deref().and_then(|id| self.thread(id));
        if fault.is("timeout") {
            let client = self.clone();
            let thread = held();
            self.fork(async move {
                client.end_if_unresponsive(thread).await;
            });
        }
        if let Some(id) = session.as_deref().filter(|_| opens) {
            let idle = held().is_none_or(|thread| thread.turn().is_none());
            let shared = held().is_none_or(|thread| thread.transport().is_none());
            if shared && idle && self.error_is("lostServerUntilRestart", &fault).await {
                self.warn(
                    "An ACP agent lost the connection to its server.",
                    json!({ "reason": failure_text(&fault) }),
                );
                self.end_when_unused(id, self.t_label("error.provider.acpServerLostEnded"), false)
                    .await;
                return Err(self.text_fault("error.provider.acpServerLost"));
            }
            let confirms = method == "thread/resume"
                && self
                    .error_hook("restoreFailure", &fault, &[json!("resume")])
                    .await
                    == json!("confirm-missing");
            if !confirms
                && held().is_none_or(|thread| thread.turn().is_none())
                && self.session_missing(&fault, id).await
            {
                self.drop_session(id);
                return Err(missing_session(
                    format!("ACP session not found: {id}"),
                    &fault,
                ));
            }
        }
        if fault.is_rpc() {
            let turn = method == "turn/start" || method == "turn/steer";
            let opening = method == "thread/start" || method == "thread/resume";
            if turn || (opening && failure_detail(&fault).is_some()) {
                let message = self.redacted(&plain_failure_text(&fault)).await;
                return Err(Fault {
                    message,
                    data: None,
                    held: None,
                    ..fault
                });
            }
        }
        Err(agent.explain_end(fault, ended, false).await)
    }
    async fn run_request(
        self: &Rc<Self>,
        method: &str,
        params: &Value,
        timeout: Option<f64>,
    ) -> Outcome<Value> {
        if !self.main().running() {
            return Err(Fault::text(NOT_RUNNING));
        }
        let required = |name: &str| {
            owned_text(params, name)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| Fault::text(format!("{name} is required.")))
        };
        match method {
            "initialize" => self.ensure_initialized(timeout).await.map(|()| json!({})),
            "account/read" => {
                if !self.live.signed_in.get() {
                    return Ok(json!({ "account": null, "requiresOpenaiAuth": false }));
                }
                let account = merged(
                    json!({ "type": self.provider() }),
                    self.read_account(timeout).await,
                );
                Ok(json!({ "account": account, "requiresOpenaiAuth": false }))
            }
            "account/rateLimits/read" => self.read_limits(params, timeout).await,
            "model/list" => self.list_models(params, timeout).await,
            "plugin/list" => Ok(json!({ "marketplaces": [] })),
            "thread/start" | "thread/resume" => {
                self.start_thread(params.clone(), method == "thread/resume")
                    .await
            }
            "thread/read" => {
                let id = required("threadId")?;
                if flag_of(params, "includeTurns") {
                    return Err(Fault::text(
                        "Read the history of this thread with history/read.",
                    ));
                }
                self.readable_thread(&id, params).await?;
                Ok(json!({ "thread": { "id": id, "turns": [] } }))
            }
            "turn/start" => self.start_turn(params).await,
            "turn/steer" => self.steer_turn(params).await,
            "turn/interrupt" => {
                self.interrupt_turn(&required("threadId")?, owned_text(params, "turnId"))
                    .await
            }
            "thread/compact/start" => Ok(json!({})),
            _ => Err(Fault::text(format!(
                "ACP adapter does not implement {method}."
            ))),
        }
    }
    pub fn note_agent_answer(&self, session: &str) {
        let Some(thread) = self.thread(session) else {
            return;
        };
        if let Some(turn) = thread.turn().filter(|turn| thread.open(turn)) {
            self.take_steer(&turn);
        }
    }
    async fn steer_turn(self: &Rc<Self>, params: &Value) -> Outcome<Value> {
        let direct = self.steers().await;
        if !direct && !self.steers_by_prompt() {
            return Err(Fault::text(
                self.t("error.backend.steerUnsupported", json!({})),
            ));
        }
        let id =
            owned_text(params, "threadId").ok_or_else(|| Fault::text("threadId is required."))?;
        let changed_text = || Fault::text(self.t("error.backend.steerTurnChanged", json!({})));
        let blocks = self.prompt_blocks(params).await?;
        let thread = self.thread(&id).ok_or_else(changed_text)?;
        let turn = thread.turn().ok_or_else(changed_text)?;
        let expected = owned_text(params, "expectedTurnId");
        let changed = || {
            !thread.runs(&turn)
                || expected.as_deref() != Some(turn.id.as_str())
                || turn.data.flag("stopped")
                || turn.completing.get()
                || !turn.data.is_null("stallCancel")
                || turn.user_answered.borrow().is_some()
                || (!direct
                    && (turn.data.flag("unprompted") || turn.data.number("waitingOnUser") > 0.0))
        };
        if changed() {
            return Err(changed_text());
        }
        if !direct && !turn.data.flag("answered") {
            let answer = turn.answer.borrow().clone();
            let limit = self
                .setting("firstUpdateMs")
                .unwrap_or(FIRST_UPDATE_MS)
                .min(STEER_FIRST_ANSWER_MS);
            within(limit, answer.wait()).await;
        }
        if changed() || (!direct && !turn.data.flag("answered")) {
            return Err(changed_text());
        }
        if direct {
            self.steer_session(
                &thread,
                &turn,
                owned_text(params, "clientUserMessageId"),
                blocks,
            )
            .await?;
        } else {
            let _permit = turn.steer_lock.lock().await;
            self.steer_by_prompt(&thread, &turn, blocks).await?;
        }
        turn.last_activity.set(now_ms());
        turn.model_retries.set(0);
        Ok(json!({ "turnId": turn.id }))
    }
    pub fn is_opening(&self, id: &str) -> bool {
        self.opening_turns.borrow().contains_key(id)
    }
    pub async fn await_opening(&self, id: &str, turn: Option<&str>) {
        let ended = {
            let opening = self.opening_turns.borrow();
            opening
                .get(id)
                .filter(|opening| turn.is_none_or(|turn| turn == opening.turn))
                .map(|opening| opening.ended.clone())
        };
        if let Some(ended) = ended {
            within(self.request_timeout(), ended.wait()).await;
        }
    }
    async fn interrupt_turn(
        self: &Rc<Self>,
        id: &str,
        requested: Option<String>,
    ) -> Outcome<Value> {
        self.await_opening(id, requested.as_deref()).await;
        let not_running = if requested.is_none() {
            json!({})
        } else {
            json!({ "turnActive": false })
        };
        if self.is_released(id) {
            return Ok(not_running);
        }
        let thread = self.need_thread(id)?;
        let turn = thread.turn().filter(|turn| {
            requested
                .as_ref()
                .is_none_or(|requested| *requested == turn.id)
        });
        let Some(turn) = turn else {
            return Ok(not_running);
        };
        turn.data.set("stopped", true);
        turn.stop.fire();
        turn.answer.borrow().fire();
        turn.release_user_wait();
        let cancel = || {
            self.connection_of(&thread).and_then(|connection| {
                connection.notify("session/cancel", json!({ "sessionId": thread.id }))
            })
        };
        if turn.data.flag("unprompted") {
            turn.abandoned.set(true);
            let _ = cancel();
            self.complete_turn(&thread, &turn, "interrupted", None)
                .await;
        } else if self.has("cancelLocallyThenResume") {
            let sent = cancel();
            self.abandon_turn(&thread, &turn, "interrupted", None).await;
            sent?;
        } else {
            let (client, thread, turn) = (self.clone(), thread.clone(), turn.clone());
            self.fork(async move {
                sleep_ms(CANCEL_DEADLINE_MS).await;
                client
                    .abandon_turn(&thread, &turn, "interrupted", None)
                    .await;
            });
            cancel()?;
        }
        Ok(json!({}))
    }
    pub async fn start_session_agent(self: &Rc<Self>) -> Outcome<Rc<Agent>> {
        let agent = Agent::new(self, false);
        self.session_agents.borrow_mut().push(agent.clone());
        let limit = self
            .live
            .start_timeout
            .get()
            .unwrap_or_else(|| self.request_timeout())
            .max(SESSION_PROCESS_START_MS);
        let started = async {
            if !self.main().running() {
                return Err(Fault::text(NOT_RUNNING));
            }
            let target = self.target(None).await?;
            agent.start(&target);
            let connection = agent.require()?;
            let initialization = within(limit, self.initialize_agent(&connection))
                .await
                .unwrap_or_else(|| Err(self.start_late(limit)))?;
            within(limit, self.authenticate(&agent, &initialization))
                .await
                .unwrap_or_else(|| Err(self.start_late(limit)))
        };
        match started.await {
            Ok(()) => Ok(agent),
            Err(fault) => {
                let fault = agent.explain_end(fault, agent.ended(), false).await;
                self.forget_agent(&agent);
                agent.stop().await;
                Err(fault)
            }
        }
    }
    pub fn forget_agent(&self, agent: &Rc<Agent>) {
        self.session_agents
            .borrow_mut()
            .retain(|held| !Rc::ptr_eq(held, agent));
    }
    pub async fn discard_lost_turns(self: &Rc<Self>, session: &str, fault: &Fault) -> bool {
        if !self.has("lostTurns")
            || !fault.is_rpc()
            || !self.matches("lostTurns.refusal", &failure_text(fault))
        {
            return false;
        }
        let discarded = async {
            let argv = self
                .link
                .call(
                    "flavor",
                    json!({ "name": "lostTurns.discard", "args": [session] }),
                )
                .await?;
            let argv = argv.as_array().map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            });
            crate::agent::run_command(&self.target(argv).await?, self.request_timeout()).await
        };
        if let Err(fault) = discarded.await {
            self.warn(
                "OpenBot could not discard the turns that an ACP agent lost.",
                json!({ "reason": failure_text(&fault) }),
            );
            return false;
        }
        self.link.log(
            "info",
            "OpenBot discarded the turns that an ACP agent lost.",
            json!({ "provider": self.provider() }),
        );
        true
    }
    pub async fn end_when_unused(
        self: &Rc<Self>,
        thread: &str,
        message: String,
        answered_first: bool,
    ) {
        let busy = (answered_first && !self.live.answered_once.get())
            || !self.starting.borrow().is_empty()
            || self.opening_turns.borrow().keys().any(|id| id != thread)
            || self
                .all_threads()
                .iter()
                .any(|held| held.id != thread && held.turn().is_some());
        if busy {
            return;
        }
        self.live.answered_once.set(false);
        self.end_client(message).await;
    }
    pub fn turn_of(&self, session: &str) -> Option<Rc<Turn>> {
        self.thread(session).and_then(|thread| thread.turn())
    }
}

pub fn missing_session(message: String, cause: &Fault) -> Fault {
    Fault::new("missingSession", message).with(json!({ "cause": cause.wire() }))
}
