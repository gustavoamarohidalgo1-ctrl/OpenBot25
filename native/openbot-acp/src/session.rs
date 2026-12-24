use crate::agent::Agent;
use crate::base::*;
use crate::client::{Boxed, Client, Task, failure_text, missing_session};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use tokio::task::{AbortHandle, spawn_local};

const RETRY_AFTER_LIST_MS: f64 = 500.0;
const WAIT_FOR_START_MS: f64 = 2000.0;
const SIGN_IN_RETRY_MS: f64 = 2000.0;
const LIST_PAGES: usize = 50;
const CLOSED_TTL_MS: f64 = 60_000.0;
const MCP_LIST_MARGIN_MS: f64 = 1000.0;
const IDLE_RELEASE_MS: f64 = 300_000.0;
const IDLE_LIMIT: usize = 1;

#[derive(Default)]
pub struct Settings {
    pub options: Value,
    pub model: Option<String>,
    pub overrides: Value,
}

#[derive(Clone, Default)]
pub struct Prompts {
    pub instructions_sent: Option<String>,
    pub context_used: Option<f64>,
    pub since_instructions: f64,
}

pub struct Released {
    pub prompts: Prompts,
    pub throwaway: bool,
    pub params: Value,
}

pub struct Wake {
    pub left: Cell<f64>,
    pub until: f64,
    pub commands: String,
}

pub struct WorkHold {
    pub since: f64,
    pub changed_at: Cell<f64>,
}

pub struct Tools {
    key: String,
    pub servers: RefCell<Vec<Value>>,
}

pub struct Thread {
    pub id: String,
    pub cwd: String,
    pub instructions: RefCell<String>,
    pub agent_id: RefCell<Option<String>>,
    pub prompts: RefCell<Prompts>,
    pub settings: RefCell<Settings>,
    pub tools: Tools,
    pub tools_listed: Cell<bool>,
    pub tools_sent_at: Cell<f64>,
    pub tools_dropped: Cell<bool>,
    pub transport: RefCell<Option<Rc<Agent>>>,
    pub dynamic_tools: Value,
    pub roots: Vec<String>,
    pub computer_use: bool,
    pub restore: RefCell<Value>,
    pub shown_ids: RefCell<Value>,
    pub shown_tail: RefCell<Value>,
    pub throwaway: bool,
    pub keeps_history: bool,
    active: RefCell<Option<Rc<Turn>>>,
    pub needs_resume: Cell<bool>,
    pub abandoned_turn: Cell<bool>,
    pub open_prompts: Cell<i64>,
    idle_release: RefCell<Option<AbortHandle>>,
    pub idle_since: Cell<f64>,
    pub background_until: Cell<f64>,
    pub background_since: Cell<f64>,
    pub background_updated_at: RefCell<Option<Value>>,
    pub background_skip_until: Cell<f64>,
    pub prompt_unconfirmed: Cell<bool>,
    pub background_replay: RefCell<Option<Signal>>,
    pub work_hold: RefCell<Option<Rc<WorkHold>>>,
    pub wakes_after_commands: Cell<bool>,
    pub shows_command_wait: Cell<bool>,
    pub left_out: RefCell<Vec<(Value, String)>>,
    pub wake: RefCell<Option<Rc<Wake>>>,
}

pub struct Turn {
    pub id: String,
    pub started_at: f64,
    pub data: Bag,
    pub stop: Signal,
    pub steer_lock: tokio::sync::Mutex<()>,
    pub sent_steer: RefCell<Option<(Option<String>, Option<String>)>>,
    pub last_activity: Cell<f64>,
    pub answer: RefCell<Signal>,
    pub user_answered: RefCell<Option<Signal>>,
    pub wake: bool,
    pub task: RefCell<Option<Rc<Task>>>,
    pub steer_replies: RefCell<VecDeque<Settled<Outcome<Value>>>>,
    pub last_prompt: RefCell<Option<Signal>>,
    pub held_replies: RefCell<Vec<Value>>,
    pub messages: RefCell<Vec<Value>>,
    pub before_wake_echo: RefCell<Option<Vec<Value>>>,
    pub completing: Cell<bool>,
    pub prompt_confirmed: Cell<bool>,
    pub quiet_no_update: Cell<bool>,
    pub abandoned: Cell<bool>,
    pub compacting: Cell<bool>,
    pub model_retries: Cell<i64>,
    pub reported_cost: RefCell<Value>,
}

pub struct TurnStart {
    pub unprompted: bool,
    pub answer_optional: bool,
    pub wake: bool,
}

pub fn empty_tail() -> Value {
    json!({ "text": "", "thought": "" })
}

pub fn fresh_leading() -> Value {
    json!({ "messageId": null, "state": "lead", "held": "", "moved": "", "close": "", "searchFrom": 0 })
}

impl Tools {
    async fn call(&self, client: &Client, name: &str, args: Value) -> Outcome<Value> {
        client
            .link
            .call(
                "tools.call",
                json!({ "key": self.key, "name": name, "args": args }),
            )
            .await
    }
    async fn is(&self, client: &Client, name: &str, args: Value) -> bool {
        self.call(client, name, args).await == Ok(Value::Bool(true))
    }
    pub async fn listed_within(&self, client: &Client, from: f64, limit: Option<f64>) -> bool {
        self.is(client, "listedWithin", json!([from, limit])).await
    }
    pub async fn dropped(&self, client: &Client, sent_at: f64, limit: f64) -> bool {
        self.is(client, "dropped", json!([sent_at, limit])).await
    }
    pub async fn called_since(&self, client: &Client, from: f64) -> bool {
        self.is(client, "calledSince", json!([from])).await
    }
    pub async fn reached(&self, client: &Client) -> bool {
        self.is(client, "reached", json!([])).await
    }
    pub async fn trace(&self, client: &Client, from: f64) -> Value {
        self.call(client, "trace", json!([from]))
            .await
            .unwrap_or(Value::Null)
    }
    async fn renew(&self, client: &Client) -> Outcome<()> {
        let servers = self.call(client, "renew", json!([])).await?;
        *self.servers.borrow_mut() = servers.as_array().cloned().unwrap_or_default();
        Ok(())
    }
    pub async fn close(&self, client: &Client) {
        let _ = client
            .link
            .call("tools.close", json!({ "key": self.key }))
            .await;
    }
    pub fn holds(&self, server: &Value) -> bool {
        self.servers.borrow().iter().any(|held| held == server)
    }
    pub fn names(&self) -> Vec<Value> {
        self.servers
            .borrow()
            .iter()
            .map(|server| server["name"].clone())
            .collect()
    }
}

