use crate::activity::{StallAction, Watched, watch};
use crate::engine::{HostCallEnd, Prompt, Runtime, State, Turn, UnreadSteer, state, turn_context};
use crate::files;
use crate::logic::{self, helper, pure};
use crate::process::Cli;
use crate::threads::{forget_turn_drop, wake};
use crate::wire::{self, Failure, flag, now_ms, required, strings, text};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

const STATUS_LIMIT: Duration = Duration::from_secs(2);
const STARTUP_LIMIT: Duration = Duration::from_secs(30);
const STARTUP_CHECK: Duration = Duration::from_millis(500);
const RECONNECT_LIMIT: Duration = Duration::from_secs(10);
const RECONNECT_DELAY: Duration = Duration::from_secs(1);
const LONGEST_RECONNECT_DELAY: Duration = Duration::from_secs(4);
const RECOVERY_LIMIT: Duration = Duration::from_secs(30);
const FIRST_RECOVERY_DELAY: i64 = 60_000;
const LONGEST_RECOVERY_DELAY: i64 = 30 * 60_000;

struct TurnStart<'a>(&'a str);

impl<'a> TurnStart<'a> {
    fn begin(thread_id: &'a str) -> Self {
        state().begin_turn_start(thread_id);
        Self(thread_id)
    }
}

impl Drop for TurnStart<'_> {
    fn drop(&mut self) {
        state().end_turn_start(self.0);
    }
}

fn busy(turn: &Turn) -> Failure {
    if turn.unprompted {
        Failure::plain("").of_kind("turnActive")
    } else {
        Failure::plain("The Claude thread already has an active turn.")
    }
}

fn idle_runtime<'a>(
    state: &'a mut State,
    thread_id: &str,
) -> Result<(u64, &'a mut Runtime), Failure> {
    let key = state.require(thread_id)?;
    let runtime = state
        .runtimes
        .get_mut(&key)
        .ok_or_else(|| Failure::plain(format!("Unknown Claude thread: {thread_id}")))?;
    match &runtime.turn {
        Some(turn) => Err(busy(turn)),
        None => Ok((key, runtime)),
    }
}

async fn status_rows(cli: &Cli) -> Option<Value> {
    let status = timeout(
        STATUS_LIMIT,
        cli.control(json!({ "subtype": "mcp_status" })),
    )
    .await;
    Some(status.ok()?.unwrap_or_default()["mcpServers"].clone())
}

async fn reconnect(cli: &Cli, name: &str) -> Result<(), Failure> {
    cli.control(json!({ "subtype": "mcp_reconnect", "serverName": name }))
        .await
        .map(drop)
}

async fn all<Work: Future<Output = ()> + Send + 'static>(works: Vec<Work>) {
    let running: Vec<_> = works.into_iter().map(tokio::spawn).collect();
    for work in running {
        let _ = work.await;
    }
}

pub async fn connect_servers(key: u64, cli: &Arc<Cli>, names: &[String]) {
    let deadline = Instant::now() + STARTUP_LIMIT;
    let mut delay = RECONNECT_DELAY;
    let mut next_reconnect = Instant::now();
    let mut reconnected = false;
    while state().is_current(key) {
        let rows = status_rows(cli).await;
        if rows.as_ref().is_some_and(|rows| !rows.is_array()) {
            return;
        }
        let startup = rows.and_then(|rows| {
            helper("claudeMcpStartup", json!({ "rows": rows, "names": names })).ok()
        });
        let failed = strings(startup.as_ref().and_then(|startup| startup.get("failed")));
        let pending = startup
            .as_ref()
            .and_then(|startup| startup["pending"].as_i64());
        if pending == Some(0) && failed.is_empty() {
            if reconnected {
                wire::log(
                    "info",
                    "Claude connected its MCP servers again before an unattended run.",
                    json!({}),
                );
            }
            return;
        }
        if Instant::now() >= deadline {
            wire::warn(
                "An unattended Claude run starts without some MCP servers.",
                json!({
                    "failed": startup.as_ref().map(|_| failed.len()),
                    "pending": pending,
                }),
            );
            return;
        }
        if !failed.is_empty() && Instant::now() >= next_reconnect {
            reconnected = true;
            let limit = RECONNECT_LIMIT.min(deadline.saturating_duration_since(Instant::now()));
            all(failed
                .into_iter()
                .map(|name| {
                    let cli = cli.clone();
                    async move {
                        let _ = timeout(limit, reconnect(&cli, &name)).await;
                    }
                })
                .collect())
            .await;
            next_reconnect = Instant::now() + delay;
            delay = LONGEST_RECONNECT_DELAY.min(delay * 2);
        }
        sleep(STARTUP_CHECK.min(deadline.saturating_duration_since(Instant::now()))).await;
    }
}

