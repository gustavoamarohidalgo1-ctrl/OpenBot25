use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn get_bool(request: &Value, key: &str) -> bool {
    request.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn get_str<'a>(request: &'a Value, key: &str) -> Option<&'a str> {
    request.get(key).and_then(Value::as_str)
}

fn get_number(request: &Value, key: &str) -> Option<f64> {
    request.get(key).and_then(Value::as_f64)
}

fn nullable_str(request: &Value, key: &str) -> Result<Option<String>, String> {
    match request.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

fn lane_key(agent: &str, task: Option<&str>) -> String {
    match task {
        Some(task) => format!("{agent}\u{0}{task}"),
        None => agent.to_owned(),
    }
}

fn split_lane(key: &str) -> (&str, Option<&str>) {
    key.split_once('\0')
        .map_or((key, None), |(agent, task)| (agent, Some(task)))
}

const MESSAGING: &str = "\u{1}messaging";
const CHANNEL_PREFIX: &str = "\u{1}channel:";

fn lane_profile(request: &Value) -> Result<Value, String> {
    let (agent, task) = match get_str(request, "key") {
        Some(key) => split_lane(key),
        None => {
            let id = get_str(request, "agentId").ok_or_else(invalid)?;
            let task = match request.get("taskId") {
                Some(Value::Null) => None,
                Some(Value::String(id)) => Some(id.as_str()),
                _ => return Err(invalid()),
            };
            (id, task)
        }
    };
    let channel = task.and_then(|id| id.strip_prefix(CHANNEL_PREFIX));
    let messaging = task == Some(MESSAGING);
    Ok(serde_json::json!({
        "agentId": agent,
        "taskId": task,
        "key": lane_key(agent, task),
        "messaging": messaging,
        "channelId": channel,
        "ownTaskId": task.filter(|_| !messaging && channel.is_none())
    }))
}

fn runs_in_own_session(request: &Value) -> bool {
    get_str(request, "sender") == Some("routine")
        && if request["deliveryTaskId"].is_null() {
            !get_bool(request, "channelDelivery") && !get_bool(request, "messagingDelivery")
        } else {
            get_bool(request, "routineThread")
        }
}

fn delivery_plan(request: &Value) -> Result<Value, String> {
    let mut lane = lane_profile(request)?;
    let sender = get_str(request, "sender").ok_or_else(invalid)?;
    let continuation = get_bool(request, "continuation");
    let channel = get_bool(request, "channelDelivery");
    let messaging = get_bool(request, "messagingDelivery");
    let own_session = runs_in_own_session(request);
    let bundle = !continuation && !channel && !own_session;
    lane["ownSession"] = Value::Bool(own_session);
    lane["includeReplies"] = Value::Bool(bundle && sender == "agent");
    lane["includeUsers"] = Value::Bool(bundle && !messaging);
    lane["startWithLater"] = Value::Bool(continuation || sender == "user");
    lane["holdRefresh"] = Value::Bool(!lane["taskId"].is_null() && lane["messaging"] == false);
    lane["needsExecution"] =
        Value::Bool(channel || messaging || !request["deliveryTaskId"].is_null());
    lane["canWake"] = Value::Bool(bundle && !messaging && request["deliveryTaskId"].is_null());
    Ok(serde_json::json!({"value": lane}))
}

fn owned_keys(request: &Value) -> Result<Value, String> {
    let agent = get_str(request, "agentId").ok_or_else(invalid)?;
    let mut owned = Vec::new();
    for item in array(request, "keys")? {
        let key = item.as_str().ok_or_else(invalid)?;
        if split_lane(key).0 == agent {
            owned.push(key);
        }
    }
    Ok(serde_json::json!({"value": owned}))
}

fn lane_keys(request: &Value) -> Result<Value, String> {
    let messaging = get_str(request, "messagingLane").ok_or_else(invalid)?;
    let mut keys = Vec::new();
    for entry in array(request, "agents")? {
        let agent = get_str(entry, "agentId").ok_or_else(invalid)?;
        keys.push(Value::String(lane_key(agent, None)));
        keys.push(Value::String(lane_key(agent, Some(messaging))));
        for task in array(entry, "tasks")?.iter().chain(array(entry, "channels")?) {
            keys.push(Value::String(lane_key(
                agent,
                Some(task.as_str().ok_or_else(invalid)?),
            )));
        }
    }
    Ok(serde_json::json!({"value": keys}))
}

fn lane_owners(request: &Value) -> Result<Value, String> {
    let mut owners = Vec::new();
    let mut seen = HashSet::new();
    for item in array(request, "keys")? {
        let key = item.as_str().ok_or_else(invalid)?;
        let (agent, _) = split_lane(key);
        if seen.insert(agent) {
            owners.push(Value::String(agent.to_string()));
        }
    }
    Ok(serde_json::json!({"value": owners}))
}

fn capacity(request: &Value) -> Result<f64, String> {
    let limit = get_number(request, "taskLimit").ok_or_else(invalid)?;
    Ok((limit - array(request, "busyTasks")?.len() as f64).max(1.0))
}

fn lane_hold(mut request: Value) -> Result<Value, String> {
    let task = request.get("taskId").ok_or_else(invalid)?.clone();
    let task_text = task.as_str();
    if !request.as_object().is_some_and(|record| record.contains_key("ownTaskPresent")) {
        let own_task = task_text.is_some_and(|text| {
            text != MESSAGING && !text.starts_with(CHANNEL_PREFIX)
        });
        request["ownTaskPresent"] = Value::Bool(own_task);
    }
    if !request.as_object().is_some_and(|record| record.contains_key("channelIdPresent")) {
        let channel = task_text.is_some_and(|text| text.starts_with(CHANNEL_PREFIX));
        request["channelIdPresent"] = Value::Bool(channel);
    }
    let channels = array(&request, "busyChannels")?;
    let others = |lanes: &[Value]| lanes.iter().filter(|lane| **lane != task).count();
    let other_tasks = others(array(&request, "busyTasks")?);
    let other_channels = others(channels);
    let other_chat_list = array(&request, "busyChats")?;
    let other_work = other_tasks > 0 || other_channels > 0 || others(other_chat_list) > 0;
    let extra = channels.len().saturating_sub(1);
    let available = capacity(&request)?;
    request["runningTasks"] = Value::from(other_tasks);
    request["runningChannelTurns"] = Value::from(other_channels);
    request["channelTurnLimit"] = Value::from(available);
    request["extraChannelTurns"] = Value::from(extra);
    request["oneTurn"] = Value::Bool(other_work && get_bool(&request, "oneTurn"));
    request["agentClientChanging"] =
        Value::Bool(other_work && get_bool(&request, "agentClientChanging"));
    if request.get("entries").is_some() {
        request["compaction"] = Value::Bool(compaction_holds(&request)?);
    }
    ds_op_held_by(&request)
}

fn ds_op_held_by(request: &Value) -> Result<Value, String> {
    let flag = |key: &str| get_bool(request, key);
    let number_of = |key: &str| get_number(request, key).unwrap_or(0.0);
    let reason: Option<&str> = if flag("deleting") {
        Some("deleting")
    } else if flag("settingsHold") {
        Some("session-settings")
    } else if flag("laneTurnActive") {
        Some("active-turn")
    } else if flag("providerTurnHold") {
        Some("provider-turn")
    } else if flag("oneTurn") {
        Some("one-turn")
    } else if flag("channelIdPresent")
        && number_of("runningChannelTurns") >= number_of("channelTurnLimit")
    {
        Some("channel-turn")
    } else if flag("ownTaskClosed") {
        Some("task-closed")
    } else if flag("ownTaskPresent")
        && number_of("runningTasks") + number_of("extraChannelTurns") >= number_of("taskLimit")
    {
        Some("task-limit")
    } else if flag("agentClientChanging") {
        Some("agent-client-changing")
    } else if flag("providerStart") {
        Some("provider-start")
    } else if flag("signIn") {
        Some("sign-in")
    } else if flag("channelHold") {
        Some("channel")
    } else if flag("profileSave") {
        Some("profile-save")
    } else if flag("duplication") {
        Some("duplication")
    } else if flag("compaction") {
        Some("compaction")
    } else if flag("routine") {
        Some("routine")
    } else if flag("usageLimitBlocked") || flag("usageLimitPasses") {
        Some("usage-limit")
    } else if flag("pendingRuntime") {
        Some("pending-runtime")
    } else {
        None
    };
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        reason
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn ds_op_report_hold_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let proceed = !flag("alreadyReported") && flag("hasNextQueued");
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    out.insert(
        "emitQueue".to_string(),
        Value::Bool(proceed && flag("isEndpointReload")),
    );
    out.insert(
        "signInWait".to_string(),
        Value::Bool(proceed && flag("providerPresent")),
    );
    out.insert(
        "announceUsage".to_string(),
        Value::Bool(proceed && flag("isUsageLimit")),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ds_op_task_report_waiting(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut sender_ids: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    if flag("guardsPass") && !flag("busy")
        && let Some(requests) = record.get("requests").and_then(Value::as_array)
    {
        for entry in requests {
            let flag_of = |key: &str| entry.get(key) == Some(&Value::Bool(true));
            if flag_of("hasReply") || flag_of("heldByTask") {
                continue;
            }
            if let Some(ids) = entry.get("senderIds").and_then(Value::as_array) {
                for id in ids.iter().filter_map(Value::as_str) {
                    if seen.insert(id.to_string()) {
                        sender_ids.push(Value::String(id.to_string()));
                    }
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("senderIds".to_string(), Value::Array(sender_ids));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ds_op_start_failure_plan(request: &Value) -> Result<Value, String> {
    let recipient_present = get_bool(request, "recipientPresent");
    let provider_stopped = get_bool(request, "providerStopped");
    let settings_conflict = get_bool(request, "settingsConflict");
    let resume_timeout = get_bool(request, "resumeTimeout");
    let turn_active = get_bool(request, "turnActive");
    let resume_timed_out = get_bool(request, "resumeTimedOut");
    let sign_in_wait = get_bool(request, "signInWait");
    let drain_calls_same = get_bool(request, "drainCallsSame");
    let provider_session_busy = get_bool(request, "providerSessionBusy");
    let model_limited = get_bool(request, "modelLimited");
    let model_not_offered = get_bool(request, "modelNotOffered");
    let may_fail_over = get_bool(request, "mayFailOver");
    let channel_delivery = get_bool(request, "channelDelivery");
    let messaging_delivery = get_bool(request, "messagingDelivery");
    let provider_start_failed = get_bool(request, "providerStartFailed");
    let session_start_timed_out = get_bool(request, "sessionStartTimedOut");
    let batch_length = get_number(request, "batchLength").unwrap_or(0.0);
    let turn_start_timed_out = get_bool(request, "turnStartTimedOut");
    let action = if turn_active || resume_timed_out || sign_in_wait {
        "wait-turn"
    } else if (model_not_offered || model_limited)
        && !channel_delivery
        && !messaging_delivery
        && may_fail_over
    {
        "model-failover"
    } else if (provider_start_failed || session_start_timed_out)
        && recipient_present
        && batch_length == 1.0
    {
        "routine-check"
    } else if turn_start_timed_out {
        "turn-start-timeout"
    } else {
        "failure"
    };
    let tail = if turn_start_timed_out {
        "turn-start-timeout"
    } else {
        "failure"
    };
    let wait_message = if resume_timed_out {
        Some(if provider_stopped {
            "The provider stopped before the turn was sent. Its messages try again."
        } else if settings_conflict {
            "The provider changed the session while its settings were set. Its messages try again."
        } else {
            "A session did not open in time. Its messages try again."
        })
    } else {
        None
    };
    let model_message = if action == "model-failover" {
        if model_limited {
            "The provider refused the agent's model at a limit. The agent moves to its backup model."
        } else {
            "A session does not offer the agent's model. The agent moves to its backup model."
        }
    } else {
        ""
    };
    let routine_message = if session_start_timed_out {
        "A routine run waits for its provider to open a session."
    } else {
        "A routine run waits for its provider to start."
    };
    let stopped_key = if provider_stopped {
        Some("error.provider.stoppedBeforeStart")
    } else if session_start_timed_out {
        Some("error.provider.sessionStartTimedOut")
    } else if resume_timeout {
        Some("error.provider.sessionResumeTimedOut")
    } else {
        None
    };
    let value = serde_json::json!({
        "action": action,
        "tail": tail,
        "holdProviderTurn": (turn_active || resume_timed_out) && drain_calls_same,
        "resumeTimedOut": resume_timed_out,
        "waitMessage": wait_message,
        "modelMessage": model_message,
        "routineMessage": routine_message,
        "retryBusy": provider_session_busy || resume_timed_out,
        "modelLimited": model_limited,
        "stoppedKey": stopped_key
    });
    Ok(serde_json::json!({ "value": value }))
}

fn ds_op_resume_retry(request: &Value) -> Result<Value, String> {
    let tries = get_number(request, "tries").ok_or_else(invalid)?;
    let waiting = get_bool(request, "waiting");
    let lane_count = get_number(request, "laneCount").ok_or_else(invalid)?;
    if tries >= 3.0 {
        let delete_entry = lane_count <= 1.0 && !waiting;
        Ok(serde_json::json!({
            "value": {
                "retry": false,
                "nextTries": tries,
                "deleteEntry": delete_entry
            }
        }))
    } else {
        Ok(serde_json::json!({
            "value": {
                "retry": true,
                "nextTries": tries + 1.0,
                "deleteEntry": false
            }
        }))
    }
}

fn ds_op_busy_retry(request: &Value) -> Result<Value, String> {
    let waiting = get_bool(request, "waiting");
    let refusals = get_number(request, "refusals").ok_or_else(invalid)?;
    if waiting {
        return Ok(serde_json::json!({
            "value": {
                "skip": true,
                "refusals": refusals,
                "delay": 0.0
            }
        }));
    }
    let next_refusals = refusals + 1.0;
    let delay = (15_000.0 * 2f64.powi((next_refusals - 1.0) as i32)).min(120_000.0);
    Ok(serde_json::json!({
        "value": {
            "skip": false,
            "refusals": next_refusals,
            "delay": delay
        }
    }))
}

fn ds_op_start_reason(request: &Value) -> Result<Value, String> {
    let recipient_present = get_bool(request, "recipientPresent");
    let error_is_error = get_bool(request, "errorIsError");
    let status_text = get_bool(request, "statusText");
    let missing_key_match = get_bool(request, "missingKeyMatch");
    let sign_in_text = get_bool(request, "signInText");
    let fixed_source_text = get_bool(request, "fixedSourceText");
    let auth_class = get_bool(request, "authClass");
    let kind = if !recipient_present || !error_is_error {
        "none"
    } else if (status_text && missing_key_match) || (sign_in_text && fixed_source_text) {
        "raw"
    } else if sign_in_text || auth_class {
        "sign-in"
    } else {
        "none"
    };
    Ok(serde_json::json!({"value": {"kind": kind}}))
}

fn ds_op_report_hold_plan(request: &Value) -> Result<Value, String> {
    let flag = |key: &str| get_bool(request, key);
    let proceed = !flag("alreadyReported") && flag("hasNextQueued");
    let task_id = nullable_str(request, "taskId")?;
    let channel_id = nullable_str(request, "channelId")?;
    let working_present = flag("workingPresent");
    let thread_id = nullable_str(request, "threadId")?;
    let turn_id = nullable_str(request, "turnId")?;
    let agent_id = get_str(request, "agentId").ok_or_else(invalid)?;
    let reason = get_str(request, "reason").ok_or_else(invalid)?;
    let provider = nullable_str(request, "provider")?;
    let mut log = Map::new();
    log.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    if let Some(task) = task_id.as_deref() {
        if task == "\u{1}messaging" {
            log.insert("lane".to_string(), Value::String("messaging".to_string()));
        } else if let Some(channel) = channel_id.as_deref() {
            log.insert("channelId".to_string(), Value::String(channel.to_string()));
        } else {
            log.insert("taskId".to_string(), Value::String(task.to_string()));
        }
    }
    log.insert("reason".to_string(), Value::String(reason.to_string()));
    if let Some(provider_name) = provider {
        log.insert("provider".to_string(), Value::String(provider_name));
    }
    if working_present {
        log.insert(
            "threadId".to_string(),
            thread_id.map_or(Value::Null, Value::String),
        );
        log.insert(
            "turnId".to_string(),
            turn_id.map_or(Value::Null, Value::String),
        );
    }
    let log_json = serde_json::to_string(&Value::Object(log)).map_err(|_| invalid())?;
    let value = serde_json::json!({
        "proceed": proceed,
        "emitQueue": proceed && flag("isEndpointReload"),
        "signInWait": proceed && flag("providerPresent"),
        "announceUsage": proceed && flag("isUsageLimit"),
        "logJson": log_json
    });
    Ok(serde_json::json!({ "value": value }))
}

fn ds_op_hold_plan(request: &Value) -> Result<Value, String> {
    let hold = nullable_str(request, "hold")?;
    let follow = get_bool(request, "followUsageLimit");
    let hold_text = hold.as_deref();
    let value = serde_json::json!({
        "blocked": hold.is_some(),
        "report": hold.is_some(),
        "settleStale": hold_text == Some("active-turn"),
        "settleTaskTurns": hold_text == Some("pending-runtime"),
        "recoverIdle": hold_text == Some("machine"),
        "followPending": follow && hold_text == Some("sign-in"),
        "followUsage": follow && (hold.is_none() || hold_text == Some("usage-limit"))
    });
    Ok(serde_json::json!({ "value": value }))
}

fn ds_op_failure_limit(request: &Value) -> Result<Value, String> {
    let plan_limit = get_bool(request, "planLimit");
    let channel_delivery = get_bool(request, "channelDelivery");
    let action = if !plan_limit {
        "normal"
    } else if channel_delivery {
        "channel"
    } else {
        "restore"
    };
    Ok(serde_json::json!({ "value": action }))
}

fn ds_op_first_start_plan(request: &Value) -> Result<Value, String> {
    let routine_thread = get_bool(request, "routineThreadPresent");
    let compaction_refusal = get_bool(request, "compactionRefusal");
    let missing_session = get_bool(request, "missingSession");
    let action = if !routine_thread && compaction_refusal {
        "compaction"
    } else if routine_thread || !missing_session {
        "throw"
    } else {
        "recover"
    };
    Ok(serde_json::json!({ "value": action }))
}

fn stalled_starts(request: &Value) -> Result<Value, String> {
    let mut unstarted = Vec::new();
    let mut forget = Vec::new();
    for item in array(request, "deliveries")? {
        if !get_bool(item, "sameAttempt") {
            continue;
        }
        let id = get_str(item, "id").ok_or_else(invalid)?;
        if get_str(item, "status") == Some("starting")
            && get_str(item, "turnId").is_none_or(str::is_empty)
            && !get_bool(item, "unconfirmed")
        {
            unstarted.push(id);
        } else {
            forget.push(id);
        }
    }
    Ok(serde_json::json!({"value": {"unstarted": unstarted, "forget": forget}}))
}

fn ds_op_stalled_start_wait(request: &Value) -> Result<Value, String> {
    let started_at = get_number(request, "startedAt").ok_or_else(invalid)?;
    let now = get_number(request, "now").ok_or_else(invalid)?;
    Ok(serde_json::json!({ "value": (started_at + 300_000.0 - now).max(0.0) }))
}

fn ds_op_stalled_start_decision(request: &Value) -> Result<Value, String> {
    let stopping = get_bool(request, "stopping");
    let stalled_count = get_number(request, "stalledCount").ok_or_else(invalid)?;
    let confirmed_present = get_bool(request, "confirmedTurnIdPresent");
    let confirmed_runs = get_bool(request, "confirmedTurnRuns");
    let start_may_confirm = get_bool(request, "startMayStillConfirm");
    let action = if stopping {
        "stop"
    } else if stalled_count <= 0.0 {
        "break"
    } else if !confirmed_runs && !start_may_confirm {
        if confirmed_present {
            "settle-ended"
        } else {
            "settle-unstarted"
        }
    } else {
        "wait"
    };
    Ok(serde_json::json!({ "value": action }))
}

fn ds_op_start_message(request: &Value) -> Result<Value, String> {
    let item = request.get("item").ok_or_else(invalid)?;
    let sender = item.get("sender").ok_or_else(invalid)?;
    let kind = get_str(sender, "kind").unwrap_or("");
    let id = item.get("id").cloned().unwrap_or(Value::Null);
    let mut message = Map::new();
    message.insert("id".to_string(), id.clone());
    message.insert(
        "author".to_string(),
        Value::String(if kind == "agent" { "agent" } else { "user" }.to_string()),
    );
    message.insert(
        "source".to_string(),
        Value::String(
            match kind {
                "agent" => "agent",
                "routine" => "routine",
                _ => "user",
            }
            .to_string(),
        ),
    );
    if kind == "agent"
        && let Some(agent_id) = sender.get("agentId")
    {
        message.insert("senderAgentId".to_string(), agent_id.clone());
    }
    if let Some(value) = item.get("replyToMessageId") {
        message.insert("replyToMessageId".to_string(), value.clone());
    }
    if let Some(value) = item.get("attachments") {
        message.insert("attachments".to_string(), value.clone());
    }
    message.insert(
        "delivery".to_string(),
        serde_json::json!({"id": id, "status": "starting", "position": null}),
    );
    if let Some(value) = item.get("text") {
        message.insert("text".to_string(), value.clone());
    }
    if let Some(value) = item.get("createdAt") {
        message.insert("createdAt".to_string(), value.clone());
    }
    message.insert("status".to_string(), Value::String("completed".to_string()));
    if kind == "agent" {
        message.insert(
            "itemType".to_string(),
            Value::String("agent-exchange".to_string()),
        );
        if let Some(exchange) = request.get("exchange") {
            message.insert("exchange".to_string(), exchange.clone());
        }
    } else if get_bool(request, "welcome") {
        message.insert(
            "itemType".to_string(),
            Value::String("agent_welcome".to_string()),
        );
    } else if get_bool(request, "resume") {
        message.insert(
            "itemType".to_string(),
            Value::String("channel_resume".to_string()),
        );
    }
    if kind == "routine" {
        message.insert("itemType".to_string(), Value::String("routine".to_string()));
        let mut routine = Map::new();
        if let Some(value) = sender.get("routineId") {
            routine.insert("routineId".to_string(), value.clone());
        }
        if let Some(value) = sender.get("runId") {
            routine.insert("runId".to_string(), value.clone());
        }
        if let Some(value) = sender.get("routineName") {
            routine.insert("name".to_string(), value.clone());
        }
        if let Some(value) = sender.get("scheduledFor") {
            routine.insert("scheduledFor".to_string(), value.clone());
        }
        message.insert("routine".to_string(), Value::Object(routine));
    }
    let text = serde_json::to_string(&Value::Object(message)).map_err(|_| invalid())?;
    Ok(serde_json::json!({"value": text}))
}

fn ds_op_merge_handoff(request: &Value) -> Result<Value, String> {
    let input = array(request, "input")?;
    let handoff = get_str(request, "handoff").ok_or_else(invalid)?;
    let separator = get_str(request, "separator").ok_or_else(invalid)?;
    let images = request
        .get("images")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut output: Vec<Value> = input.to_vec();
    if let Some(Value::Object(first)) = output.first_mut()
        && first.get("type").and_then(Value::as_str) == Some("text")
    {
        let old = first.get("text").cloned().unwrap_or(Value::Null);
        let old_text = match old {
            Value::String(text) => text,
            other => other.to_string(),
        };
        first.insert(
            "text".to_string(),
            Value::String(format!("{handoff}{separator}{old_text}")),
        );
    }
    let has_local_image = output
        .iter()
        .any(|item| item.get("type").and_then(Value::as_str) == Some("localImage"));
    if !has_local_image {
        for path in images.iter().filter_map(Value::as_str) {
            output.push(serde_json::json!({"type": "localImage", "path": path}));
        }
    }
    let text = serde_json::to_string(&Value::Array(output)).map_err(|_| invalid())?;
    Ok(serde_json::json!({"value": text}))
}

fn compaction_holds(request: &Value) -> Result<bool, String> {
    let task_id = nullable_str(request, "taskId")?;
    let channel_id = nullable_str(request, "channelId")?;
    let task_thread_id = nullable_str(request, "taskThreadId")?;
    let entries = array(request, "entries")?;
    let mut holds = false;
    for entry in entries {
        let channel = nullable_str(entry, "channel")?;
        if let Some(channel_id_row) = channel {
            if Some(channel_id_row.as_str()) == channel_id.as_deref() {
                holds = true;
                break;
            }
            continue;
        }
        if get_bool(entry, "messaging") {
            if task_id.as_deref() == Some(MESSAGING) {
                holds = true;
                break;
            }
            continue;
        }
        if !get_bool(entry, "taskThread") {
            if task_id.is_none() {
                holds = true;
                break;
            }
            continue;
        }
        let public_thread = get_str(entry, "publicThreadId").unwrap_or("");
        if task_thread_id.as_deref() == Some(public_thread) {
            holds = true;
            break;
        }
    }
    Ok(holds)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "laneProfile" => Ok(serde_json::json!({"value": lane_profile(&request)?})),
        "deliveryPlan" => delivery_plan(&request),
        "ownSession" => Ok(serde_json::json!({"value": runs_in_own_session(&request)})),
        "stalledStarts" => stalled_starts(&request),
        "ownedKeys" => owned_keys(&request),
        "laneKeys" => lane_keys(&request),
        "laneOwners" => lane_owners(&request),
        "laneHold" => lane_hold(request),
        "channelTurnLimit" => Ok(serde_json::json!({"value": capacity(&request)?})),
        "taskReportWaiting" => ds_op_task_report_waiting(&request),
        "reportHoldDecision" => ds_op_report_hold_decision(&request),
        "reportHoldPlan" => ds_op_report_hold_plan(&request),
        "holdPlan" => ds_op_hold_plan(&request),
        "failureLimit" => ds_op_failure_limit(&request),
        "firstStartPlan" => ds_op_first_start_plan(&request),
        "stalledStartWait" => ds_op_stalled_start_wait(&request),
        "stalledStartDecision" => ds_op_stalled_start_decision(&request),
        "compactionHolds" => Ok(serde_json::json!({"value": compaction_holds(&request)?})),
        "heldBy" => ds_op_held_by(&request),
        "startFailurePlan" => ds_op_start_failure_plan(&request),
        "resumeRetry" => ds_op_resume_retry(&request),
        "busyRetry" => ds_op_busy_retry(&request),
        "startReason" => ds_op_start_reason(&request),
        "startMessage" => ds_op_start_message(&request),
        "mergeHandoff" => ds_op_merge_handoff(&request),
        "laneTaskId" => {
            let task_id = nullable_str(&request, "taskId")?;
            let messaging_lane = get_str(&request, "messagingLane").unwrap_or("");
            let value = match task_id {
                Some(task) if task != messaging_lane && !get_bool(&request, "hasChannel") => {
                    Some(task)
                }
                _ => None,
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "laneKey" => {
            let agent_id = get_str(&request, "agentId").ok_or_else(invalid)?;
            let task_id = nullable_str(&request, "taskId")?;
            let value = lane_key(agent_id, task_id.as_deref());
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(result))
        }
        "laneOf" => {
            let key = get_str(&request, "key").ok_or_else(invalid)?;
            let (agent_id, task_id) = split_lane(key);
            let lane = serde_json::json!({"agentId": agent_id, "taskId": task_id});
            let mut result = Map::new();
            result.insert("lane".to_string(), lane);
            Ok(Value::Object(result))
        }
        "serviceTier" => {
            let fast_mode = request.get("fastMode").cloned().unwrap_or(Value::Null);
            let provider = get_str(&request, "provider").unwrap_or("");
            let model_found = get_bool(&request, "modelFound");
            let model_fast = nullable_str(&request, "modelFastTier")?;
            let model_ultra = nullable_str(&request, "modelUltrafastTier")?;
            let ultrafast = get_bool(&request, "ultrafast");
            let (kind, tier): (&str, Option<String>) = if fast_mode == Value::Bool(false) {
                ("tier", None)
            } else if !model_found {
                ("empty", None)
            } else if fast_mode.is_null() {
                if provider == "codex" && model_fast.is_some() {
                    ("tier", None)
                } else {
                    ("empty", None)
                }
            } else if ultrafast {
                ("tier", model_ultra.or(model_fast))
            } else {
                ("tier", model_fast)
            };
            let mut result = Map::new();
            result.insert("kind".to_string(), Value::String(kind.to_string()));
            result.insert(
                "tier".to_string(),
                tier.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_drain_scheduler_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