impl Thread {
    pub fn turn(&self) -> Option<Rc<Turn>> {
        self.active.borrow().clone()
    }
    pub fn set_turn(&self, turn: Option<Rc<Turn>>) {
        *self.active.borrow_mut() = turn;
    }
    pub fn runs(&self, turn: &Rc<Turn>) -> bool {
        self.active
            .borrow()
            .as_ref()
            .is_some_and(|held| Rc::ptr_eq(held, turn))
    }
    pub fn open(&self, turn: &Rc<Turn>) -> bool {
        self.runs(turn) && !turn.completing.get()
    }
    pub fn transport(&self) -> Option<Rc<Agent>> {
        self.transport.borrow().clone()
    }
    pub fn model(&self) -> Option<String> {
        self.settings.borrow().model.clone()
    }
    pub fn disarm(&self) {
        if let Some(timer) = self.idle_release.borrow_mut().take() {
            timer.abort();
        }
    }
    pub fn restore_params(&self) -> Value {
        merged(
            json!({ "sessionId": self.id }),
            self.restore.borrow().clone(),
        )
    }
    pub fn restored_servers(&self) -> Vec<Value> {
        array_of(&self.restore.borrow(), "mcpServers")
    }
    pub fn tool_names(&self) -> Value {
        let spaces = self.dynamic_tools.as_array().cloned().unwrap_or_default();
        spaces
            .iter()
            .map(|space| {
                let tools: Vec<Value> = array_of(space, "tools")
                    .iter()
                    .map(|tool| tool["name"].clone())
                    .collect();
                json!({ "name": space["name"], "tools": tools })
            })
            .collect()
    }
    fn reopen_params(&self, with_model: bool) -> Value {
        let mut params = json!({
            "threadId": self.id,
            "cwd": self.cwd,
            "developerInstructions": *self.instructions.borrow(),
            "dynamicTools": self.dynamic_tools,
            "runtimeWorkspaceRoots": self.roots,
            "computerUse": self.computer_use,
            "openbotAgentId": *self.agent_id.borrow(),
        });
        if with_model {
            params["model"] = json!(self.model());
        }
        params
    }
}

impl Turn {
    pub fn mark_steer(&self, message: Option<&str>, read: Option<bool>) {
        let Some(id) = message else { return };
        self.data.edit("unreadSteers", |held| {
            let Some(pairs) = held.as_array_mut() else {
                return;
            };
            match (pairs.iter().position(|pair| pair[0] == id), read) {
                (Some(index), Some(read)) => pairs[index] = json!([id, read]),
                (Some(index), None) => {
                    pairs.remove(index);
                }
                (None, Some(read)) => pairs.push(json!([id, read])),
                (None, None) => {}
            }
        });
    }
    pub fn new(id: &str, started_at: f64, start: &TurnStart) -> Rc<Self> {
        let data = Bag::new(json!({
            "id": id,
            "itemId": format!("{id}:assistant"),
            "thoughtItemId": format!("{id}:thought"),
            "text": "", "thought": "", "thoughtStarted": false, "receivedOutput": false, "reasoned": false,
            "showedPlanOrCompaction": false, "interruptedAnswer": null, "providerError": null, "signInLost": false,
            "failureCause": null, "stoppedByOpenBot": false, "refusedTool": false, "needsFreshSession": false,
            "accountLink": null, "accountVerification": false, "sessionLost": false, "sdkFailureAt": null,
            "retryNotices": "", "eventReplies": [], "replyFailure": null, "eventRetries": 0, "textToolCallAt": null,
            "answerPaused": false, "toolNames": {}, "toolKinds": {}, "mediaKinds": {}, "toolItems": {},
            "toolLocations": {}, "unshownTools": [], "heldToolFailures": {}, "attemptText": false,
            "retriedAttemptItemId": null, "approvedEdits": [], "approvedEditRuns": {}, "approvedEditsRan": [],
            "recentSteps": [], "repeatedTexts": {}, "stopped": false, "unreadSteers": [], "answered": false,
            "waitingOnUser": 0, "openbotToolCalls": 0, "awaitingCommands": false, "stallCancel": null,
            "textMessageId": null, "textMessageStart": 0, "steeredReplyId": null, "messageChunks": 0,
            "lastChunkAt": null, "retrying": null,
            "answerOptional": start.answer_optional,
            "unprompted": start.unprompted,
            "wake": start.wake,
            "ownReply": "none",
            "leading": fresh_leading(),
        }));
        Rc::new(Turn {
            id: id.to_owned(),
            started_at,
            data,
            stop: Signal::default(),
            steer_lock: tokio::sync::Mutex::new(()),
            sent_steer: RefCell::default(),
            last_activity: Cell::new(now_ms()),
            answer: RefCell::default(),
            user_answered: RefCell::default(),
            wake: start.wake,
            task: RefCell::default(),
            steer_replies: RefCell::default(),
            last_prompt: RefCell::default(),
            held_replies: RefCell::default(),
            messages: RefCell::default(),
            before_wake_echo: RefCell::new(start.wake.then(Vec::new)),
            completing: Cell::new(false),
            prompt_confirmed: Cell::new(false),
            quiet_no_update: Cell::new(false),
            abandoned: Cell::new(false),
            compacting: Cell::new(false),
            model_retries: Cell::new(0),
            reported_cost: RefCell::default(),
        })
    }
    pub fn mark_answered(&self) {
        self.data.set("answered", true);
        self.answer.borrow().fire();
    }
    pub fn release_user_wait(&self) {
        if let Some(waiting) = self.user_answered.borrow_mut().take() {
            waiting.fire();
        }
    }
    pub fn waits_on_user(&self) -> bool {
        self.data.number("waitingOnUser") > 0.0
    }
    pub fn stopped(&self) -> bool {
        self.data.flag("stopped")
    }
    pub fn items(&self) -> Vec<Value> {
        self.data.with("toolItems", |items| {
            items
                .as_object()
                .map(|fields| fields.values().cloned().collect())
                .unwrap_or_default()
        })
    }
    pub fn snapshot(&self) -> Value {
        let mut turn = record(self.data.all());
        let messages = self.messages.borrow();
        turn.insert(
            "messageIds".to_owned(),
            messages
                .iter()
                .filter_map(|message| message.get("id").filter(|id| id.is_string()).cloned())
                .collect(),
        );
        turn.insert("messageCount".to_owned(), json!(messages.len()));
        turn.insert(
            "beforeWakeEcho".to_owned(),
            json!(*self.before_wake_echo.borrow()),
        );
        turn.insert("compacting".to_owned(), json!(self.compacting.get()));
        turn.insert(
            "quietNoUpdate".to_owned(),
            json!(self.quiet_no_update.get()),
        );
        turn.insert("abandoned".to_owned(), json!(self.abandoned.get()));
        Value::Object(turn)
    }
    pub fn apply(&self, plan: &Value) {
        let mut turn = record(plan.get("turn").cloned().unwrap_or(Value::Null));
        for name in [
            "id",
            "messageIds",
            "messageCount",
            "quietNoUpdate",
            "abandoned",
            "waitingOnUser",
            "openbotToolCalls",
            "stopped",
        ] {
            turn.remove(name);
        }
        self.compacting
            .set(turn.remove("compacting") == Some(Value::Bool(true)));
        if let Some(echo) = turn.remove("beforeWakeEcho") {
            *self.before_wake_echo.borrow_mut() = echo.as_array().cloned();
        }
        self.data.merge(Value::Object(turn));
    }
}