async fn recover_servers(key: u64, thread_id: String, cli: Arc<Cli>) {
    let status = cli.control(json!({ "subtype": "mcp_status" })).await;
    let names = {
        let mut state = state();
        let Some(recovery) = state
            .runtimes
            .get_mut(&key)
            .and_then(|runtime| runtime.recovery.as_mut())
        else {
            return;
        };
        let plan = status.and_then(|status| {
            logic::helper_document(
                "droppedClaudeMcpServers",
                json!({
                    "rows": status["mcpServers"],
                    "servers": recovery.servers,
                    "retries": recovery.retries,
                    "now": now_ms(),
                    "firstDelay": FIRST_RECOVERY_DELAY,
                    "maxDelay": LONGEST_RECOVERY_DELAY,
                }),
            )
        });
        let Ok(plan) = plan else { return };
        recovery.retries = plan["retries"].as_array().cloned().unwrap_or_default();
        strings(plan.get("names"))
    };
    if names.is_empty() {
        return;
    }
    wire::log(
        "info",
        "Claude connects again to MCP servers that it lost.",
        json!({ "threadId": thread_id, "servers": names }),
    );
    all(names
        .into_iter()
        .map(|name| {
            let cli = cli.clone();
            let thread_id = thread_id.clone();
            async move {
                match reconnect(&cli, &name).await {
                    Ok(()) => {
                        if let Some(recovery) = state()
                            .runtimes
                            .get_mut(&key)
                            .and_then(|runtime| runtime.recovery.as_mut())
                        {
                            recovery
                                .retries
                                .retain(|retry| text(retry, "name") != Some(&name));
                        }
                    }
                    Err(failure) => wire::warn(
                        "Claude could not connect again to an MCP server that it lost.",
                        json!({
                            "threadId": thread_id,
                            "server": name,
                            "error": format!("Error: {}", failure.message_text()),
                        }),
                    ),
                }
            }
        })
        .collect())
    .await;
}

async fn reconnect_dropped(key: u64, thread_id: &str) {
    let cli = {
        let mut state = state();
        let Some(runtime) = state.runtimes.get_mut(&key) else {
            return;
        };
        let Some(recovery) = runtime.recovery.as_mut() else {
            return;
        };
        if recovery.running {
            return;
        }
        if !recovery.primed {
            recovery.primed = true;
            return;
        }
        recovery.running = true;
        runtime.cli.clone()
    };
    let thread_id = thread_id.to_string();
    let recovering = tokio::spawn(async move {
        let _ = timeout(RECOVERY_LIMIT, recover_servers(key, thread_id, cli)).await;
        if let Some(recovery) = state()
            .runtimes
            .get_mut(&key)
            .and_then(|runtime| runtime.recovery.as_mut())
        {
            recovery.running = false;
        }
    });
    let _ = timeout(STATUS_LIMIT, recovering).await;
}

async fn apply_settings(cli: &Cli, settings: Value) -> Result<(), Failure> {
    cli.control(json!({ "subtype": "apply_flag_settings", "settings": settings }))
        .await
        .map(drop)
}

struct Selection {
    model: Option<String>,
    effort: Option<String>,
    fast: Option<bool>,
}

