use crate::agent::Agent;
use crate::base::*;
use crate::client::{Client, helper, logic, turn_logic};
use crate::elicitation::elicitation_reply;
use crate::session::{Thread, Turn};
use crate::updates::tool_call_key;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const TOOL_LIMIT_MARGIN_MS: f64 = 15_000.0;
const STOPPED_WAITING: &str = "provider-stopped-waiting";
const METHOD_NOT_FOUND: i64 = -32601;

type Waits = RefCell<HashMap<String, Signal>>;

struct UserWait(Option<Rc<Turn>>);

impl UserWait {
    fn begin(turn: Option<&Rc<Turn>>) -> Self {
        if let Some(turn) = turn {
            turn.mark_answered();
            turn.data.set(
                "waitingOnUser",
                turn.data.number("waitingOnUser") as i64 + 1,
            );
            turn.data.set("recentSteps", json!([]));
            turn.data.set("repeatedTexts", json!({}));
        }
        UserWait(turn.cloned())
    }
}

impl Drop for UserWait {
    fn drop(&mut self) {
        let Some(turn) = &self.0 else { return };
        turn.data.set(
            "waitingOnUser",
            turn.data.number("waitingOnUser") as i64 - 1,
        );
        turn.last_activity.set(now_ms());
        if !turn.waits_on_user() {
            turn.release_user_wait();
        }
    }
}

struct Waiting<'a> {
    waits: &'a Waits,
    keys: Vec<String>,
    signal: Signal,
}

impl<'a> Waiting<'a> {
    fn begin(waits: &'a Waits, keys: Vec<String>) -> Self {
        let signal = Signal::default();
        for key in &keys {
            waits.borrow_mut().insert(key.clone(), signal.clone());
        }
        Waiting {
            waits,
            keys,
            signal,
        }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut waits = self.waits.borrow_mut();
        for key in &self.keys {
            if waits.get(key).is_some_and(|held| held.same(&self.signal)) {
                waits.remove(key);
            }
        }
    }
}

fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

fn selected(option: &str) -> Value {
    json!({ "outcome": { "outcome": "selected", "optionId": option } })
}