impl Client {
    pub fn is_released(&self, id: &str) -> bool {
        self.released.borrow().contains_key(id) && !self.threads.borrow().contains_key(id)
    }
    fn can_release(&self, thread: &Thread) -> bool {
        self.loads()
            && (thread.transport().is_some() || self.closes())
            && thread.background_until.get() == 0.0
            && thread.work_hold.borrow().is_none()
    }
    fn is_idle(&self, thread: &Rc<Thread>) -> bool {
        self.holds(thread) && thread.turn().is_none() && !self.is_opening(&thread.id)
    }
    pub fn arm(self: &Rc<Self>, thread: &Rc<Thread>) {
        thread.disarm();
        if !self.can_release(thread) {
            return;
        }
        let client = self.clone();
        let armed = thread.clone();
        let timer = spawn_local(async move {
            sleep_ms(IDLE_RELEASE_MS).await;
            armed.idle_release.borrow_mut().take();
            if client.is_idle(&armed) {
                client.release(&armed);
            }
        });
        *thread.idle_release.borrow_mut() = Some(timer.abort_handle());
    }
    pub fn mark_idle(self: &Rc<Self>, thread: &Rc<Thread>) {
        thread.idle_since.set(now_ms());
        self.arm(thread);
        self.release_idle(IDLE_LIMIT);
    }
    pub fn release_idle(self: &Rc<Self>, keep: usize) {
        let mut idle: Vec<_> = self
            .all_threads()
            .into_iter()
            .filter(|thread| {
                thread.idle_release.borrow().is_some()
                    && thread.idle_since.get() > 0.0
                    && self.is_idle(thread)
            })
            .collect();
        idle.sort_by(|left, right| left.idle_since.get().total_cmp(&right.idle_since.get()));
        let extra = idle.len().saturating_sub(keep);
        for thread in idle.iter().take(extra) {
            self.release(thread);
        }
        self.publish();
    }
    pub fn release_quiet(self: &Rc<Self>, quiet_ms: f64) {
        if !self.loads() {
            return;
        }
        let now = now_ms();
        for thread in self.all_threads() {
            let quiet = thread
                .work_hold
                .borrow()
                .as_ref()
                .is_some_and(|hold| now - hold.changed_at.get() >= quiet_ms);
            if quiet && self.is_idle(&thread) && (thread.transport().is_some() || self.closes()) {
                self.release(&thread);
                self.warn(
                    "Closed an ACP session with quiet running work, because memory is low.",
                    json!({ "threadId": thread.id }),
                );
            }
        }
    }
    fn release(self: &Rc<Self>, thread: &Rc<Thread>) {
        let released = Released {
            prompts: thread.prompts.borrow().clone(),
            throwaway: thread.throwaway,
            params: merged(
                thread.reopen_params(false),
                json!({ "ephemeral": thread.throwaway }),
            ),
        };
        self.released
            .borrow_mut()
            .insert(thread.id.clone(), released);
        self.detach(thread);
        let (client, closing) = (self.clone(), thread.clone());
        self.fork(async move { client.close_session(&closing).await });
        self.publish();
    }
    pub fn detach(&self, thread: &Rc<Thread>) {
        if self.holds(thread) {
            self.threads.borrow_mut().shift_remove(&thread.id);
        }
        thread.disarm();
    }
    pub async fn close_thread(self: &Rc<Self>, thread: &Rc<Thread>) {
        self.detach(thread);
        self.close_session(thread).await;
        self.publish();
    }
    async fn close_session(self: &Rc<Self>, thread: &Rc<Thread>) {
        self.mark_closed(&thread.id);
        self.note_reload(thread);
        self.stop_subagents_of(&thread.id);
        thread.tools.close(self).await;
        match thread.transport() {
            Some(agent) => agent.stop().await,
            None => {
                if let Some(connection) = self.main().connection() {
                    let _ = connection
                        .request("session/close", self.close_params(&thread.id))
                        .await;
                }
            }
        }
    }
    pub async fn wake(self: &Rc<Self>, id: &str) -> Outcome<()> {
        let params = match self.released.borrow().get(id) {
            Some(released) if !self.threads.borrow().contains_key(id) => released.params.clone(),
            _ => return Ok(()),
        };
        let held = self.reopening.borrow().get(id).cloned();
        if let Some(held) = held {
            return held.wait().await;
        }
        let opened = Settled::new();
        self.reopening
            .borrow_mut()
            .insert(id.to_owned(), opened.clone());
        let answer = self.start_thread(params, true).await.map(|_| ());
        self.reopening.borrow_mut().remove(id);
        opened.done(answer.clone());
        answer
    }
    pub async fn release_thread(self: &Rc<Self>, id: &str) {
        self.await_opening(id, None).await;
        self.released.borrow_mut().shift_remove(id);
        self.link.tell("forgetSession", json!({ "sessionId": id }));
        if let Some(thread) = self.thread(id) {
            self.show_command_wait(&thread, false);
            self.close_thread(&thread).await;
        }
        self.link.tell("forgetSession", json!({ "sessionId": id }));
    }
    pub fn drop_session(self: &Rc<Self>, id: &str) {
        self.released.borrow_mut().shift_remove(id);
        self.link.tell("forgetSession", json!({ "sessionId": id }));
        let Some(thread) = self.thread(id) else {
            return;
        };
        self.detach(&thread);
        self.stop_subagents_of(&thread.id);
        let client = self.clone();
        spawn_local(async move {
            thread.tools.close(&client).await;
            if let Some(agent) = thread.transport() {
                agent.stop().await;
            }
        });
        self.publish();
    }
    pub fn note_reload(&self, thread: &Thread) {
        if !self.has("restartNoticeOnReload") || thread.turn().is_some() {
            return;
        }
        let working = thread.work_hold.borrow().is_some()
            || thread.background_until.get() != 0.0
            || self.subagents_until(thread) > now_ms();
        if !working {
            self.link
                .tell("noteReload", json!({ "sessionId": thread.id }));
        }
    }
    pub fn remember_thread_prompts(&self, thread: &Thread) {
        if thread.turn().is_none() && !thread.prompt_unconfirmed.get() {
            self.remember_prompts(&thread.id, &thread.prompts.borrow(), thread.throwaway);
        }
    }
    pub fn remember_prompts(&self, id: &str, prompts: &Prompts, throwaway: bool) {
        if !self.has("reopenKeepsPrompts") || throwaway || prompts.instructions_sent.is_none() {
            return;
        }
        let state = json!({ "instructionsSent": prompts.instructions_sent, "sinceInstructions": prompts.since_instructions });
        self.link.tell(
            "rememberPrompts",
            json!({ "sessionId": id, "state": state }),
        );
    }
    pub fn mark_closed(&self, id: &str) {
        let now = now_ms();
        let mut closed = self.closed_sessions.borrow_mut();
        closed.retain(|_, at| now - *at < CLOSED_TTL_MS);
        closed.insert(id.to_owned(), now);
    }
    pub fn closed_recently(&self, id: &str) -> bool {
        self.closed_sessions
            .borrow()
            .get(id)
            .is_some_and(|at| now_ms() - at < CLOSED_TTL_MS)
    }
    pub async fn readable_thread(self: &Rc<Self>, id: &str, params: &Value) -> Outcome<()> {
        if self.thread(id).is_some() || text_of(params, "cwd").is_none_or(str::is_empty) {
            return Ok(());
        }
        let resuming = self.starting.borrow().contains_key(id);
        let opened = async {
            self.ensure_initialized(None).await?;
            if !self.loads() {
                return Ok(());
            }
            let tools = self.link.call("visibleTools", json!({})).await?;
            self.start_thread(
                merged(params.clone(), json!({ "dynamicTools": tools })),
                true,
            )
            .await
            .map(|_| ())
        };
        if let Err(fault) = opened.await {
            if !fault.is("missingSession") {
                self.say(format!(
                    "ACP session load for a read failed: {}",
                    fault.shown()
                ));
            }
            return Ok(());
        }
        if let Some(thread) = self
            .thread(id)
            .filter(|thread| !resuming && thread.idle_since.get() == 0.0 && thread.turn().is_none())
        {
            self.mark_idle(&thread);
        }
        Ok(())
    }
    pub async fn reopen(self: &Rc<Self>, thread: &Rc<Thread>) -> Outcome<Value> {
        self.start_thread(thread.reopen_params(true), true).await
    }
    fn roots_changed(&self, thread: &Thread, params: &Value) -> bool {
        self.takes_directories()
            && params
                .get("runtimeWorkspaceRoots")
                .is_some_and(Value::is_array)
            && strings_of(params, "runtimeWorkspaceRoots") != thread.roots
    }
    async fn adopt(self: &Rc<Self>, thread: &Rc<Thread>, params: &Value) -> Outcome<()> {
        if let Some(text) = owned_text(params, "developerInstructions") {
            *thread.instructions.borrow_mut() = text;
        }
        if thread.agent_id.borrow().is_none() {
            *thread.agent_id.borrow_mut() = owned_text(params, "openbotAgentId");
        }
        self.apply_config(
            &thread.id,
            &thread.settings,
            thread.transport(),
            text_of(params, "model"),
            text_of(params, "effort"),
            false,
        )
        .await
    }
    pub fn start_thread(self: &Rc<Self>, params: Value, resume: bool) -> Boxed<Outcome<Value>> {
        let client = self.clone();
        Box::pin(async move {
            client.ensure_initialized(None).await?;
            if !client.live.signed_in.get() {
                return Err(client.sign_in_fault());
            }
            let answer = client.begin_thread(params, resume).await;
            client.publish();
            answer
        })
    }
    pub fn sign_in_fault(&self) -> Fault {
        Fault::text(owned_text(&self.config, "signInMessage").unwrap_or_default())
    }
    async fn begin_thread(self: &Rc<Self>, params: Value, resume: bool) -> Outcome<Value> {
        let requested = owned_text(&params, "threadId").filter(|id| resume && !id.is_empty());
        let Some(id) = requested else {
            return self.open_listing_models(&params, false).await;
        };
        let held = self.thread(&id);
        let recovering = held
            .clone()
            .filter(|thread| thread.turn().is_none() && thread.needs_resume.get());
        if let Some(thread) = held.clone().filter(|_| recovering.is_none()) {
            let changed = thread.computer_use != flag_of(&params, "computerUse")
                || self.roots_changed(&thread, &params);
            if thread.turn().is_none() && changed {
                self.close_thread(&thread).await;
            } else {
                self.adopt(&thread, &params).await?;
                return Ok(json!({ "thread": { "id": id } }));
            }
        }
        let starting = self.starting.borrow().get(&id).cloned();
        if let Some(starting) = starting {
            return starting.wait().await;
        }
        let completion = Settled::new();
        self.starting
            .borrow_mut()
            .insert(id.clone(), completion.clone());
        self.closed_sessions.borrow_mut().remove(&id);
        let shared = recovering
            .as_ref()
            .is_some_and(|thread| thread.transport().is_none());
        let closes_held = recovering.as_ref().is_some_and(|thread| {
            shared && self.closes() && !self.resumes() && thread.background_until.get() == 0.0
        });
        let closes_unknown =
            held.is_none() && self.loads() && self.forces_close() && !self.is_released(&id);
        if let Some(agent) = recovering.as_ref().and_then(|thread| thread.transport()) {
            agent.stop().await;
        } else if closes_held || closes_unknown {
            self.stop_subagents_of(&id);
            if let Ok(connection) = self.main().require() {
                let _ = self
                    .timed(
                        "session/close",
                        connection.request("session/close", self.close_params(&id)),
                    )
                    .await;
            }
        }
        let mut answer = self.open_listing_models(&params, true).await;
        if let (Err(fault), Some(thread)) = (&answer, &recovering)
            && self.session_still_active(thread, &params, fault).await
        {
            answer = self.reopen_active(thread, &params).await;
        }
        if let Some(thread) = recovering.filter(|thread| answer.is_ok() && !self.holds(thread)) {
            thread.tools.close(self).await;
        }
        let current = self
            .starting
            .borrow()
            .get(&id)
            .is_some_and(|held| held.same(&completion));
        if current {
            self.starting.borrow_mut().remove(&id);
        }
        completion.done(answer.clone());
        answer
    }
    async fn session_still_active(&self, held: &Thread, params: &Value, fault: &Fault) -> bool {
        held.transport().is_none()
            && held.abandoned_turn.get()
            && held.computer_use == flag_of(params, "computerUse")
            && !self.roots_changed(held, params)
            && self.error_is("sessionStillActive", fault).await
    }
    async fn reopen_active(self: &Rc<Self>, held: &Rc<Thread>, params: &Value) -> Outcome<Value> {
        if held.background_until.get() != 0.0 {
            return self.keep_active(held, params).await;
        }
        self.stop_subagents_of(&held.id);
        let connection = self.main().require()?;
        let _ = connection.notify("session/cancel", json!({ "sessionId": held.id }));
        let _ = self
            .timed(
                "session/close",
                connection.request("session/close", self.close_params(&held.id)),
            )
            .await;
        match self.open_listing_models(params, true).await {
            Err(fault) if self.session_still_active(held, params, &fault).await => {
                self.keep_active(held, params).await
            }
            answer => answer,
        }
    }
    async fn keep_active(self: &Rc<Self>, held: &Rc<Thread>, params: &Value) -> Outcome<Value> {
        if held.open_prompts.get() > 0 {
            return Err(Fault::new(
                "sessionBusy",
                self.t_label("error.provider.acpSessionBusy"),
            ));
        }
        self.adopt(held, params).await?;
        held.needs_resume.set(false);
        held.abandoned_turn.set(false);
        self.warn(
            "An ACP agent still holds a session after a stopped turn. OpenBot keeps using it.",
            json!({}),
        );
        Ok(json!({ "thread": { "id": held.id } }))
    }
    async fn open_listing_models(self: &Rc<Self>, params: &Value, resume: bool) -> Outcome<Value> {
        match self.open_thread(params, resume).await {
            Err(fault) if fault.is("modelsNotLoaded") => {
                self.warn(
                    "An agent session opened without its model list. The session opens again.",
                    json!({}),
                );
                self.open_thread(params, resume).await
            }
            answer => answer,
        }
    }
    async fn open_thread(self: &Rc<Self>, params: &Value, resume: bool) -> Outcome<Value> {
        let requested = owned_text(params, "threadId").filter(|id| !id.is_empty());
        if let Some(id) = requested
            .as_ref()
            .filter(|_| resume && !self.resumes() && !self.loads())
        {
            return Err(Fault::text(format!("Unknown ACP session: {id}")));
        }
        let cwd = owned_text(params, "cwd")
            .filter(|cwd| !cwd.is_empty())
            .ok_or_else(|| Fault::text("cwd is required."))?;
        let key = uuid();
        let opened = self
            .link
            .call("tools.open", json!({ "key": key, "threadId": requested.clone().unwrap_or_else(uuid), "cwd": cwd, "params": params }))
            .await?;
        let tools = Tools {
            key: key.clone(),
            servers: RefCell::new(array_of(&opened, "bridge")),
        };
        let mut agent = None;
        let answer = self
            .open_session(
                params,
                requested.filter(|_| resume),
                &cwd,
                &opened,
                tools,
                &mut agent,
            )
            .await;
        if let Some(agent) = &agent {
            self.forget_agent(agent);
        }
        let fault = match answer {
            Ok(id) => return Ok(json!({ "thread": { "id": id } })),
            Err(fault) => fault,
        };
        let refused = self.refused_open(fault, agent.as_ref()).await;
        let _ = self.link.call("tools.close", json!({ "key": key })).await;
        if let Some(agent) = agent {
            agent.stop().await;
        }
        Err(refused)
    }
    async fn refused_open(self: &Rc<Self>, fault: Fault, agent: Option<&Rc<Agent>>) -> Fault {
        if self.has("authRequiredSignsOut") && fault.is_rpc() && fault.code == Some(-32000) {
            if let Some(message) = self.option_text("savedKeyRefusedMessage").await {
                return Fault::new("signIn", message);
            }
            if let Some(message) = self.option_text("authBlockedMessage").await {
                self.tell_exit(&Fault::text(message.clone()), false);
                return Fault::text(message);
            }
            self.live.signed_in.set(false);
            self.tell_exit(&self.sign_in_fault(), false);
        }
        if !self.live.signed_in.get() {
            return self.sign_in_fault();
        }
        match agent {
            Some(agent) => agent.explain_end(fault, agent.ended(), false).await,
            None => fault,
        }
    }
    async fn after_sign_in_read<F>(
        &self,
        agent: Option<&Rc<Agent>>,
        request: impl Fn() -> F,
    ) -> Outcome<Value>
    where
        F: Future<Output = Outcome<Value>>,
    {
        match request().await {
            Err(fault)
                if agent.is_some()
                    && self.has("authRequiredSignsOut")
                    && fault.is_rpc()
                    && fault.code == Some(-32000) =>
            {
                sleep_ms(SIGN_IN_RETRY_MS).await;
                request().await
            }
            answer => answer,
        }
    }
    async fn open_session(
        self: &Rc<Self>,
        params: &Value,
        requested: Option<String>,
        cwd: &str,
        opened: &Value,
        tools: Tools,
        started: &mut Option<Rc<Agent>>,
    ) -> Outcome<String> {
        if self.uses_session_processes() {
            *started = Some(self.start_session_agent().await?);
        }
        let agent = started.clone();
        let connection = || match &agent {
            Some(agent) => agent.require(),
            None => self.main().require(),
        };
        let roots = strings_of(params, "runtimeWorkspaceRoots");
        let mut fixed = self.session_params(json!({ "cwd": cwd }));
        if self.takes_directories() {
            let mut directories = roots.clone();
            if self.has("workspaceAsAdditionalDirectory") {
                directories.retain(|root| root != cwd);
                directories.insert(0, cwd.to_owned());
            }
            fixed["additionalDirectories"] = json!(directories);
        }
        let given = array_of(opened, "given");
        let with_servers = |tools: &Tools| {
            let mut servers = given.clone();
            servers.extend(tools.servers.borrow().iter().cloned());
            merged(fixed.clone(), json!({ "mcpServers": servers }))
        };
        let mut restore = with_servers(&tools);
        let sent_at = now_ms();
        let response = match &requested {
            Some(id) => {
                let method = if self.resumes() { "resume" } else { "load" };
                let full = merged(json!({ "sessionId": id }), restore.clone());
                self.after_sign_in_read(agent.as_ref(), || {
                    self.limit_open(
                        self.restore_session(agent.clone(), full.clone(), method),
                        if method == "resume" {
                            "session/resume"
                        } else {
                            "session/load"
                        },
                        agent.is_some(),
                    )
                })
                .await?
            }
            None => {
                self.after_sign_in_read(agent.as_ref(), || {
                    let restore = restore.clone();
                    self.limit_open(
                        async { connection()?.request_record("session/new", restore).await },
                        "session/new",
                        agent.is_some(),
                    )
                })
                .await?
            }
        };
        let id = match requested.clone() {
            Some(id) => id,
            None => owned_text(&response, "sessionId")
                .ok_or_else(|| Fault::text("The ACP agent returned no session ID."))?,
        };
        let listing = self.session_models(&response);
        if agent.is_some()
            && self.has("modelsLoadWithSession")
            && array_of(&listing, "models").is_empty()
            && !self.live.models.borrow().is_empty()
        {
            return Err(Fault::new(
                "modelsNotLoaded",
                self.t_label("error.provider.acpModelsNotLoaded"),
            ));
        }
        let opened_at = now_ms();
        let mut tools_sent_at = sent_at;
        let mut dropped = false;
        if let Some(limit) = self.limit("mcpConnectLimitMs").filter(|_| self.resumes())
            && tools.dropped(self, sent_at, limit).await
        {
            self.say(format!(
                "{} did not load OpenBot's tools in time. The session opens again.",
                self.label()
            ));
            tools.renew(self).await?;
            restore = with_servers(&tools);
            tools_sent_at = now_ms();
            let full = merged(json!({ "sessionId": id }), restore.clone());
            let retried = self
                .limit_open(
                    self.restore_session(agent.clone(), full, "resume"),
                    "session/resume",
                    agent.is_some(),
                )
                .await;
            dropped = tools.dropped(self, tools_sent_at, limit).await;
            if retried.is_err() || dropped {
                self.say(format!(
                    "{} still did not load OpenBot's tools.",
                    self.label()
                ));
            }
        }
        if self.has("mcpServersLoadWithSession") && !tools.reached(self).await {
            return Err(self.text_fault("error.provider.acpMcpNotLoaded"));
        }
        tools.call(self, "setThreadId", json!([id])).await?;
        let recalled = self
            .link
            .call("recallPrompts", json!({ "sessionId": id }))
            .await?;
        let prompts = self.kept_prompts(&id, requested.is_some(), &recalled);
        let listed = self.lists_tools(&tools, sent_at, opened_at - sent_at).await;
        let thread = Rc::new(Thread {
            id: id.clone(),
            cwd: cwd.to_owned(),
            instructions: RefCell::new(
                owned_text(params, "developerInstructions").unwrap_or_default(),
            ),
            agent_id: RefCell::new(owned_text(params, "openbotAgentId")),
            prompts: RefCell::new(prompts),
            settings: RefCell::new(Settings {
                options: response
                    .get("configOptions")
                    .filter(|options| options.is_array())
                    .cloned()
                    .unwrap_or_else(|| json!([])),
                model: owned_text(&listing, "currentModelId"),
                overrides: Value::Null,
            }),
            tools,
            tools_listed: Cell::new(listed),
            tools_sent_at: Cell::new(tools_sent_at),
            tools_dropped: Cell::new(dropped),
            transport: RefCell::new(agent.clone()),
            dynamic_tools: opened
                .get("dynamicTools")
                .cloned()
                .unwrap_or_else(|| json!([])),
            roots,
            computer_use: flag_of(params, "computerUse"),
            restore: RefCell::new(restore),
            shown_ids: RefCell::new(json!([])),
            shown_tail: RefCell::new(empty_tail()),
            throwaway: flag_of(params, "ephemeral"),
            keeps_history: params.get("persistSession") != Some(&Value::Bool(false)),
            active: RefCell::default(),
            needs_resume: Cell::default(),
            abandoned_turn: Cell::default(),
            open_prompts: Cell::default(),
            idle_release: RefCell::default(),
            idle_since: Cell::default(),
            background_until: Cell::default(),
            background_since: Cell::default(),
            background_updated_at: RefCell::default(),
            background_skip_until: Cell::default(),
            prompt_unconfirmed: Cell::default(),
            background_replay: RefCell::default(),
            work_hold: RefCell::default(),
            wakes_after_commands: Cell::default(),
            shows_command_wait: Cell::default(),
            left_out: RefCell::default(),
            wake: RefCell::default(),
        });
        self.apply_config(
            &id,
            &thread.settings,
            agent.clone(),
            text_of(params, "model"),
            text_of(params, "effort"),
            false,
        )
        .await?;
        if agent.is_some() && !self.main().running() {
            return Err(Fault::text(crate::agent::NOT_RUNNING));
        }
        self.threads.borrow_mut().insert(id.clone(), thread.clone());
        self.released.borrow_mut().shift_remove(&id);
        self.arm(&thread);
        let early: Vec<Value> = {
            let mut held = self.early_failures.borrow_mut();
            let (mine, others) = held
                .drain(..)
                .partition(|(_, failure)| text_of(failure, "sessionId") == Some(id.as_str()));
            *held = others;
            Vec::from(mine as std::collections::VecDeque<(f64, Value)>)
                .into_iter()
                .map(|(_, failure)| failure)
                .collect()
        };
        for failure in early {
            self.report_server_failure(&thread, &failure).await;
        }
        Ok(id)
    }
    fn kept_prompts(&self, id: &str, resume: bool, recalled: &Value) -> Prompts {
        if !resume || !self.has("reopenKeepsPrompts") {
            return Prompts::default();
        }
        if self.has("keepsFailedPrompts")
            && let Some(held) = self
                .thread(id)
                .filter(|held| !held.prompt_unconfirmed.get())
        {
            return held.prompts.borrow().clone();
        }
        if let Some(released) = self.released.borrow().get(id) {
            return released.prompts.clone();
        }
        Prompts {
            instructions_sent: owned_text(recalled, "instructionsSent"),
            context_used: None,
            since_instructions: number_of(recalled, "sinceInstructions").unwrap_or(0.0),
        }
    }
    pub async fn lists_tools(&self, tools: &Tools, sent_at: f64, waited: f64) -> bool {
        let limit = self.trait_of("mcpListLimit");
        let applies = text_of(limit, "since").is_some_and(|since| self.reaches(since));
        if !applies || tools.servers.borrow().is_empty() {
            return true;
        }
        let window = (number_of(limit, "ms").unwrap_or(0.0) + MCP_LIST_MARGIN_MS).max(waited);
        tools.listed_within(self, sent_at, Some(window)).await
    }
    pub async fn drops_tools(&self, thread: &Thread) -> bool {
        let Some(limit) = self.limit("mcpConnectLimitMs").filter(|_| self.resumes()) else {
            return false;
        };
        if now_ms() - thread.tools_sent_at.get() < limit || thread.tools.servers.borrow().is_empty()
        {
            return false;
        }
        if thread.tools.listed_within(self, 0.0, None).await {
            return false;
        }
        if thread
            .tools
            .dropped(self, thread.tools_sent_at.get(), limit)
            .await
        {
            thread.tools_dropped.set(true);
        }
        thread.tools_dropped.get()
    }
    pub async fn restore_session(
        self: &Rc<Self>,
        agent: Option<Rc<Agent>>,
        request: Value,
        method: &'static str,
    ) -> Outcome<Value> {
        let session = owned_text(&request, "sessionId").unwrap_or_default();
        let connection = || match &agent {
            Some(agent) => agent.require(),
            None => self.main().require(),
        };
        let wire = if method == "resume" {
            "session/resume"
        } else {
            "session/load"
        };
        let restore = || async { connection()?.request_record(wire, request.clone()).await };
        let missing =
            |cause: &Fault| missing_session(format!("ACP session not found: {session}"), cause);
        let fault = match restore().await {
            Ok(answer) => {
                if method == "load"
                    && self
                        .hook("loadInsteadOfResume.missing", json!([answer]))
                        .await?
                        == Value::Bool(true)
                {
                    return Err(missing(&Fault::new("text", "empty session/load reply")));
                }
                return Ok(answer);
            }
            Err(fault) => fault,
        };
        if method == "load" && self.session_missing(&fault, &session).await {
            return Err(missing(&fault));
        }
        if self.error_is("sessionBusy", &fault).await {
            return Err(Fault::new(
                "sessionBusy",
                self.t_label("error.provider.acpSessionBusy"),
            ));
        }
        let recovery = self
            .error_hook("restoreFailure", &fault, &[json!(method)])
            .await;
        let recovery = recovery.as_str().unwrap_or("").to_owned();
        if recovery.is_empty() {
            if unloadable(&fault, method) {
                let reason = failure_text(&fault);
                self.warn(
                    "An ACP agent could not open a saved session. OpenBot starts a new one.",
                    json!({ "method": method, "reason": reason }),
                );
                return Err(missing(&fault));
            }
            return Err(fault);
        }
        if recovery == "wait-for-start" {
            sleep_ms(WAIT_FOR_START_MS).await;
            return restore().await;
        }
        let listing = self.session_listing(connection()?.as_ref(), &request).await;
        if recovery == "confirm-missing" {
            return Err(if listing == "absent" {
                missing(&fault)
            } else {
                fault
            });
        }
        if listing == "absent" {
            return Err(missing_session(
                format!("OpenCode session not found: {session} (OpenCode service failure)"),
                &fault,
            ));
        }
        sleep_ms(RETRY_AFTER_LIST_MS).await;
        match restore().await {
            Err(fault)
                if self
                    .error_hook("restoreFailure", &fault, &[json!(method)])
                    .await
                    == json!("list-sessions") =>
            {
                Err(
                    Fault::text(self.t("error.provider.opencodeServiceFailure", json!({})))
                        .with(json!({ "cause": fault.wire() })),
                )
            }
            answer => answer,
        }
    }
    async fn session_listing(
        &self,
        connection: &crate::agent::Connection,
        request: &Value,
    ) -> &'static str {
        if self
            .capability("agentCapabilities.sessionCapabilities.list")
            .is_null()
        {
            return "unknown";
        }
        let mut cursor: Option<String> = None;
        for _ in 0..LIST_PAGES {
            let mut params = json!({ "cwd": request["cwd"] });
            if let Some(cursor) = &cursor {
                params["cursor"] = json!(cursor);
            }
            let Ok(response) = connection.request("session/list", params).await else {
                return "unknown";
            };
            let Some(sessions) = response.get("sessions").and_then(Value::as_array) else {
                return "unknown";
            };
            if sessions
                .iter()
                .any(|session| session["sessionId"] == request["sessionId"])
            {
                return "listed";
            }
            cursor = owned_text(&response, "nextCursor").filter(|cursor| !cursor.is_empty());
            if cursor.is_none() {
                return "absent";
            }
        }
        "unknown"
    }
    pub async fn limit_open(
        self: &Rc<Self>,
        request: impl Future<Output = Outcome<Value>>,
        method: &'static str,
        own_agent: bool,
    ) -> Outcome<Value> {
        let limit = self.open_limit();
        let started = now_ms();
        tokio::select! {
            biased;
            answer = request => answer,
            fault = async {
                while now_ms() - started < limit {
                    sleep_ms(limit - (now_ms() - started)).await;
                }
                let silent = now_ms() - started.max(self.main().last_output_at.get());
                let busy = self.all_threads().iter().filter(|thread| thread.transport().is_none()).filter_map(|thread| thread.turn()).any(|turn| turn.data.count("toolItems") > 0 || turn.waits_on_user());
                if own_agent || silent < limit || busy {
                    return self.open_timed_out(method, limit);
                }
                let message = self.t_label("error.provider.acpUnresponsive");
                self.warn("An ACP agent wrote nothing while a session opened, so OpenBot ended its process.", json!({ "method": method, "silentMs": limit }));
                self.end_client(message.clone()).await;
                Fault::timeout(message)
            } => Err(fault),
        }
    }
    pub fn open_timed_out(&self, method: &str, limit: f64) -> Fault {
        self.warn(
            "An ACP agent did not open a session in time. Only this message fails.",
            json!({ "method": method, "limitMs": limit }),
        );
        self.text_fault("error.provider.acpSessionOpenTimedOut")
    }
    pub async fn read_settings(self: &Rc<Self>, id: &str) -> Outcome<Value> {
        self.wake(id).await?;
        let thread = self.need_thread(id)?;
        let options = thread.settings.borrow().options.clone();
        Ok(self.configuration.session_settings(&options))
    }
    pub async fn set_setting(
        self: &Rc<Self>,
        id: &str,
        config: &str,
        value: Value,
    ) -> Outcome<Value> {
        self.wake(id).await?;
        let mut thread = self.need_thread(id)?;
        if thread.turn().is_some() || self.is_opening(id) {
            return Err(Fault::text(
                self.t("error.provider.sessionSettingsBusy", json!({})),
            ));
        }
        if thread.needs_resume.get() && thread.transport().is_some_and(|agent| !agent.running()) {
            self.reopen(&thread).await?;
            thread = self.need_thread(id)?;
        }
        let snapshot = self
            .set_config(
                &thread.id,
                &thread.settings,
                thread.transport(),
                config,
                value,
            )
            .await?;
        self.show_settings(&thread);
        Ok(snapshot)
    }
    pub fn show_settings(&self, thread: &Thread) {
        let settings = self
            .configuration
            .session_settings(&thread.settings.borrow().options);
        self.notify(
            "openbot/sessionSettings/updated",
            merged(json!({ "threadId": thread.id }), settings),
        );
    }
    pub fn show_command_wait(&self, thread: &Thread, shown: bool) {
        if thread.shows_command_wait.replace(shown) != shown {
            self.notify(
                "openbot/background-work",
                json!({ "threadId": thread.id, "running": shown }),
            );
            self.publish();
        }
    }
}

fn unloadable(fault: &Fault, method: &str) -> bool {
    static DAMAGED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?-u:\b)database disk image is malformed(?-u:\b)|(?-u:\b)file is not a database(?-u:\b)|(?-u:\b)database (?:is )?corrupt")
            .expect("valid pattern")
    });
    match (fault.is_rpc(), fault.code) {
        (true, Some(-32603)) => DAMAGED.is_match(&failure_text(fault)),
        (true, Some(-31002)) => {
            method == "load" && fault.message.starts_with("Invalid Unified session store:")
        }
        _ => false,
    }
}