async fn apply_selection(key: u64, cli: &Cli, asked: Selection) -> Result<(), Failure> {
    let with_config = |change: &dyn Fn(&mut Runtime)| {
        if let Some(runtime) = state().runtimes.get_mut(&key) {
            change(runtime);
        }
    };
    let new_model = {
        let state = state();
        let current = state
            .runtimes
            .get(&key)
            .and_then(|runtime| text(&runtime.config, "model"));
        asked
            .model
            .filter(|model| !model.is_empty() && Some(model.as_str()) != current)
            .map(|model| (state.sdk_model(&model), model))
    };
    let model_changes = new_model.is_some();
    if let Some((sdk_model, model)) = new_model {
        cli.control(json!({ "subtype": "set_model", "model": sdk_model }))
            .await
            .map_err(|failure| failure.of_kind("model"))?;
        with_config(&|runtime| runtime.config["model"] = json!(model));
    }
    let asked_effort = asked.effort;
    let (effort, applied) = {
        let state = state();
        let Some(runtime) = state.runtimes.get(&key) else {
            return Ok(());
        };
        let wanted = asked_effort
            .as_deref()
            .or_else(|| text(&runtime.config, "effort"));
        (
            state.turn_effort(text(&runtime.config, "model"), wanted),
            runtime.applied_effort.clone(),
        )
    };
    let changes = match &effort {
        None => applied.is_some(),
        Some(_) => model_changes || effort != applied,
    };
    if changes {
        apply_settings(cli, json!({ "effortLevel": effort })).await?;
        with_config(&|runtime| runtime.applied_effort.clone_from(&effort));
    }
    if let Some(effort) = asked_effort.filter(|effort| !effort.is_empty()) {
        with_config(&|runtime| runtime.config["effort"] = json!(effort));
    }
    let Some(fast) = asked.fast else {
        return Ok(());
    };
    let current = state()
        .runtimes
        .get(&key)
        .and_then(|runtime| runtime.applied_fast_mode);
    if current != Some(fast) {
        apply_settings(cli, json!({ "fastMode": fast })).await?;
        with_config(&|runtime| runtime.applied_fast_mode = Some(fast));
    }
    Ok(())
}

fn push_prompt(key: u64, turn_id: &str, requested_id: Option<String>, message: Value) {
    let mut state = state();
    state.take_prompt(key, turn_id);
    let Some(runtime) = state.runtimes.get_mut(&key) else {
        return;
    };
    runtime.cli.write(&message);
    if let Some(turn) = runtime.turn.as_mut() {
        turn.message_ids.insert(turn_id.to_string());
        turn.prompt = Some(Prompt {
            requested_id,
            message,
            retries: 0,
        });
    }
}

fn started(turn_id: &str) -> Value {
    json!({ "turn": { "id": turn_id, "status": "inProgress" } })
}

async fn open_turn(thread_id: &str, params: &Value) -> Result<Value, Failure> {
    state().lost.remove(thread_id);
    wake(thread_id).await?;
    let asked = pure("openTurnInput", json!({ "params": params }))?;
    let (key, cli, profile) = {
        let mut state = state();
        let (key, runtime) = idle_runtime(&mut state, thread_id)?;
        runtime.context_request += 1;
        if let Some(areas) = asked.get("writeAreas").filter(|areas| areas.is_array()) {
            runtime.config["writeAreas"] = areas.clone();
        }
        (
            key,
            runtime.cli.clone(),
            flag(&runtime.config, "profileGeneration"),
        )
    };
    let owned = |name: &str| text(&asked, name).map(str::to_string);
    apply_selection(
        key,
        &cli,
        Selection {
            model: owned("requestedModel"),
            effort: owned("requestedEffort"),
            fast: params
                .get("serviceTier")
                .map(|tier| tier.as_str() == Some("fast")),
        },
    )
    .await?;
    reconnect_dropped(key, thread_id).await;
    let requested_id = owned("clientTurnId").or_else(|| owned("clientId"));
    let shown = text(&asked, "text").unwrap_or_default();
    let images = if profile {
        files::read_images(params)?
    } else {
        Vec::new()
    };
    idle_runtime(&mut state(), thread_id)?;
    let context = wire::ask(
        thread_id,
        json!({ "kind": "turnContext", "params": params, "command": shown.starts_with('/') }),
    )
    .await?;
    let turn_id = {
        let mut state = state();
        let opened = idle_runtime(&mut state, thread_id)
            .map(|(key, runtime)| (key, runtime.prompt_uuid(requested_id.as_deref())));
        let (key, turn_id) = opened.inspect_err(|_| turn_context("resend", thread_id))?;
        state.begin_turn(key, &turn_id, false);
        turn_id
    };
    let message = pure(
        "openTurnMessage",
        json!({
            "threadId": thread_id,
            "turnId": turn_id,
            "text": shown,
            "context": context,
            "images": images,
        }),
    )?;
    push_prompt(key, &turn_id, requested_id, message);
    forget_turn_drop(thread_id);
    Ok(started(&turn_id))
}

pub async fn start(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let _starting = TurnStart::begin(thread_id);
    open_turn(thread_id, params).await.map_err(|failure| {
        if logic::reports_missing_session(&failure.message_text()) {
            state().missing.insert(thread_id.to_string());
            Failure::thread("missingSession", thread_id)
        } else {
            failure
        }
    })
}

fn user_message(thread_id: &str, uuid: &str, content: &str) -> Value {
    json!({
        "type": "user",
        "message": { "role": "user", "content": content },
        "parent_tool_use_id": null,
        "uuid": uuid,
        "session_id": thread_id,
    })
}

