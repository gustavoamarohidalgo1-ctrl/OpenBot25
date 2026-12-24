use crate::agent::Agent;
use crate::base::*;
use crate::client::{Client, failure_text, helper, logic, turn_logic};
use crate::session::{Thread, Turn, Wake, empty_tail, fresh_leading};
use serde_json::{Value, json};
use std::rc::Rc;

const COMPACTION_RATIO: f64 = 0.6;
const BACKGROUND_SKIP_MS: f64 = 30_000.0;
const EARLY_FAILURES: usize = 50;
const EARLY_FAILURE_TTL_MS: f64 = 60_000.0;
const OPENCODE_CHILD_UPDATE: &str = "opencode/session/child_update";
const CONFIRMING: [&str; 5] = [
    "user_message_chunk",
    "agent_message_chunk",
    "agent_thought_chunk",
    "tool_call",
    "tool_call_update",
];

pub fn int(value: f64) -> Value {
    json!(value as i64)
}

fn kind_of(update: &Value) -> &str {
    text_of(update, "sessionUpdate").unwrap_or("")
}

fn chunk_text(update: &Value) -> Option<&str> {
    let content = update.get("content")?;
    if content.get("type")? != "text" {
        None
    } else {
        text_of(content, "text")
    }
}

fn is_tool(update: &Value) -> bool {
    matches!(kind_of(update), "tool_call" | "tool_call_update")
}

fn call_id(update: &Value) -> &str {
    text_of(update, "toolCallId").unwrap_or("")
}

pub fn own_reply_step(update: &Value) -> Option<&'static str> {
    match (kind_of(update), text_of(update, "status")) {
        ("tool_call_update", Some("completed" | "failed")) => Some("reported"),
        ("agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "plan", _) => Some("open"),
        _ => None,
    }
}

pub fn text_update(text: &str, message: &Value) -> Value {
    let mut update = json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } });
    if message.as_str().is_some_and(|id| !id.is_empty()) {
        update["messageId"] = message.clone();
    }
    update
}

