use crate::context_categories;
use crate::engine::{Control, HostCallEnd, State, Turn, TurnError, state, turn_context};
use crate::logic::{self, helper, pure};
use crate::process::CliEvent;
use crate::tools;
use crate::wire::{self, Failure, flag, localized, notify, now_ms, text};
use serde_json::{Map, Value, json};
use std::time::Duration;
use tokio::time::timeout;

const PROMPT_RETRIES: u32 = 17;
const REPORT_TIMEOUT: Duration = Duration::from_secs(2);

pub fn receive(key: u64, thread_id: &str, event: CliEvent) {
    match event {
        CliEvent::Message(message) => {
            let mut state = state();
            if state.running && state.is_current(key) {
                state.handle_message(key, &message);
            }
        }
        CliEvent::Control { id, request } => {
            if let Some(runtime) = state().runtimes.get_mut(&key) {
                runtime.controls.insert(id.clone(), Control::Pending);
                tokio::spawn(tools::control_request(
                    key,
                    thread_id.to_string(),
                    id,
                    request,
                ));
            }
        }
        CliEvent::Cancel(id) => {
            let mut state = state();
            let control = state
                .runtimes
                .get_mut(&key)
                .and_then(|runtime| runtime.controls.get_mut(&id));
            if let Some(control) = control
                && let Control::Asked(callback_id) = std::mem::replace(control, Control::Cancelled)
            {
                wire::cancel(&callback_id);
            }
        }
        CliEvent::Ended(failure) => {
            tokio::spawn(end_stream(key, thread_id.to_string(), failure));
        }
    }
}

async fn with_stderr(key: u64, thread_id: &str, mut failure: Failure) -> Failure {
    let (stderr, result_error) = {
        let state = state();
        let Some(runtime) = state.runtimes.get(&key) else {
            return failure;
        };
        (runtime.cli.stderr_text(), runtime.cli.result_error())
    };
    if result_error.is_some() {
        return failure;
    }
    let message = failure.message_text();
    if stderr.trim().is_empty() {
        return failure;
    }
    let Ok(redacted) = wire::ask(thread_id, json!({ "kind": "redact", "text": stderr })).await
    else {
        return failure;
    };
    if let Ok(Value::String(tail)) = pure(
        "stderrTail",
        json!({ "message": message, "text": redacted }),
    ) {
        failure.message = json!(format!("{message}. stderr: {tail}"));
    }
    failure
}

async fn end_stream(key: u64, thread_id: String, failure: Option<Failure>) {
    let failure = match failure {
        Some(failure) => Some(with_stderr(key, &thread_id, failure).await),
        None => None,
    };
    let mut state = state();
    if !state.running
        || state
            .runtimes
            .get(&key)
            .is_none_or(|runtime| runtime.verifying_drop)
    {
        return;
    }
    match failure {
        Some(failure) => {
            if state.end_failed_query(key, &failure) {
                state.exit(&failure);
            }
        }
        None => {
            let ended = Failure::plain("Claude session stream ended unexpectedly.");
            if state
                .turn_mut(key)
                .is_some_and(|turn| turn.is("stopRequested"))
            {
                state.release_or_close(key);
            } else {
                state.settle_tool_calls(key);
                state.complete_turn(key, "failed", TurnError::Thrown(ended.clone()), true);
            }
            state.exit(&ended);
        }
    }
}

fn is_heartbeat(message: &Value) -> bool {
    text(message, "type") == Some("tool_progress") && flag(message, "heartbeat")
}

impl State {
    pub fn handle_message(&mut self, key: u64, message: &Value) {
        let now = now_ms();
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        runtime.last_output = now;
        if let Some(turn) = runtime.turn.as_mut()
            && !is_heartbeat(message)
        {
            turn.last_activity = now;
            turn.host_calls_stopped_at = None;
        }
        runtime.fields.insert("answered".to_string(), json!(true));
        let plan = helper(
            "messageActionPlan",
            json!({ "message": message, "nowMs": now, "runtime": runtime.plan_input() }),
        );
        let Ok(plan) = plan else {
            wire::warn(logic::UNAVAILABLE, json!({ "threadId": runtime.id }));
            return;
        };
        for action in plan["actions"].as_array().into_iter().flatten() {
            if text(action, "kind") == Some("stop") || !self.is_current(key) {
                return;
            }
            self.apply(key, message, action);
        }
    }