pub async fn compact(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let _starting = TurnStart::begin(thread_id);
    wake(thread_id).await?;
    let turn_id = wire::random_uuid();
    {
        let mut state = state();
        let (key, runtime) = idle_runtime(&mut state, thread_id)?;
        runtime.context_request += 1;
        state.begin_turn(key, &turn_id, false);
        state.take_prompt(key, &turn_id);
        if let Some(turn) = state.turn_mut(key) {
            turn.message_ids.insert(turn_id.clone());
        }
        if let Some(runtime) = state.runtimes.get(&key) {
            runtime
                .cli
                .write(&user_message(thread_id, &turn_id, "/compact"));
        }
    }
    forget_turn_drop(thread_id);
    Ok(json!({}))
}

async fn open_lost_turn(thread_id: &str, work: &Value) -> Result<(), Failure> {
    wake(thread_id).await?;
    let lines: Vec<Value> = work["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|task| {
            helper(
                "backgroundLine",
                json!({
                    "taskType": task["type"],
                    "description": task.get("description"),
                    "taskId": task["id"],
                }),
            )
            .ok()
        })
        .collect();
    let turn_id = wire::random_uuid();
    let (key, note) = {
        let mut state = state();
        let Ok((key, runtime)) = idle_runtime(&mut state, thread_id) else {
            return Ok(());
        };
        runtime
            .ended_task_turns
            .extend(work["origins"].as_array().into_iter().flatten().cloned());
        let note = helper(
            "lostBackgroundWorkNote",
            json!({
                "lines": lines,
                "tag": state.setting("lostWorkTag"),
                "languageLine": state.setting("languageLine"),
            }),
        )?;
        state.begin_turn(key, &turn_id, true);
        (key, note)
    };
    let message = user_message(thread_id, &turn_id, note.as_str().unwrap_or_default());
    push_prompt(key, &turn_id, None, message);
    forget_turn_drop(thread_id);
    Ok(())
}

pub async fn wake_after_lost_work(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let work = {
        let mut state = state();
        let lost = state.lost.remove(thread_id);
        match lost {
            Some((_, work)) if state.is_released(thread_id) => work,
            _ => return Ok(Value::Null),
        }
    };
    let _starting = TurnStart::begin(thread_id);
    open_lost_turn(thread_id, &work).await?;
    Ok(Value::Null)
}

pub fn steer(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let expected = required(params, "expectedTurnId")?;
    let mut state = state();
    let active = state.key_of(thread_id).filter(|key| {
        state
            .runtimes
            .get(key)
            .and_then(|runtime| runtime.turn.as_ref())
            .is_some_and(|turn| turn.id == expected)
    });
    let Some(key) = active else {
        return Err(Failure::localized(
            "failed",
            "error.backend.steerTurnChanged",
            json!({}),
        ));
    };
    let delivery_id = text(params, "clientUserMessageId");
    let message_id = state
        .runtimes
        .get(&key)
        .map(|runtime| runtime.prompt_uuid(delivery_id))
        .unwrap_or_default();
    state.take_prompt(key, &message_id);
    let Some(runtime) = state.runtimes.get_mut(&key) else {
        return Err(Failure::plain(format!(
            "Unknown Claude thread: {thread_id}"
        )));
    };
    if let Some(delivery_id) = delivery_id.filter(|id| !id.is_empty()) {
        runtime.unread_steers.insert(
            message_id.clone(),
            UnreadSteer {
                delivery_id: delivery_id.to_string(),
                turn_id: expected.to_string(),
            },
        );
    }
    if let Some(turn) = runtime.turn.as_mut() {
        turn.message_ids.insert(message_id.clone());
        let steer = helper(
            "steerTurnMessage",
            json!({
                "params": params,
                "threadId": thread_id,
                "messageId": message_id,
                "toolCallsCount": turn.tool_calls.len(),
                "personRequests": turn.person_requests,
            }),
        )?;
        if flag(&steer, "stopsRunningTools") {
            turn.untaken_steers.insert(message_id);
        }
        runtime.cli.write(&steer["message"]);
    }
    Ok(json!({ "turnId": expected }))
}

async fn close_if_stop_ignored(key: u64, thread_id: String, turn_id: String) {
    let limit = state().timing.ignored_stop;
    sleep(Duration::from_millis(
        u64::try_from(limit).unwrap_or_default(),
    ))
    .await;
    let mut state = state();
    if state.turn_mut(key).is_none_or(|turn| turn.id != turn_id) {
        return;
    }
    wire::warn(
        "Closed a Claude query that did not end its turn after a stop.",
        json!({ "threadId": thread_id, "waitedMs": limit }),
    );
    state.release_or_close(key);
}