impl Client {
    async fn update_hooks(&self, update: &Value, first_text: bool) -> Value {
        let shared = [
            "finishedCompaction",
            "modelRetryUpdate",
            "retryUpdate",
            "attemptRetry",
        ];
        let applies = shared.iter().any(|name| self.has(name))
            || (kind_of(update) == "agent_message_chunk"
                && chunk_text(update).is_some()
                && self.has("sdkHarness"))
            || (kind_of(update) == "user_message_chunk" && chunk_text(update).is_some())
            || (is_tool(update) && (self.has("mediaTools") || self.has("unsentTaskTurns")));
        if !applies {
            return Value::Null;
        }
        self.link
            .call(
                "hooks",
                json!({ "update": update, "firstText": first_text }),
            )
            .await
            .unwrap_or(Value::Null)
    }
    fn thread_view(&self, thread: &Thread) -> Value {
        json!({ "id": thread.id, "shownIds": *thread.shown_ids.borrow(), "shownTail": *thread.shown_tail.borrow() })
    }
    fn update_env(&self, thread: &Thread, turn: &Turn, update: &Value, hooks: &Value) -> Value {
        let media = Some(&hooks["mediaKind"])
            .filter(|kind| !kind.is_null())
            .cloned();
        let follows = self.has("unsentBackgroundTurns");
        let tasks = follows && self.has("unsentTaskTurns");
        let attempt = hooks["retryNotice"].clone();
        let progress = if attempt.is_null() {
            String::new()
        } else {
            self.t(
                "status.provider.modelRetryServerError",
                json!({ "provider": self.label(), "attempt": attempt }),
            )
        };
        turn_logic(
            "turnUpdateEnv",
            json!({
                "update": update,
                "turn": { "text": turn.data.get("text") },
                "thread": { "shownTail": *thread.shown_tail.borrow() },
                "base": self.flavor_env,
                "attempt": attempt,
                "quota": hooks["quota"],
                "mcpLoadFailure": turn.data.count("text") == 0 && flag_of(hooks, "mcpLoadFailure"),
                "mediaKind": if is_tool(update) { media.unwrap_or_else(|| turn.data.entry("mediaKinds", call_id(update))) } else { Value::Null },
                "startsTask": flag_of(hooks, "startsTask"),
                "hasLiveKey": follows,
                "toolKey": if tasks { hooks["toolKey"].clone() } else { Value::Null },
                "retryProgressText": progress,
                "texts": self.turn_texts,
            }),
        )
    }
    pub async fn apply_update(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        update: &Value,
    ) {
        let hooks = self
            .update_hooks(update, turn.data.count("text") == 0)
            .await;
        let env = self.update_env(thread, turn, update, &hooks);
        let input = json!({ "update": update, "thread": self.thread_view(thread), "turn": turn.snapshot(), "env": env });
        self.run_plan(thread, turn, logic("applyTurnUpdate", input))
            .await;
    }
    async fn run_plan(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>, plan: Value) {
        if plan.is_null() {
            return;
        }
        for step in array_of(&plan, "steps") {
            self.run_step(thread, turn, &step).await;
        }
        turn.apply(&plan);
        *thread.shown_ids.borrow_mut() = plan["thread"]["shownIds"].clone();
        *thread.shown_tail.borrow_mut() = plan["thread"]["shownTail"].clone();
    }
    async fn media_item(&self, step: &Value) -> Value {
        let item = step["item"].clone();
        if step.get("media").is_none_or(Value::is_null) || item.is_null() {
            return item;
        }
        let args = json!([step["media"]["kind"], item, step["media"].get("content")]);
        self.hook("mediaTools.item", args)
            .await
            .ok()
            .filter(Value::is_object)
            .unwrap_or(item)
    }
    async fn run_step(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>, step: &Value) {
        match text_of(step, "op").unwrap_or("") {
            "emit" => {
                let mut params = record_of(step, "params").unwrap_or_default();
                if step.get("media").is_some_and(|media| !media.is_null())
                    && !step["item"].is_null()
                {
                    params.insert("item".to_owned(), self.media_item(step).await);
                }
                if flag_of(step, "filePathsUndefined") {
                    params.shift_remove("filePaths");
                }
                self.notify(text_of(step, "method").unwrap_or(""), Value::Object(params));
            }
            "markAnswered" => turn.mark_answered(),
            "settleHeldReplies" => {
                let phase = text_of(step, "phase").unwrap_or("commentary");
                for held in turn.held_replies.take() {
                    let mut item = held["item"].clone();
                    item["phase"] = json!(phase);
                    let index = held["index"].as_u64().unwrap_or(0) as usize;
                    if let Some(message) = turn
                        .messages
                        .borrow_mut()
                        .get_mut(index)
                        .filter(|message| **message == held["item"])
                    {
                        *message = item.clone();
                    }
                    self.notify(
                        "item/completed",
                        json!({ "threadId": thread.id, "turnId": turn.id, "item": item }),
                    );
                }
            }
            "messagesAppend" => {
                let item = self.media_item(step).await;
                if !item.is_null() {
                    turn.messages.borrow_mut().push(item);
                }
            }
            "holdReply" if !step["item"].is_null() => {
                let mut messages = turn.messages.borrow_mut();
                turn.held_replies
                    .borrow_mut()
                    .push(json!({ "index": messages.len(), "item": step["item"] }));
                messages.push(step["item"].clone());
            }
            "replaceMessage" if step["emit"].is_object() && step["item"].is_object() => {
                let index = turn
                    .messages
                    .borrow()
                    .iter()
                    .position(|message| message["id"] == step["id"]);
                if let Some(index) = index {
                    turn.messages.borrow_mut()[index] = step["item"].clone();
                    self.notify(
                        "item/completed",
                        merged(
                            step["emit"]["params"].clone(),
                            json!({ "item": step["item"] }),
                        ),
                    );
                }
            }
            "showPlan" => {
                turn.data.set("showedPlanOrCompaction", true);
                let params = json!({ "threadId": thread.id, "turnId": turn.id, "explanation": null, "plan": array_of(step, "plan") });
                self.notify("turn/plan/updated", params);
            }
            "stopRepeating" => {
                self.stop_repeating(thread, turn, text_of(step, "reason").unwrap_or(""))
            }
            "watchBackground" => self.watch_background(thread),
            "abortToolCalls" => {
                let call = text_of(step, "call").unwrap_or("");
                self.stop_waiting(&self.question_waits, call);
                self.stop_waiting(&self.permission_waits, call);
            }
            "foldSubagentTool" => self.fold_subagent_tool(thread, turn, step),
            _ => {}
        }
    }
    pub fn close_reply_before_steer(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
    ) -> crate::client::Boxed<()> {
        let env = turn_logic(
            "completeTurnEnv",
            json!({ "base": self.flavor_env, "texts": self.turn_texts }),
        );
        let input =
            json!({ "turn": turn.snapshot(), "thread": self.thread_view(thread), "env": env });
        let (client, thread, turn) = (self.clone(), thread.clone(), turn.clone());
        Box::pin(async move {
            client
                .run_plan(&thread, &turn, logic("closeReplyBeforeSteer", input))
                .await
        })
    }
    pub async fn release_leading(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>) {
        let leading = turn.data.get("leading");
        let part = |name: &str| text_of(&leading, name).unwrap_or("").to_owned();
        let text = if leading["state"] == "inside" {
            part("moved") + &part("held")
        } else {
            part("held")
        };
        turn.data.edit("leading", |held| {
            held["state"] = json!("answer");
            held["moved"] = json!("");
            held["held"] = json!("");
        });
        if !text.is_empty() {
            self.apply_update(thread, turn, &text_update(&text, &leading["messageId"]))
                .await;
        }
        turn.data.set("leading", fresh_leading());
    }
    pub async fn session_update(self: &Rc<Self>, params: &Value) {
        let Some(session) = owned_text(params, "sessionId") else {
            return;
        };
        let update = params.get("update").cloned().unwrap_or(Value::Null);
        let kind = kind_of(&update).to_owned();
        let replay = self.replays.borrow().get(&session).cloned();
        let background = self.background_loads.borrow().contains_key(&session);
        let live = replay.is_none() && !background && self.thread(&session).is_some();
        let first_text = self
            .turn_of(&session)
            .is_some_and(|turn| turn.data.count("text") == 0);
        let hooks = if live {
            self.update_hooks(&update, first_text).await
        } else {
            Value::Null
        };
        let thread = self.thread(&session);
        let turn = thread.as_ref().and_then(|thread| thread.turn());
        let confirms = thread
            .as_ref()
            .filter(|_| turn.is_some())
            .is_some_and(|thread| {
                now_ms() >= thread.background_skip_until.get()
                    && (CONFIRMING.contains(&kind.as_str())
                        || !hooks["retryUpdate"].is_null()
                        || flag_of(&hooks, "modelRetry"))
            });
        let private = self
            .usage_session
            .borrow()
            .as_ref()
            .map(|(_, id)| id.clone());
        let route = turn_logic(
            "sessionNotificationRoute",
            json!({
                "update": update,
                "sessionId": session,
                "privateSessionId": private,
                "hasReplay": replay.is_some(),
                "hasBackground": background,
                "hasThread": thread.is_some(),
                "activePresent": turn.is_some(),
                "confirmsPrompt": confirms,
                "modelRetryTruthy": turn.is_some() && flag_of(&hooks, "modelRetry"),
                "contextUsed": thread.as_ref().and_then(|thread| thread.prompts.borrow().context_used).map(js_number),
                "compactionRatio": COMPACTION_RATIO,
                "awaitingCommands": turn.as_ref().is_some_and(|turn| turn.data.flag("awaitingCommands")),
                "ownReplyOpen": turn.as_ref().is_some_and(|turn| turn.data.get("ownReply") == "open"),
                "finishedCompactionId": hooks["finishedCompaction"],
            }),
        );
        let code = text_of(&route, "code").unwrap_or("").to_owned();
        match code.as_str() {
            "privatePush" => {
                if let (Some(text), Some(answer)) = (
                    text_of(&route, "privateChunkText"),
                    self.usage_answer.borrow_mut().as_mut(),
                ) {
                    answer.push(text.to_owned());
                }
                return;
            }
            "replay" => {
                if let Some(replay) = replay {
                    self.replay_update(&replay, &session, &update).await;
                }
                return;
            }
            "background" => {
                if let Some((_, updates)) = self.background_loads.borrow_mut().get_mut(&session) {
                    updates.push(update);
                }
                return;
            }
            "private" | "noThread" => return,
            _ => {}
        }
        let Some(thread) = thread else { return };
        if let Some(turn) = &turn {
            if flag_of(&route, "markConfirmed") {
                turn.prompt_confirmed.set(true);
            }
            if flag_of(&route, "resetActivity") {
                turn.last_activity.set(now_ms());
                turn.model_retries.set(0);
            } else if flag_of(&route, "modelRetryPath") {
                turn.model_retries.set(turn.model_retries.get() + 1);
                if turn.model_retries.get() == 1 {
                    turn.last_activity.set(now_ms());
                }
            }
        }
        match code.as_str() {
            "configUpdate" => {
                thread.settings.borrow_mut().options = update
                    .get("configOptions")
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                self.show_settings(&thread);
            }
            "usageUpdate" => self.usage_update(&thread, turn.as_ref(), &route, &update),
            "compactionCompleted" => self.note_compacted(&thread, None),
            "compactionOther" => {}
            "finishedCompaction" => {
                self.note_compacted(&thread, hooks["finishedCompaction"].as_str())
            }
            _ => self.turn_update(&thread, &update, &hooks).await,
        }
    }
    fn usage_update(
        &self,
        thread: &Thread,
        turn: Option<&Rc<Turn>>,
        route: &Value,
        update: &Value,
    ) {
        if let Some(turn) = turn.filter(|turn| {
            flag_of(route, "endOwnReply")
                && turn.data.flag("awaitingCommands")
                && turn.data.get("ownReply") == "open"
        }) {
            turn.data.set("ownReply", "ended");
        }
        if flag_of(route, "compactContext") {
            self.note_compacted(thread, None);
        }
        thread.prompts.borrow_mut().context_used = number_of(update, "used");
        let cost = update.get("cost").filter(|cost| !cost.is_null());
        if let (Some(turn), Some(cost), true) = (turn, cost, flag_of(route, "setCost")) {
            *turn.reported_cost.borrow_mut() = cost.get("amount").cloned().unwrap_or(Value::Null);
        }
        if flag_of(route, "emitUsage") {
            let usage = json!({ "last": { "totalTokens": update.get("used") }, "modelContextWindow": update.get("size") });
            self.notify(
                "thread/tokenUsage/updated",
                json!({ "threadId": thread.id, "tokenUsage": usage }),
            );
        }
    }
    async fn turn_update(self: &Rc<Self>, thread: &Rc<Thread>, update: &Value, hooks: &Value) {
        let Some(turn) = thread.turn().or_else(|| self.own_reply(thread, update)) else {
            return;
        };
        if turn.completing.get() {
            return;
        }
        let retry = if turn.stopped() {
            Value::Null
        } else {
            hooks["retryUpdate"].clone()
        };
        let retrying = turn.data.text("retrying");
        let endpoint = if !retry.is_null() || retrying.is_some() {
            self.endpoint(thread).await
        } else {
            Value::Null
        };
        if !thread.open(&turn) {
            return;
        }
        let served = owned_text(&endpoint, "name").unwrap_or_else(|| self.label());
        let mut env = record(self.update_env(thread, &turn, update, hooks));
        let recovered = match retrying.as_deref() {
            Some("model") => owned_text(&self.turn_texts, "recovered").unwrap_or_default(),
            Some(_) => self.t(
                "status.provider.retryRecovered",
                json!({ "provider": served }),
            ),
            None => String::new(),
        };
        let next_retry = turn.data.number("eventRetries") as i64 + 1;
        let retry_text = if retry.is_null() {
            String::new()
        } else {
            self.retry_text(&retry, &endpoint)
        };
        env.insert(
            "attemptRetry".into(),
            json!(!turn.stopped() && flag_of(hooks, "attemptRetry")),
        );
        env.insert("retryStatusText".into(), json!(retry_text));
        env.insert("retryUpdate".into(), retry);
        env.insert("retryRecoveredText".into(), json!(recovered));
        let event_retry = json!({ "provider": self.label(), "attempt": next_retry });
        env.insert(
            "eventRetryText".into(),
            json!(self.t("status.provider.modelRetryServerError", event_retry)),
        );
        env.insert(
            "userTextIsTurnContextBlock".into(),
            json!(flag_of(hooks, "turnContext")),
        );
        let input = json!({ "update": update, "turn": turn.snapshot(), "thread": self.thread_view(thread), "env": env });
        self.run_plan(thread, &turn, logic("sessionTurn", input))
            .await;
    }
    fn retry_text(&self, retry: &Value, endpoint: &Value) -> String {
        let attempt = &retry["attempt"];
        if let (Some(connection), Some(host)) = (
            text_of(retry, "connection"),
            text_of(endpoint, "host").filter(|host| !host.is_empty()),
        ) {
            let key = match connection {
                "notFound" => "status.provider.endpointRetryNotFound",
                "refused" => "status.provider.endpointRetryRefused",
                "certificate" => "status.provider.endpointRetryCertificate",
                _ => "status.provider.endpointRetryUnreachable",
            };
            return self.t(
                key,
                json!({ "provider": endpoint["name"], "host": host, "attempt": attempt }),
            );
        }
        let key = match text_of(retry, "cause") {
            Some("unreachable") => "status.provider.modelRetryUnreachable",
            Some("outOfMemory") => "status.provider.modelRetryOutOfMemory",
            _ => "status.provider.modelRetryServerError",
        };
        self.t(key, json!({ "provider": self.label(), "attempt": attempt }))
    }
    fn own_reply(self: &Rc<Self>, thread: &Rc<Thread>, update: &Value) -> Option<Rc<Turn>> {
        let wake = thread.wake.borrow().clone()?;
        let blocked =
            self.is_opening(&thread.id) || thread.needs_resume.get() || !self.holds(thread);
        if blocked || own_reply_step(update).is_none() {
            return None;
        }
        wake.left.set(wake.left.get() - 1.0);
        Some(self.follow_own_reply(thread))
    }
    pub fn note_compacted(&self, thread: &Thread, id: Option<&str>) {
        if let Some(turn) = thread.turn() {
            turn.mark_answered();
            turn.data.set("showedPlanOrCompaction", true);
        }
        self.show_compacted(thread, id);
    }
    fn show_compacted(&self, thread: &Thread, id: Option<&str>) {
        thread.prompts.borrow_mut().instructions_sent = None;
        self.link
            .tell("noteCompaction", json!({ "threadId": thread.id }));
        let mut params = json!({ "threadId": thread.id, "status": "completed" });
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            params["compactionId"] = json!(id);
        }
        self.notify("openbot/context-compaction", params);
    }
    fn compaction_notice(&self, notice: &Value) {
        let status = text_of(notice, "status").unwrap_or("");
        let Some(thread) = text_of(notice, "sessionId").and_then(|id| self.thread(id)) else {
            return;
        };
        if let Some(turn) = thread
            .turn()
            .filter(|turn| !turn.completing.get() && !turn.stopped())
        {
            turn.last_activity.set(now_ms());
            turn.compacting.set(status == "running");
        } else if status == "running" {
            return;
        }
        if status == "completed" {
            self.show_compacted(&thread, None);
        } else {
            self.notify(
                "openbot/context-compaction",
                json!({ "threadId": thread.id, "status": status }),
            );
        }
    }
    pub async fn agent_notification(self: &Rc<Self>, method: &str, params: &Value) {
        let name = method.strip_prefix('_').unwrap_or(method);
        let hooked = ["compactionNotice", "retryNotice", "mcpServerFailure"]
            .iter()
            .any(|hook| self.has(hook));
        let notice = if hooked {
            self.link
                .call("noticeHooks", json!({ "method": method, "params": params }))
                .await
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let (retry, failure) = (&notice["retry"], &notice["failure"]);
        let retried = text_of(retry, "sessionId").and_then(|id| self.thread(id));
        let turn = retried.as_ref().and_then(|thread| thread.turn());
        let failed = text_of(failure, "sessionId").and_then(|id| self.thread(id));
        let action = turn_logic(
            "extNotificationAction",
            json!({
                "compactionPresent": notice["compaction"].is_object(),
                "retryPresent": retry.is_object(),
                "threadPresent": retried.is_some(),
                "turnPresent": turn.is_some(),
                "turnCompleting": turn.as_ref().is_some_and(|turn| turn.completing.get()),
                "turnStopped": turn.as_ref().is_some_and(|turn| turn.stopped()),
                "failurePresent": failure.is_object(),
                "closedRecently": text_of(failure, "sessionId").is_some_and(|id| self.closed_recently(id)),
                "closingDiagnostic": flag_of(&notice, "closing"),
                "failureThreadPresent": failed.is_some(),
                "childMethodMatches": name == OPENCODE_CHILD_UPDATE,
                "hasChildUpdates": self.has("childSessionUpdates"),
            }),
        );
        match action.as_str().unwrap_or("") {
            "compaction" => self.compaction_notice(&notice["compaction"]),
            "retry" => {
                let (Some(thread), Some(turn)) = (retried, turn) else {
                    return;
                };
                turn.last_activity.set(now_ms());
                turn.data.set("retrying", "agent");
                let provider = self.served_by(&thread).await;
                let attempts = &retry["attempts"];
                let unreachable = flag_of(retry, "unreachable");
                let key = match (attempts.is_null(), unreachable) {
                    (true, true) => "status.provider.retryUnreachableAgain",
                    (true, false) => "status.provider.retryServerErrorAgain",
                    (false, true) => "status.provider.retryUnreachable",
                    (false, false) => "status.provider.retryServerError",
                };
                let detail = self.t(
                    key,
                    merged(json!({ "provider": provider }), attempts.clone()),
                );
                self.notify(
                    "openbot/turn-progress",
                    json!({ "threadId": thread.id, "turnId": turn.id, "detail": detail }),
                );
            }
            "failureWarn" => {
                let facts = json!({ "server": failure["name"], "reason": failure["reason"] });
                self.warn(
                    "An ACP agent did not start an MCP server of a closing session.",
                    facts,
                );
            }
            "failureReport" => {
                if let Some(thread) = failed {
                    self.report_server_failure(&thread, failure).await;
                }
            }
            "failureUnclaimed" => {
                let now = now_ms();
                let mut early = self.early_failures.borrow_mut();
                early.retain(|(at, _)| now - at < EARLY_FAILURE_TTL_MS);
                early.push_back((now, failure.clone()));
                while early.len() > EARLY_FAILURES {
                    early.pop_front();
                }
            }
            "childUpdate" => self.fold_child_update(params),
            _ => {}
        }
    }
    pub async fn report_server_failure(self: &Rc<Self>, thread: &Thread, failure: &Value) {
        let name = text_of(failure, "name").unwrap_or("");
        let reason = text_of(failure, "reason").unwrap_or("");
        let servers = thread.restored_servers();
        let Some(server) = servers.iter().find(|server| server["name"] == name) else {
            return;
        };
        if thread.tools.holds(server) {
            self.say(format!(
                "{} could not start OpenBot's MCP server {name}: {reason}",
                self.label()
            ));
            return;
        }
        let kind = self
            .link
            .call(
                "rule",
                json!({ "name": "mcpProviderFailureKind", "args": [reason] }),
            )
            .await
            .unwrap_or(Value::Null);
        match kind.as_str() {
            Some("sign_in" | "timeout") => {
                let saved = self.saved_name(&thread.cwd, name).await;
                self.warn(
                    "An ACP agent could not start an MCP server.",
                    json!({ "server": saved, "reason": reason }),
                );
                self.link
                    .tell("mcpFailure", json!({ "name": saved, "kind": kind }));
            }
            _ => {
                let detail = self.t(
                    "error.backend.mcpServerFailedToStart",
                    json!({ "reason": reason }),
                );
                self.report_drop(&thread.cwd, name, &detail);
            }
        }
    }
    pub fn report_drop(&self, cwd: &str, name: &str, detail: &str) {
        self.link.tell(
            "mcpDrop",
            json!({ "cwd": cwd, "name": name, "detail": detail }),
        );
    }
    async fn configured_name(&self, cwd: &str, name: &str) -> Option<String> {
        let named = self
            .link
            .call("mcpName", json!({ "cwd": cwd, "name": name }))
            .await
            .ok()?;
        named.as_str().map(str::to_owned)
    }
    pub async fn saved_name(&self, cwd: &str, name: &str) -> String {
        self.configured_name(cwd, name)
            .await
            .unwrap_or_else(|| name.to_owned())
    }
    pub async fn own_servers(&self, cwd: &str) -> Outcome<Value> {
        let own = self
            .hook("ownMcpServerNames", json!([cwd, { "$argv": true }]))
            .await?;
        Ok(if own.is_array() { own } else { json!([]) })
    }
    pub async fn server_load_failure(
        &self,
        thread: &Thread,
        detail: &str,
    ) -> Outcome<Option<String>> {
        let failure = self
            .hook("sdkHarness.mcpLoadFailure", json!([detail]))
            .await?;
        let Some(name) = text_of(&failure, "name")
            .filter(|name| !thread.tools.names().iter().any(|held| held == name))
        else {
            return Ok(None);
        };
        self.say(detail.to_owned());
        Ok(Some(match self.configured_name(&thread.cwd, name).await {
            Some(name) => self.t(
                "error.backend.mcpServerFailedForProvider",
                json!({ "provider": self.label(), "name": name }),
            ),
            None => self.t(
                "error.provider.acpOwnMcpServerFailed",
                json!({ "provider": self.label(), "name": name }),
            ),
        }))
    }
    pub async fn peek(self: &Rc<Self>, agent: &Rc<Agent>, message: &Value) {
        let (Some(method), Some(params)) = (
            text_of(message, "method"),
            message.get("params").filter(|params| params.is_object()),
        ) else {
            return;
        };
        let event = self
            .hook("replyEvent", json!([method, params]))
            .await
            .unwrap_or(Value::Null);
        match method {
            "session/request_permission" => {
                let id = message
                    .get("id")
                    .filter(|id| id.is_string() || id.is_number());
                let call = params
                    .get("toolCall")
                    .and_then(|call| text_of(call, "toolCallId"))
                    .filter(|id| !id.is_empty());
                if let (Some(id), Some(session), Some(call)) = (
                    id,
                    text_of(params, "sessionId").filter(|id| !id.is_empty()),
                    call,
                ) {
                    let mut requests = agent.permission_requests.borrow_mut();
                    requests.retain(|(held, _)| held != id);
                    requests.push((id.clone(), tool_call_key(session, call)));
                }
            }
            "$/cancel_request" => self.cancel_permission(agent, &params["requestId"]),
            _ => {}
        }
        let turn = text_of(&event, "sessionId").and_then(|id| self.turn_of(id));
        if let Some(turn) = turn.filter(|turn| !turn.completing.get() && !turn.stopped()) {
            turn.data.push(
                "eventReplies",
                json!({ "reply": event["reply"], "failure": event["failure"] }),
            );
        }
    }
    fn loses_prompts(&self, turn: &Turn, status: &str, missing: bool) -> bool {
        if status == "completed" {
            return false;
        }
        if !self.has("keepsFailedPrompts") {
            return status == "failed";
        }
        turn.data.flag("sessionLost")
            || missing
            || (status == "failed" && !turn.prompt_confirmed.get())
    }
    pub async fn complete_turn(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        status: &'static str,
        error: Option<Fault>,
    ) {
        if !thread.open(turn) {
            return;
        }
        turn.completing.set(true);
        let (client, thread, turn) = (self.clone(), thread.clone(), turn.clone());
        Client::shield(async move { client.settle_turn(&thread, &turn, status, error).await })
            .await;
        self.publish();
    }
    async fn settle_turn(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        status: &'static str,
        error: Option<Fault>,
    ) {
        let data = &turn.data;
        let held = turn
            .before_wake_echo
            .borrow_mut()
            .take()
            .unwrap_or_default();
        for update in held {
            self.apply_update(thread, turn, &update).await;
        }
        for (id, failure) in record(data.get("heldToolFailures")) {
            data.drop_entry("heldToolFailures", &id);
            data.edit("unshownTools", |held| {
                if let Some(ids) = held.as_array_mut() {
                    ids.retain(|held| held != id.as_str());
                }
            });
            self.apply_update(thread, turn, &failure).await;
        }
        for id in data
            .get("unshownTools")
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            for held in [
                "toolItems",
                "toolNames",
                "toolKinds",
                "toolLocations",
                "mediaKinds",
            ] {
                data.drop_entry(held, id);
            }
        }
        data.merge(json!({ "unshownTools": [], "heldToolFailures": {} }));
        if self.has("leadingTaggedThoughts") {
            self.release_leading(thread, turn).await;
        }
        turn.answer.borrow().fire();
        if self.has("childSessionUpdates") {
            sleep_ms(1.0).await;
        }
        let missing = match &error {
            Some(error) if status != "completed" => self.session_missing(error, &thread.id).await,
            _ => false,
        };
        if self.loses_prompts(turn, status, missing) {
            thread.prompts.borrow_mut().instructions_sent = None;
            self.link
                .tell("resendContext", json!({ "threadId": thread.id }));
        }
        let completed = status == "completed";
        thread
            .prompt_unconfirmed
            .set(!completed && !data.flag("unprompted") && !turn.prompt_confirmed.get());
        if !completed {
            thread
                .background_skip_until
                .set(now_ms() + BACKGROUND_SKIP_MS);
        }
        if status == "failed" && (data.flag("sessionLost") || missing) {
            self.drop_session(&thread.id);
        }
        let answer = data.string("text");
        let earlier = thread.wake.borrow().as_ref().map(|wake| json!({ "left": int(wake.left.get()), "until": int(wake.until), "commands": wake.commands }));
        let env = turn_logic(
            "completeTurnEnv",
            json!({ "base": self.flavor_env, "texts": self.turn_texts }),
        );
        let plan = logic(
            "completeTurn",
            json!({
                "turn": turn.snapshot(),
                "thread": self.thread_view(thread),
                "env": env,
                "status": status,
                "now": int(now_ms()),
                "earlier": earlier,
                "steersByPrompt": self.steers_by_prompt(),
                "messages": *turn.messages.borrow(),
            }),
        );
        self.run_plan(thread, turn, plan.clone()).await;
        self.end_subagent_turn(&turn.id);
        if let Some(error) = error.filter(|_| status == "failed") {
            self.report_turn_failure(thread, turn, &error, &answer)
                .await;
        }
        let mut fields = Rec::new();
        let unread = array_of(&plan["completedTurnFields"], "unreadSteers");
        if !unread.is_empty() {
            fields.insert("unreadSteers".into(), json!(unread));
        }
        if data.flag("refusedTool") {
            fields.insert("refusedTool".into(), json!(true));
        }
        let finish = |status: &str| {
            let done = merged(
                json!({ "id": turn.id, "status": status }),
                Value::Object(fields.clone()),
            );
            self.notify(
                "turn/completed",
                json!({ "threadId": thread.id, "turn": done }),
            );
            thread.set_turn(None);
            self.turn_ended.notify_waiters();
            self.publish();
        };
        if thread.keeps_history && flag_of(&self.config, "keepsHistory") {
            let fragment = json!({
                "turnId": turn.id, "status": status, "startedAt": turn.started_at, "items": *turn.messages.borrow(), "complete": true,
            });
            if let Err(fault) = self
                .link
                .call(
                    "history.append",
                    json!({ "threadId": thread.id, "fragment": fragment }),
                )
                .await
            {
                self.say(format!("ACP history persistence failed: {}", fault.shown()));
                finish("failed");
                if self.holds(thread) {
                    self.mark_idle(thread);
                }
                return;
            }
        }
        if flag_of(&plan, "commandWake") && self.holds(thread) {
            self.show_command_wait(thread, true);
        }
        let next = &plan["wake"];
        if flag_of(next, "holdForWork") && self.holds(thread) {
            self.hold_for_work(thread);
            self.publish();
        }
        finish(status);
        if !self.holds(thread) {
            return;
        }
        if flag_of(next, "hasWake") {
            let wake = Rc::new(Wake {
                left: std::cell::Cell::new(number_of(next, "left").unwrap_or(0.0)),
                until: number_of(next, "until").unwrap_or(0.0),
                commands: owned_text(next, "commands").unwrap_or_default(),
            });
            *thread.wake.borrow_mut() = Some(wake.clone());
            self.show_command_wait(thread, !wake.commands.is_empty());
            let (client, thread) = (self.clone(), thread.clone());
            self.fork(async move { client.watch_self_wake(&thread, &wake).await });
        } else {
            thread.wake.borrow_mut().take();
        }
        self.mark_idle(thread);
    }
    async fn report_turn_failure(&self, thread: &Thread, turn: &Turn, error: &Fault, answer: &str) {
        let data = &turn.data;
        let facts = json!({
            "error": error.wire(),
            "text": failure_text(error),
            "sessionId": thread.id,
            "model": thread.model(),
            "answer": answer,
        });
        let told = self
            .link
            .call("failure", facts)
            .await
            .unwrap_or(Value::Null);
        let detail = owned_text(&told, "detail").unwrap_or_else(|| "[redacted]".to_owned());
        let verifies = data.flag("accountVerification")
            || (self.has("sdkHarness.accountVerification")
                && self.matches("sdkHarness.accountVerification", &detail));
        if verifies && data.is_null("failureCause") {
            data.set("failureCause", "authentication");
        }
        let message = owned_text(&told, "message").unwrap_or(detail);
        let cause = data
            .text("failureCause")
            .unwrap_or_else(|| failure_cause(error, &told));
        let mut params = json!({ "threadId": thread.id, "turnId": turn.id, "message": message, "causeCode": cause });
        if data.flag("stoppedByOpenBot") {
            params["stoppedBy"] = json!("openbot");
        }
        if let Some(link) = data.text("accountLink").filter(|link| !link.is_empty()) {
            params["link"] = json!(link);
        }
        if data.flag("needsFreshSession") {
            params["freshSession"] = json!(true);
        }
        self.notify("error", params);
    }
    pub async fn fold_background(self: &Rc<Self>, thread: &Rc<Thread>, loaded: Vec<Value>) {
        let open = thread.turn().filter(|turn| turn.data.flag("unprompted"));
        let tasks = self.has("unsentTaskTurns");
        let calls: Vec<&str> = loaded
            .iter()
            .filter(|update| is_tool(update))
            .map(call_id)
            .collect();
        let keys = if tasks && !calls.is_empty() {
            self.link
                .call("toolKeys", json!({ "ids": calls }))
                .await
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let mut index = 0;
        let mut rows = Vec::new();
        for update in &loaded {
            rows.push(match kind_of(update) {
                kind @ ("tool_call" | "tool_call_update") => {
                    index += 1;
                    json!({ "kind": kind, "tool": call_id(update), "key": keys.get(index - 1) })
                }
                kind @ ("agent_message_chunk" | "agent_thought_chunk") => {
                    json!({ "kind": kind, "message": update.get("messageId"), "text": chunk_text(update) })
                }
                kind => json!({ "kind": kind }),
            });
        }
        let held = open.as_ref().map(|turn| {
            let leading = turn.data.get("leading");
            let hidden = format!("{}{}", text_of(&leading, "moved").unwrap_or(""), text_of(&leading, "held").unwrap_or(""));
            json!({
                "heldId": leading["messageId"],
                "hidden": hidden,
                "textId": turn.data.get("textMessageId"),
                "text": utf16_from(&turn.data.string("text"), turn.data.number("textMessageStart") as usize),
                "tools": turn.data.count("toolItems") > 0,
            })
        });
        let plan = helper(
            "backgroundReplayFinal",
            json!({
                "rows": rows,
                "updates": loaded,
                "tasks": tasks,
                "seen": *thread.shown_ids.borrow(),
                "tail": *thread.shown_tail.borrow(),
                "skip": now_ms() < thread.background_skip_until.get(),
                "open": held,
            }),
        );
        match text_of(&plan, "action") {
            Some("mark") => {
                if let Some(shown) = thread.shown_ids.borrow_mut().as_array_mut() {
                    for id in array_of(&plan, "ids") {
                        if !shown.contains(&id) {
                            shown.push(id);
                        }
                    }
                }
                if flag_of(&plan, "reset") {
                    *thread.shown_tail.borrow_mut() = empty_tail();
                }
                return;
            }
            Some("replay") => {}
            _ => return,
        }
        let mut entries: Vec<(Value, Value)> = Vec::new();
        if let Some(text) = text_of(&plan["extra"], "text") {
            entries.push((text_update(text, &plan["extra"]["messageId"]), Value::Null));
        }
        for entry in array_of(&plan, "entries") {
            let Some(update) = entry["index"]
                .as_u64()
                .and_then(|index| loaded.get(index as usize))
            else {
                return;
            };
            let named = if entry["generated"].is_null() {
                update.clone()
            } else {
                merged(update.clone(), json!({ "messageId": entry["generated"] }))
            };
            entries.push((named, entry["required"].clone()));
        }
        let turn = open.unwrap_or_else(|| self.begin_unprompted(thread));
        for (update, required) in entries {
            if !thread.runs(&turn) {
                return;
            }
            if required
                .as_str()
                .is_none_or(|id| turn.data.has_entry("toolItems", id))
            {
                self.apply_update(thread, &turn, &update).await;
            }
        }
        turn.last_activity.set(now_ms());
    }
}