impl Client {
    pub fn stop_waiting(&self, waits: &Waits, call: &str) {
        let signal = waits.borrow().get(call).cloned();
        if let Some(signal) = signal {
            signal.fire_with(Some(STOPPED_WAITING));
        }
    }
    pub fn cancel_permission(&self, agent: &Agent, request: &Value) {
        let call = {
            let mut requests = agent.permission_requests.borrow_mut();
            let Some(index) = requests.iter().position(|(id, _)| id == request) else {
                return;
            };
            requests.remove(index).1
        };
        if self.permission_waits.borrow().contains_key(&call) {
            self.stop_waiting(&self.permission_waits, &call);
        } else {
            self.permission_cancels.borrow_mut().insert(call);
        }
    }
    pub async fn agent_request(
        self: &Rc<Self>,
        agent: &Rc<Agent>,
        method: &str,
        params: Value,
    ) -> Outcome<Value> {
        let name = method.strip_prefix('_').unwrap_or(method);
        match method {
            "session/request_permission" => {
                let answer = self.request_permission(&params).await;
                let session = text_of(&params, "sessionId").unwrap_or("");
                let call = tool_call_key(
                    session,
                    params
                        .get("toolCall")
                        .and_then(|call| text_of(call, "toolCallId"))
                        .unwrap_or(""),
                );
                self.permission_cancels.borrow_mut().remove(&call);
                let mut requests = agent.permission_requests.borrow_mut();
                if let Some(index) = requests.iter().position(|(_, held)| *held == call) {
                    requests.remove(index);
                }
                answer
            }
            "elicitation/create" => self.create_elicitation(&params).await,
            _ if self.trait_of("mcpElicitationMethod").as_str() == Some(name) => {
                self.mcp_elicitation(&params).await
            }
            "fs/read_text_file"
            | "fs/write_text_file"
            | "terminal/create"
            | "terminal/output"
            | "terminal/release"
            | "terminal/wait_for_exit"
            | "terminal/kill" => Err(Fault::rpc(
                METHOD_NOT_FOUND,
                "\"Method not found\"",
                Some(json!({ "method": method })),
            )),
            _ => self.user_input(method, &params).await,
        }
    }
    fn first_session(&self, params: &Value) -> Option<String> {
        owned_text(params, "sessionId").or_else(|| self.threads.borrow().keys().next().cloned())
    }
    async fn mcp_call(self: &Rc<Self>, thread: &Thread, call: &Value) -> Outcome<Value> {
        let mut names: Vec<Value> = thread
            .restored_servers()
            .iter()
            .map(|server| server["name"].clone())
            .collect();
        names.extend(
            self.own_servers(&thread.cwd)
                .await?
                .as_array()
                .cloned()
                .unwrap_or_default(),
        );
        let target = logic(
            "mcpTargetPlan",
            json!({ "rawInput": call.get("rawInput"), "title": call.get("title"), "serverNames": names }),
        );
        let Some(server) = text_of(&target, "server") else {
            return Ok(Value::Null);
        };
        let app = self.saved_name(&thread.cwd, server).await;
        let input = match target.get("input") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(value) => Some(value.to_string()),
        };
        let shown = match input.filter(|input| !input.is_empty() && input != "{}") {
            Some(input) => logic(
                "cutApprovalInput",
                json!({ "text": self.redacted(&input).await }),
            ),
            None => Value::Null,
        };
        let tool = logic(
            "readableToolName",
            json!({ "tool": target["tool"], "server": server }),
        );
        Ok(
            json!({ "reason": self.t("status.agent.mcpToolApproval", json!({ "app": app, "tool": tool })), "input": shown }),
        )
    }
    async fn request_permission(self: &Rc<Self>, params: &Value) -> Outcome<Value> {
        let session = owned_text(params, "sessionId").unwrap_or_default();
        let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let options = array_of(params, "options");
        if flag_of(&self.config, "profileGeneration") {
            let allow = options
                .iter()
                .find(|option| option["kind"] == "allow_once")
                .and_then(|option| owned_text(option, "optionId"));
            if let Some(allow) = allow.filter(|_| flag_of(&self.config, "mediaGeneration")) {
                let permitted = self.hook("mediaTools.permitted", json!([call])).await?;
                if permitted.as_str().is_some_and(|kind| !kind.is_empty()) {
                    return Ok(selected(&allow));
                }
            }
            if let Some(turn) = self.turn_of(&session) {
                turn.data.set("refusedTool", true);
            }
            return Ok(cancelled());
        }
        if self.replays.borrow().contains_key(&session) {
            return Ok(cancelled());
        }
        let thread = self.thread(&session);
        let turn = thread.as_ref().and_then(|thread| thread.turn());
        if turn.is_none()
            && thread
                .as_ref()
                .is_some_and(|thread| thread.needs_resume.get())
        {
            return Ok(cancelled());
        }
        let turn_id = turn.as_ref().map_or_else(uuid, |turn| turn.id.clone());
        let id = owned_text(&call, "toolCallId").unwrap_or_default();
        let held = |field: &str| {
            turn.as_ref()
                .map_or(Value::Null, |turn| turn.data.entry(field, &id))
        };
        let arguments = held("toolItems")
            .get("arguments")
            .cloned()
            .unwrap_or(Value::Null);
        let confined = flag_of(&self.config, "confine");
        let plan = turn_logic(
            "permissionOpenPlan",
            json!({
                "params": params,
                "turnPresent": turn.is_some(),
                "threadPresent": thread.is_some(),
                "turnStopped": turn.as_ref().is_some_and(|turn| turn.stopped()),
                "turnCompleting": turn.as_ref().is_some_and(|turn| turn.completing.get()),
                "quietNoUpdate": turn.as_ref().is_some_and(|turn| turn.quiet_no_update.get()),
                "confine": confined,
                "bridgeToolsWithoutCard": self.has("bridgeToolsWithoutCard"),
                "mcpCallInputNamesServer": self.has("mcpCallInputNamesServer"),
                "toolNameInTitle": self.has("toolNameInTitle"),
                "fallbackKind": held("toolKinds"),
                "fallbackLocations": held("toolLocations"),
                "fallbackArguments": arguments,
                "fallbackTitle": held("toolNames"),
                "dynamicTools": thread.as_ref().map_or_else(|| json!([]), |thread| thread.tool_names()),
                "bridgeServers": thread.as_ref().map(|thread| thread.tools.names()).unwrap_or_default(),
                "restoreServers": thread.as_ref().map(|thread| names_of(&thread.restored_servers())).unwrap_or_default(),
            }),
        );
        if !plan.is_object() {
            return Ok(cancelled());
        }
        if let Some(option) = text_of(&plan, "allowedOptionId").filter(|option| !option.is_empty())
        {
            return Ok(selected(option));
        }
        let mcp = match &thread {
            Some(thread) if plan["kind"] == "permissions" => {
                self.mcp_call(thread, &plan["namedToolCall"]).await?
            }
            _ => Value::Null,
        };
        let request = turn_logic(
            "permissionRequestPlan",
            json!({
                "params": params,
                "plan": plan,
                "mcpCall": mcp,
                "turnId": turn_id,
                "cwd": thread.as_ref().map(|thread| thread.cwd.clone()),
                "confine": confined,
            }),
        );
        let paths = array_of(&request, "filePaths");
        if let Some(turn) = turn
            .as_ref()
            .filter(|turn| !paths.is_empty() && !turn.data.has_entry("toolLocations", &id))
        {
            turn.data.put_entry(
                "toolLocations",
                &id,
                paths.iter().map(|path| json!({ "path": path })).collect(),
            );
        }
        let key = owned_text(&request, "call").unwrap_or_default();
        let waiting = Waiting::begin(&self.permission_waits, vec![key.clone()]);
        if self.permission_cancels.borrow_mut().remove(&key) {
            waiting.signal.fire_with(Some(STOPPED_WAITING));
        }
        let asked = self
            .ask_user(
                turn.as_ref(),
                text_of(&request, "method").unwrap_or(""),
                request["request"].clone(),
                &waiting.signal,
            )
            .await;
        let stopped = turn.as_ref().is_some_and(|turn| turn.stopped());
        let gone = waiting.signal.fired();
        let answer = match asked {
            Err(_) if stopped || gone => Value::Null,
            other => other?,
        };
        if stopped
            || turn.as_ref().is_some_and(|turn| turn.completing.get())
            || (answer.is_null() && gone)
        {
            return Ok(cancelled());
        }
        let earlier = held("toolItems")
            .get("arguments")
            .cloned()
            .unwrap_or(Value::Null);
        let outcome = turn_logic(
            "permissionOutcome",
            json!({
                "result": answer,
                "options": options,
                "toolKind": plan["toolKind"],
                "turnPresent": turn.is_some(),
                "plan": plan,
                "earlierInput": earlier,
                "approvedEditSweep": self.has("approvedEditSweep"),
            }),
        );
        if let (Some(turn), Some(paths)) = (
            &turn,
            outcome
                .get("approvedEditPaths")
                .filter(|paths| paths.is_array()),
        ) {
            turn.data
                .push("approvedEdits", json!({ "id": id, "paths": paths }));
        }
        let option = text_of(&outcome, "optionId")
            .filter(|option| outcome["outcome"] == "selected" && !option.is_empty());
        Ok(option.map_or_else(cancelled, selected))
    }
    async fn ask_user(
        &self,
        turn: Option<&Rc<Turn>>,
        method: &str,
        params: Value,
        waiting: &Signal,
    ) -> Outcome<Value> {
        let _wait = UserWait::begin(turn);
        let request = json!({ "method": method, "params": params });
        match turn {
            Some(turn) => {
                self.link
                    .ask("request", request, &[&turn.stop, waiting])
                    .await
            }
            None => self.link.ask("request", request, &[waiting]).await,
        }
    }
    async fn user_input(self: &Rc<Self>, method: &str, params: &Value) -> Outcome<Value> {
        let session = self
            .first_session(params)
            .filter(|session| !session.is_empty());
        let name = method.strip_prefix('_').unwrap_or(method);
        let own = ["userQuestions", "planApproval"]
            .into_iter()
            .find(|own| self.trait_of(&format!("{own}.method")).as_str() == Some(name));
        let reply = async |own: &str, asked: Value, answers: Value| {
            self.hook(&format!("{own}.reply"), json!([asked, answers]))
                .await
        };
        if session
            .as_deref()
            .is_some_and(|session| self.replays.borrow().contains_key(session))
        {
            return match own {
                Some(own) => reply(own, json!([]), json!({})).await,
                None => Ok(json!({})),
            };
        }
        let turn = session.as_deref().and_then(|session| self.turn_of(session));
        let turn_id = turn.as_ref().map_or_else(uuid, |turn| turn.id.clone());
        let mut request = record(params.clone());
        let mut asked = Value::Null;
        let mut calls = Vec::new();
        if let Some(own) = own {
            let questions = if self.has(&format!("{own}.questions")) {
                self.hook(&format!("{own}.questions"), json!([params]))
                    .await?
            } else {
                array_of(params, "questions")
                    .into_iter()
                    .filter(Value::is_object)
                    .collect()
            };
            asked = helper("normalizeQuestions", json!({ "questions": questions }));
            request.insert("questions".into(), asked.clone());
            if let (Some(session), Some(call)) = (
                &session,
                text_of(params, "toolCallId").filter(|call| !call.is_empty()),
            ) {
                calls.push(tool_call_key(session, call));
            }
        }
        request.insert("threadId".into(), json!(session));
        request.insert("turnId".into(), json!(turn_id));
        request.insert("sourceMethod".into(), json!(method));
        let waiting = Waiting::begin(&self.question_waits, calls);
        let answered = {
            let _wait = UserWait::begin(turn.as_ref());
            let request = json!({ "method": "item/tool/requestUserInput", "params": request });
            self.link.ask("request", request, &[&waiting.signal]).await
        };
        let result = match answered {
            Err(_) if waiting.signal.fired() => json!({}),
            other => other?,
        };
        let Some(own) = own else {
            return Ok(if result.is_object() {
                result
            } else {
                json!({})
            });
        };
        let answers = helper(
            "userInputAnswers",
            json!({ "asked": asked, "result": result }),
        );
        reply(own, asked, answers).await
    }
    async fn mcp_elicitation(self: &Rc<Self>, params: &Value) -> Outcome<Value> {
        let session = self
            .first_session(params)
            .filter(|session| !session.is_empty());
        if session
            .as_deref()
            .is_some_and(|session| self.replays.borrow().contains_key(session))
        {
            return Ok(json!({ "outcome": "cancel" }));
        }
        let turn = session.as_deref().and_then(|session| self.turn_of(session));
        let items: Vec<Value> = turn.as_ref().map_or_else(Vec::new, |turn| {
            turn.data.with("toolItems", |items| {
                items
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(id, item)| json!([id, text_of(item, "name")]))
                    .collect()
            })
        });
        let calls = helper(
            "mcpElicitationServerCalls",
            json!({ "sessionId": session, "serverName": text_of(params, "serverName"), "turnPresent": turn.is_some(), "toolItems": items }),
        );
        let keys = calls
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let waiting = Waiting::begin(&self.question_waits, keys);
        let turn_id = turn.as_ref().map_or_else(uuid, |turn| turn.id.clone());
        let request = merged(
            params.clone(),
            json!({ "threadId": session, "turnId": turn_id }),
        );
        let unexplained = Signal::default();
        let answered = tokio::select! {
            biased;
            _ = waiting.signal.wait() => {
                unexplained.fire();
                Ok(Value::Null)
            }
            answer = self.ask_user(turn.as_ref(), "mcpServer/elicitation/request", request, &unexplained) => answer,
        };
        let result = match answered {
            Err(_)
                if waiting.signal.fired() || turn.as_ref().is_some_and(|turn| turn.stopped()) =>
            {
                Value::Null
            }
            other => other?,
        };
        let content = result.get("content").filter(|content| content.is_object());
        Ok(turn_logic(
            "elicitationOutcome",
            json!({ "action": text_of(&result, "action"), "content": content }),
        ))
    }
    async fn create_elicitation(self: &Rc<Self>, params: &Value) -> Outcome<Value> {
        let properties = params
            .get("requestedSchema")
            .and_then(|schema| record_of(schema, "properties"))
            .unwrap_or_default();
        let fields = self
            .link
            .call(
                "rule",
                json!({ "name": "elicitationFields", "args": [params] }),
            )
            .await?;
        let questions = helper(
            "createElicitationQuestions",
            json!({ "params": params, "fields": fields }),
        );
        let result = self
            .user_input(
                "session/elicitation",
                &merged(params.clone(), json!({ "questions": questions })),
            )
            .await?;
        let answers = result.get("answers").and_then(Value::as_object);
        elicitation_reply(&properties, answers)
            .ok_or_else(|| Fault::text("Native operation is unavailable."))
    }
    pub fn begin_tool(&self, params: &Value) -> Value {
        let session = text_of(params, "threadId").unwrap_or("");
        if self.replays.borrow().contains_key(session) {
            let refusal =
                json!([{ "type": "inputText", "text": "History replay cannot execute tools." }]);
            return json!({ "refused": { "success": false, "contentItems": refusal } });
        }
        let Some(turn) = self.turn_of(session) else {
            return json!({});
        };
        turn.mark_answered();
        if text_of(params, "turnId") != Some(turn.id.as_str()) {
            return json!({});
        }
        turn.data.set(
            "openbotToolCalls",
            turn.data.number("openbotToolCalls") as i64 + 1,
        );
        json!({ "owned": true, "answerBeforeMs": self.limit("mcpToolCallLimitMs").map(|limit| limit - TOOL_LIMIT_MARGIN_MS) })
    }
    pub fn end_tool(&self, params: &Value) -> Outcome<Value> {
        let turn = text_of(params, "threadId")
            .and_then(|id| self.turn_of(id))
            .filter(|turn| text_of(params, "turnId") == Some(turn.id.as_str()));
        if let Some(turn) = turn.as_ref().filter(|_| flag_of(params, "owned")) {
            turn.data.set(
                "openbotToolCalls",
                turn.data.number("openbotToolCalls") as i64 - 1,
            );
            turn.last_activity.set(now_ms());
        }
        let Some(result) = params.get("result") else {
            return Ok(Value::Null);
        };
        if logic("isDynamicToolResult", json!({ "value": result })) != Value::Bool(true) {
            return Err(Fault::text(
                "OpenBot returned an invalid dynamic tool result.",
            ));
        }
        if let Some(turn) = turn.filter(|_| flag_of(params, "noUpdateTool")) {
            let first = result
                .get("contentItems")
                .and_then(|items| items.get(0))
                .cloned();
            turn.quiet_no_update
                .set(logic("endsQuiet", json!({ "first": first })) == Value::Bool(true));
        }
        Ok(Value::Null)
    }
}

fn names_of(servers: &[Value]) -> Vec<Value> {
    servers
        .iter()
        .map(|server| server["name"].clone())
        .collect()
}