pub async fn interrupt(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let turn_id = text(params, "turnId");
    let idle = if turn_id.is_some() {
        json!({ "turnActive": false })
    } else {
        json!({})
    };
    let (key, cli, stops_turn) = {
        let mut state = state();
        if state.is_released(thread_id) {
            return Ok(idle);
        }
        let key = state.require(thread_id)?;
        let stopping = state
            .turn_mut(key)
            .filter(|turn| Some(turn.id.as_str()) == turn_id);
        let stops_turn = stopping.is_some();
        if let Some(turn) = stopping {
            turn.set("stopRequested", json!(true));
            tokio::spawn(close_if_stop_ignored(
                key,
                thread_id.to_string(),
                turn.id.clone(),
            ));
        }
        let Some(runtime) = state.runtimes.get(&key) else {
            return Ok(idle);
        };
        (key, runtime.cli.clone(), stops_turn)
    };
    if let Err(failure) = cli.control(json!({ "subtype": "interrupt" })).await {
        let still_active = state()
            .turn_mut(key)
            .is_some_and(|turn| Some(turn.id.as_str()) == turn_id);
        let ended = if stops_turn {
            !still_active
        } else {
            turn_id.is_some()
        };
        if !ended {
            return Err(failure);
        }
    }
    Ok(if stops_turn { json!({}) } else { idle })
}

fn check_stall(key: u64, thread_id: &str, turn_id: &str, before: i64, waits: bool) -> bool {
    let mut state = state();
    let timing = state.timing;
    let Some(runtime) = state.runtimes.get_mut(&key) else {
        return true;
    };
    let compacting = runtime.is("compacting");
    let Some(turn) = runtime.turn.as_mut().filter(|turn| turn.id == turn_id) else {
        return false;
    };
    let check = watch(
        &Watched {
            before,
            now: now_ms(),
            last_activity: turn.last_activity,
            stopped_at: turn.host_calls_stopped_at,
            waiting: waits || turn.person_requests > 0,
            stopping: turn.is("stopRequested"),
            compacting,
            tools: turn.tool_calls.len(),
            host_calls: turn.host_calls.len(),
        },
        &timing,
    );
    turn.last_activity = check.last_activity;
    let mut fields = Map::new();
    fields.insert("threadId".to_string(), json!(thread_id));
    fields.insert(
        "silentForMinutes".to_string(),
        json!(check.silent_for_minutes),
    );
    fields.insert("openHostRequests".to_string(), json!(turn.host_requests));
    match check.action {
        StallAction::Wait => false,
        StallAction::StopHostCalls => {
            turn.host_calls_stopped_at = Some(now_ms());
            for (_, call) in turn.host_calls.drain() {
                let _ = call.send(HostCallEnd::Stalled);
            }
            wire::warn(
                "Stopped OpenBot tool calls that sent nothing past the stall limit.",
                Value::Object(fields),
            );
            false
        }
        StallAction::Close => {
            turn.set("stalled", json!(true));
            for (_, call) in turn.host_calls.drain() {
                let _ = call.send(HostCallEnd::Stopped);
            }
            fields.insert("openToolCalls".to_string(), json!(turn.tool_calls.len()));
            fields.insert(
                "stoppedHostCalls".to_string(),
                json!(turn.host_calls_stopped_at.is_some()),
            );
            wire::warn(
                "Closed a Claude query that sent nothing past the stall limit.",
                Value::Object(fields),
            );
            state.release_or_close(key);
            true
        }
    }
}

pub async fn watch_stall(key: u64, thread_id: String) {
    let interval =
        Duration::from_millis(u64::try_from(state().timing.stall_check).unwrap_or_default());
    while state().is_current(key) {
        let before = now_ms();
        sleep(interval).await;
        let waiting = state()
            .turn_mut(key)
            .map(|turn| (turn.id.clone(), turn.person_requests > 0));
        let Some((turn_id, person)) = waiting else {
            continue;
        };
        let waits = person
            || wire::ask(
                &thread_id,
                json!({ "kind": "waitsForPerson", "turnId": turn_id }),
            )
            .await
            .is_ok_and(|waits| waits == Value::Bool(true));
        if check_stall(key, &thread_id, &turn_id, before, waits) {
            return;
        }
    }
}