fn js_number(value: f64) -> Value {
    if value.fract() == 0.0 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

pub fn tool_call_key(session: &str, call: &str) -> String {
    json!([session, call]).to_string()
}

fn known(cause: Option<&str>) -> Option<&str> {
    cause.filter(|cause| *cause != "unknown" && !cause.is_empty())
}

fn failure_cause(error: &Fault, told: &Value) -> String {
    let flavored = text_of(told, "flavorCause");
    let read = known(text_of(told, "textCause"))
        .or_else(|| text_of(told, "messageCause"))
        .unwrap_or("unknown");
    if !error.is_rpc() {
        return match (flavored, error.message.as_str()) {
            (Some(cause), _) => cause,
            (None, "max_tokens" | "max_turn_requests") if error.is("text") => "turn_limit",
            (None, "refusal") if error.is("text") => "content_blocked",
            _ if read == "unknown" && error.is("processExit") => "provider_exited",
            _ => read,
        }
        .to_owned();
    }
    let status = logic("dataHttpStatus", json!({ "data": error.data })).as_f64();
    let structured = flavored.or_else(|| status.and_then(http_status_cause));
    let cause = match structured {
        None => read,
        Some("invalid_request" | "permission" | "not_found") if read != "unknown" => read,
        Some(cause) => cause,
    };
    match (error.code, known(Some(cause))) {
        (Some(-32000), _) => "authentication",
        (_, Some(cause)) => cause,
        (Some(-32602..=-32600), None) => "invalid_request",
        (Some(-32002), None) => "not_found",
        (Some(-32603), None) => "provider_internal_error",
        _ => "unknown",
    }
    .to_owned()
}

fn http_status_cause(status: f64) -> Option<&'static str> {
    Some(match status as i64 {
        0 => "network",
        400 | 422 => "invalid_request",
        401 => "authentication",
        402 => "billing",
        403 => "permission",
        404 => "not_found",
        408 | 504 => "timeout",
        409 => "conflict",
        410 => "model_not_found",
        413 => "context_too_long",
        429 => "rate_limit",
        500..=599 => "provider_unavailable",
        _ => return None,
    })
}