    fn assign(&mut self, key: u64, fields: &Value) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        for (name, value) in fields.as_object().into_iter().flatten() {
            runtime.fields.insert(name.clone(), value.clone());
        }
    }

    fn assign_turn(&mut self, key: u64, fields: &Value) {
        let Some(turn) = self.turn_mut(key) else {
            return;
        };
        for (name, value) in fields.as_object().into_iter().flatten() {
            turn.flags.insert(name.clone(), value.clone());
        }
    }

    pub fn turn_mut(&mut self, key: u64) -> Option<&mut Turn> {
        self.runtimes.get_mut(&key)?.turn.as_mut()
    }

    fn turn_id(&self, key: u64) -> Option<(String, String)> {
        let runtime = self.runtimes.get(&key)?;
        Some((runtime.id.clone(), runtime.turn.as_ref()?.id.clone()))
    }

    fn turn_notice(&self, key: u64, method: &str, fields: Value) {
        let Some((thread_id, turn_id)) = self.turn_id(key) else {
            return;
        };
        let mut params = Map::new();
        params.insert("threadId".to_string(), json!(thread_id));
        params.insert("turnId".to_string(), json!(turn_id));
        params.extend(wire::record(Some(&fields)));
        notify(method, Value::Object(params));
    }

    fn apply(&mut self, key: u64, message: &Value, action: &Value) {
        let empty = Value::Null;
        let field = |name: &str| action.get(name).unwrap_or(&empty);
        let words = |name: &str| text(action, name).unwrap_or_default();
        match words("kind") {
            "runtime" => self.assign(key, field("fields")),
            "turn" => self.assign_turn(key, field("fields")),
            "emit" => notify(words("method"), field("params").clone()),
            "log" => {
                let fields = match field("fields") {
                    Value::Null => json!({}),
                    fields => fields.clone(),
                };
                wire::log(words("level"), words("message"), fields);
            }
            "promptLifecycle" => self.prompt_lifecycle(key, words("uuid"), words("state")),
            "reportFailedMcp" => self.report_failed_servers(key, message),
            "turnProgress" => {
                let mut fields = Map::new();
                fields.insert(
                    "detail".to_string(),
                    localized(words("detailKey"), field("fields").clone()),
                );
                if !field("wait").is_null() {
                    fields.insert("retry".to_string(), field("wait").clone());
                }
                self.turn_notice(key, "openbot/turn-progress", Value::Object(fields));
            }
            "resendTurnContext" => self.turn_context(key, "resend"),
            "noteCompaction" => self.turn_context(key, "compacted"),
            "contextUsage" => {
                self.report_context_usage(key, field("used"), field("window"), &Value::Null);
            }
            "compactionStatus" => {
                self.assign(key, &json!({ "compacting": words("status") == "running" }));
                if let Some(runtime) = self.runtimes.get(&key) {
                    notify(
                        "openbot/context-compaction",
                        json!({ "threadId": runtime.id, "status": words("status") }),
                    );
                }
            }
            "forkContextUsage" => self.read_context_usage(key),
            "deleteUnread" | "clearUnread" | "requestUsageSet" | "requestUsageUpdate"
            | "consumeUsage" | "resetCounter" | "emitUsage" | "cacheTtl" => {
                self.apply_accounting(key, message, action);
            }
            "background"
            | "taskStarted"
            | "taskDelete"
            | "noteEndedTask"
            | "foldTask"
            | "holdSubagentLimit"
            | "foldSubagentMessage"
            | "foldSubagentResult"
            | "wakeTurnId" => {
                self.apply_background(key, message, action);
            }
            _ => self.apply_output(key, message, action),
        }
    }

    fn turn_context(&self, key: u64, action: &str) {
        if let Some(runtime) = self.runtimes.get(&key) {
            turn_context(action, &runtime.id);
        }
    }

    fn apply_accounting(&mut self, key: u64, message: &Value, action: &Value) {
        if text(action, "kind") == Some("emitUsage") {
            let Some(runtime) = self.runtimes.get(&key) else {
                return;
            };
            let mut fields = Map::new();
            fields.insert("counterId".to_string(), json!(runtime.usage_counter_id));
            for (name, usage) in [
                ("modelUsage", message.get("modelUsage")),
                ("turnModelUsage", action.get("turnModelUsage")),
            ] {
                if let Some(usage) = usage {
                    fields.insert(name.to_string(), usage.clone());
                }
            }
            self.turn_notice(key, "openbot/usage", Value::Object(fields));
            return;
        }
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        let id = text(action, "id").unwrap_or_default();
        match text(action, "kind").unwrap_or_default() {
            "deleteUnread" => {
                for message_id in wire::strings(action.get("ids")) {
                    runtime.unread_steers.shift_remove(&message_id);
                }
            }
            "clearUnread" => runtime.unread_steers.clear(),
            "requestUsageSet" => {
                runtime.request_usage.insert(
                    id.to_string(),
                    json!({ "model": action["model"], "usage": action["usage"] }),
                );
            }
            "requestUsageUpdate" => {
                if let Some(Value::Object(usage)) = runtime.request_usage.get_mut(id) {
                    usage.insert("usage".to_string(), action["usage"].clone());
                }
            }
            "consumeUsage" => {
                runtime
                    .fields
                    .insert("resumedUsage".to_string(), json!(false));
                runtime.request_usage.clear();
            }
            "resetCounter" => runtime.usage_counter_id = wire::random_uuid(),
            _ => notify(
                "openbot/claude/cache-ttl",
                json!({ "threadId": runtime.id, "value": action["value"] }),
            ),
        }
    }

    fn apply_background(&mut self, key: u64, message: &Value, action: &Value) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        let task_id = text(action, "taskId").unwrap_or_default();
        let change = match text(action, "kind").unwrap_or_default() {
            "background" => {
                runtime.background_tasks = action["count"].as_i64().unwrap_or_default();
                runtime.background_roster = action["roster"].clone();
                runtime.unreported_tasks = action["unreported"].clone();
                let id = runtime.id.clone();
                let idle = runtime.turn.is_none();
                let transition = text(action, "transition");
                if idle && transition == Some("await") {
                    runtime.awaits_result_turn = true;
                }
                self.report_state(&id);
                if flag(action, "notify") {
                    self.report_background(key, false);
                }
                match transition {
                    Some("hold") if idle => self.disarm(key),
                    Some("await") if idle => self.await_own_turn(key),
                    _ => {}
                }
                return;
            }
            "taskStarted" => {
                let origin = (!flag(action, "owned"))
                    .then(|| text(action, "value").unwrap_or_default().to_string());
                runtime.task_turns.insert(task_id.to_string(), origin);
                return;
            }
            "taskDelete" => {
                runtime.task_turns.shift_remove(task_id);
                return;
            }
            "noteEndedTask" => {
                let origin = text(action, "origin").map(str::to_string);
                self.note_ended_task(key, message, task_id, origin.as_deref());
                return;
            }
            "wakeTurnId" => {
                let seed = format!(
                    "claude-wake-turn\n{}\n{}",
                    text(action, "sessionId").unwrap_or_default(),
                    text(action, "apiMessageId").unwrap_or_default()
                );
                runtime.fields.insert(
                    "nextTurnId".to_string(),
                    json!(logic::derived_turn_id(&seed)),
                );
                return;
            }
            "holdSubagentLimit" => {
                self.hold_subagent_limit(key, message);
                return;
            }
            "foldTask" => runtime.subagents.task(message),
            "foldSubagentMessage" => runtime.subagents.message(
                text(action, "parentId").unwrap_or_default(),
                text(action, "uuid").unwrap_or_default(),
                &action["message"],
            ),
            _ => runtime.subagents.result(
                text(action, "toolCallId").unwrap_or_default(),
                message.get("tool_use_result").unwrap_or(&Value::Null),
                flag(action, "isError"),
                text(action, "text").unwrap_or_default(),
            ),
        };
        self.report_subagents(key, change);
    }

    fn note_ended_task(&mut self, key: u64, message: &Value, task_id: &str, origin: Option<&str>) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        let alias = runtime.subagents.alias(task_id);
        let owner = text(message, "tool_use_id").or(alias.as_deref());
        let report = helper(
            "backgroundReport",
            json!({
                "hasSubagent": runtime.subagents.has(owner),
                "status": text(message, "status").unwrap_or("ended"),
                "summary": text(message, "summary").unwrap_or_default().trim(),
                "outputFile": text(message, "output_file"),
            }),
        )
        .ok()
        .and_then(|report| report.as_str().map(str::to_string))
        .filter(|report| !report.is_empty());
        let Some(turn) = &runtime.turn else {
            runtime.ended_task_turns.push(json!(origin));
            if let (Some(origin), Some(report)) = (origin, report) {
                runtime
                    .ended_task_reports
                    .push(json!({ "origin": origin, "text": report }));
            }
            if let Some(run_id) = text(message, "run_id") {
                let session_id = text(message, "session_id").unwrap_or(&runtime.id);
                let seed = format!("claude-task-turn\n{session_id}\n{task_id}\n{run_id}");
                runtime.fields.insert(
                    "nextTurnId".to_string(),
                    json!(logic::derived_turn_id(&seed)),
                );
            }
            return;
        };
        if turn.unprompted && origin != Some(turn.id.as_str()) {
            let mut fields = Map::new();
            fields.insert("continues".to_string(), json!(origin));
            if let Some(report) = report {
                fields.insert("report".to_string(), json!(report));
            }
            self.turn_notice(key, "openbot/turn-continues", Value::Object(fields));
        }
    }

    fn hold_subagent_limit(&mut self, key: u64, message: &Value) {
        let limit_text = self.setting("usageLimitReached");
        let inner = message.get("message").unwrap_or(&Value::Null);
        let shown = helper("messageText", json!({ "message": inner }))
            .ok()
            .and_then(|shown| shown.as_str().map(str::to_string))
            .unwrap_or_default();
        let refusal = pure("usageLimitRefusal", json!({ "message": message })).unwrap_or_default();
        if logic::is_spent_balance(&shown) || refusal.is_null() && !logic::is_plan_limit(&shown) {
            return;
        }
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        if runtime.turn.as_ref().is_some_and(|turn| !turn.unprompted) {
            return;
        }
        runtime.fields.insert(
            "subagentLimit".to_string(),
            json!({
                "resetsAt": refusal.get("resetsAt").cloned().unwrap_or(Value::Null),
                "text": if shown.is_empty() { limit_text } else { json!(shown) },
            }),
        );
    }

    fn thinking_key(&mut self, key: u64, index: &Value, starts: bool) -> String {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return String::new();
        };
        let block = index.as_i64().unwrap_or(-1);
        if !starts && let Some(known) = runtime.thinking_blocks.get(&block) {
            return known.clone();
        }
        let stream_id = runtime
            .stream_id
            .get_or_insert_with(wire::random_uuid)
            .clone();
        let name = format!("{stream_id}:thinking:{}", runtime.thinking_blocks.len());
        runtime.thinking_blocks.insert(block, name.clone());
        name
    }

    fn apply_output(&mut self, key: u64, message: &Value, action: &Value) {
        let words = |name: &str| text(action, name).unwrap_or_default();
        match words("kind") {
            "stream" => {
                if words("target") == "output" {
                    self.output_turn(key);
                }
                self.update_stream(key, action["update"].clone());
            }
            "streamReset" => {
                if flag(action, "activeMessage") {
                    self.update_stream(key, json!({ "kind": "message" }));
                }
                if let Some(runtime) = self.runtimes.get_mut(&key) {
                    runtime.stream_id = text(action, "id").map(str::to_string);
                    runtime.thinking_blocks.clear();
                }
            }
            "streamThinkingStart" => {
                self.thinking_key(key, &action["index"], true);
                self.update_stream(key, json!({ "kind": "boundary" }));
            }
            "streamThinkingOutput" => {
                self.output_turn(key);
                let block = self.thinking_key(key, &action["index"], false);
                self.update_stream(
                    key,
                    json!({ "kind": "thinking", "key": block, "text": words("text") }),
                );
            }
            "ensureOutputTurn" => self.output_turn(key),
            "assistantToolCalls" => self.open_tool_calls(key, action),
            "foldPlanResult" => {
                if let Some(runtime) = self.runtimes.get(&key) {
                    runtime.plan.fold_result(
                        words("toolCallId"),
                        message.get("tool_use_result").unwrap_or(&Value::Null),
                        words("text"),
                    );
                }
            }
            "toolCallCompleted" => {
                if let Some(turn) = self.turn_mut(key) {
                    turn.tool_calls.shift_remove(words("id"));
                    self.report_tool_call(
                        key,
                        words("id"),
                        words("name"),
                        true,
                        action.get("input").unwrap_or(&Value::Null),
                        (text(action, "failure"), text(action, "output")),
                    );
                }
            }
            "sandboxBlocked" => {
                if let Some(turn) = self.turn_mut(key) {
                    turn.set("sandboxBlockedWarned", json!(true));
                    wire::warn(
                        "The Claude sandbox cannot start the agent's commands.",
                        json!({}),
                    );
                    self.turn_notice(
                        key,
                        "warning",
                        json!({ "message": localized("error.agent.claudeSandboxBlocked", json!({})) }),
                    );
                }
            }
            "fastModeWarning" => {
                let warning = pure("fastModeWarning", json!({ "reason": words("reason") }));
                if let Ok(Value::String(warning)) = warning {
                    self.turn_notice(
                        key,
                        "warning",
                        json!({ "message": localized(&warning, json!({})) }),
                    );
                }
            }
            "resultTurn" => {
                if let Some(turn) = self.turn_mut(key) {
                    for id in wire::strings(action.get("takenIds")) {
                        turn.untaken_steers.shift_remove(&id);
                    }
                    if flag(action, "clearsConversation") {
                        turn.set("clearedConversation", json!(true));
                    }
                }
            }
            "abortSteers" => {
                self.settle_tool_calls(key);
                if let Some(turn) = self.turn_mut(key) {
                    for (_, call) in turn.host_calls.drain() {
                        let _ = call.send(HostCallEnd::Stopped);
                    }
                }
            }
            "settleToolCalls" => self.settle_tool_calls(key),
            "usageLimit" => self.end_limited_turn(key, action),
            "resultStream" => self.update_stream(
                key,
                json!({
                    "kind": "result",
                    "structured": flag(action, "structured"),
                    "text": words("text"),
                }),
            ),
            "completeTurn" => {
                let error = match &action["error"] {
                    Value::Null => TurnError::None,
                    Value::String(message) => TurnError::text(message.clone()),
                    other => TurnError::text(other.to_string()),
                };
                self.complete_turn(key, words("status"), error, false);
            }
            _ => {}
        }
    }

    fn end_limited_turn(&mut self, key: u64, action: &Value) {
        self.turn_notice(
            key,
            "openbot/usageLimit",
            json!({ "resetsAt": action["resetsAt"] }),
        );
        self.update_stream(
            key,
            json!({ "kind": "result", "structured": false, "text": "" }),
        );
        let error = match text(action, "limitText") {
            Some(shown) => TurnError::text(shown),
            None => {
                let fallback = if flag(action, "fallbackTruthy") {
                    text(action, "fallbackText")
                } else {
                    None
                };
                [text(action, "errorsJoined"), fallback]
                    .into_iter()
                    .flatten()
                    .find(|shown| !shown.is_empty())
                    .map_or_else(
                        || TurnError::localized("error.provider.usageLimitReached", json!({})),
                        TurnError::text,
                    )
            }
        };
        self.complete_turn(key, "failed", error, false);
    }

    fn open_tool_calls(&mut self, key: u64, action: &Value) {
        self.output_turn(key);
        if flag(action, "any") {
            if let Some(turn) = self.turn_mut(key) {
                turn.set("ranTools", json!(true));
            }
            self.update_stream(key, json!({ "kind": "flush" }));
        }
        for call in action["toolCalls"].as_array().into_iter().flatten() {
            let id = text(call, "id").unwrap_or_default();
            let given = text(call, "name").unwrap_or_default();
            let input = call.get("input").unwrap_or(&Value::Null);
            let name = tools::bridged_name(given, input, &self.settings);
            let kept = pure("completedToolInput", json!({ "input": input })).unwrap_or_default();
            let Some(turn) = self.turn_mut(key) else {
                return;
            };
            turn.tool_calls.insert(id.to_string(), (name.clone(), kept));
            self.report_tool_call(key, id, &name, false, input, (None, None));
            let Some(runtime) = self.runtimes.get_mut(&key) else {
                return;
            };
            let plan = runtime.plan.fold_call(id, given, input);
            let turn_id = runtime
                .turn
                .as_ref()
                .map(|turn| turn.id.clone())
                .unwrap_or_default();
            let change = runtime.subagents.call(&turn_id, id, given, input);
            match plan {
                Value::String(_) => {
                    self.turn_notice(key, "turn/plan/updated", json!({ "untracked": true }));
                }
                Value::Array(_) => self.turn_notice(
                    key,
                    "turn/plan/updated",
                    json!({ "explanation": Value::Null, "plan": plan }),
                ),
                _ => {}
            }
            self.report_subagents(key, change);
        }
    }

    fn prompt_lifecycle(&mut self, key: u64, uuid: &str, phase: &str) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        let Some(turn) = runtime.turn.as_mut() else {
            return;
        };
        let current = turn
            .prompt
            .as_ref()
            .filter(|prompt| text(&prompt.message, "uuid") == Some(uuid))
            .map(|prompt| (prompt.retries, prompt.requested_id.clone()));
        let Some((retries, requested_id)) = current else {
            return;
        };
        if phase == "started" {
            turn.set("promptStarted", json!(true));
        }
        if phase != "completed" || turn.is("promptStarted") {
            return;
        }
        let requested = requested_id.unwrap_or_else(|| turn.id.clone());
        let fields = json!({ "threadId": runtime.id, "retries": retries });
        if retries >= PROMPT_RETRIES {
            wire::warn("Claude skipped a message with each new id.", fields);
            self.complete_turn(
                key,
                "failed",
                TurnError::localized(
                    "error.provider.acpNoAnswer",
                    json!({ "provider": "claude" }),
                ),
                false,
            );
            return;
        }
        let next = runtime.prompt_uuid(Some(&requested));
        self.take_prompt(key, &next);
        wire::warn(
            "Claude skipped a message that its session holds, so it goes again with a new id.",
            json!({ "threadId": fields["threadId"], "retries": retries + 1 }),
        );
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        let Some(turn) = runtime.turn.as_mut() else {
            return;
        };
        turn.message_ids.insert(next.clone());
        if let Some(prompt) = turn.prompt.as_mut() {
            prompt.message["uuid"] = json!(next);
            prompt.retries += 1;
            runtime.cli.write(&prompt.message);
        }
    }

    pub fn take_prompt(&mut self, key: u64, uuid: &str) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        runtime.take_prompt(uuid);
        if runtime.persists() {
            self.taken_prompts
                .insert(runtime.id.clone(), runtime.prompt_ids.clone());
        }
    }

    fn report_failed_servers(&self, key: u64, message: &Value) {
        let failed = pure(
            "failedMcpServers",
            json!({ "servers": message.get("mcp_servers") }),
        )
        .map(|names| wire::strings(Some(&names)))
        .unwrap_or_default();
        let Some(runtime) = self.runtimes.get(&key) else {
            return;
        };
        if failed.is_empty() {
            return;
        }
        let cli = runtime.cli.clone();
        tokio::spawn(async move {
            let rows = timeout(
                REPORT_TIMEOUT,
                cli.control(json!({ "subtype": "mcp_status" })),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .map(|status| status["mcpServers"].clone())
            .unwrap_or_default();
            for name in failed {
                let error = rows
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|row| text(row, "name") == Some(&name))
                    .and_then(|row| text(row, "error"))
                    .unwrap_or_default();
                notify(
                    "mcpServer/startupStatus/updated",
                    json!({ "name": name, "status": "failed", "error": error }),
                );
            }
        });
    }

    fn report_context_usage(&self, key: u64, used: &Value, window: &Value, categories: &Value) {
        let Some(runtime) = self.runtimes.get(&key) else {
            return;
        };
        if let Ok(params @ Value::Object(_)) = helper(
            "contextUsageParams",
            json!({
                "threadId": runtime.id,
                "used": used,
                "window": window,
                "categories": categories,
            }),
        ) {
            notify("thread/tokenUsage/updated", params);
        }
    }

    fn read_context_usage(&mut self, key: u64) {
        let Some(runtime) = self.runtimes.get_mut(&key) else {
            return;
        };
        runtime.context_request += 1;
        let request = runtime.context_request;
        let cli = runtime.cli.clone();
        tokio::spawn(async move {
            let usage = timeout(
                REPORT_TIMEOUT,
                cli.control(json!({ "subtype": "get_context_usage", "detail": "summary" })),
            )
            .await;
            let Ok(Ok(usage @ Value::Object(_))) = usage else {
                return;
            };
            let Some(categories) = context_categories::read(&usage) else {
                return;
            };
            let state = state();
            if state
                .runtimes
                .get(&key)
                .is_some_and(|runtime| runtime.context_request == request && runtime.turn.is_none())
            {
                state.report_context_usage(
                    key,
                    &usage["totalTokens"],
                    &usage["rawMaxTokens"],
                    &categories,
                );
            }
        });
    }
}
