use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;

const MESSAGING_LANE: &str = "\u{1}messaging";
const CHANNEL_PREFIX: &str = "\u{1}channel:";
const TURN_START_GRACE_MS: f64 = 300_000.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn args(input: &Map<String, Value>) -> Result<&[Value], String> {
    match input.get("a") {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items.as_slice()),
        _ => Err(invalid()),
    }
}

fn argument<'a>(values: &'a [Value], index: usize) -> Result<&'a Value, String> {
    values.get(index).ok_or_else(invalid)
}

fn arg_text<'a>(values: &'a [Value], index: usize) -> Result<&'a str, String> {
    argument(values, index)?.as_str().ok_or_else(invalid)
}

fn arg_optional_text<'a>(values: &'a [Value], index: usize) -> Option<&'a str> {
    values.get(index).and_then(Value::as_str)
}

fn arg_bool(values: &[Value], index: usize) -> bool {
    values.get(index) == Some(&Value::Bool(true))
}

fn arg_number(values: &[Value], index: usize) -> Result<f64, String> {
    values
        .get(index)
        .and_then(Value::as_f64)
        .ok_or_else(invalid)
}

fn arg_optional_number(values: &[Value], index: usize) -> Option<f64> {
    values.get(index).and_then(Value::as_f64)
}

fn arg_array<'a>(values: &'a [Value], index: usize) -> Result<&'a Vec<Value>, String> {
    values
        .get(index)
        .and_then(Value::as_array)
        .ok_or_else(invalid)
}

fn arg_object<'a>(values: &'a [Value], index: usize) -> Result<&'a Map<String, Value>, String> {
    values
        .get(index)
        .and_then(Value::as_object)
        .ok_or_else(invalid)
}

fn item_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn item_bool(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

fn finite_value(number: f64) -> Value {
    serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
}

fn number_value(number: f64) -> Value {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
        Value::from(number as i64)
    } else {
        finite_value(number)
    }
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
}

fn call_module(
    module: fn(Value) -> Result<Value, String>,
    op: &str,
    mut fields: Map<String, Value>,
) -> Result<Value, String> {
    fields.insert("op".to_string(), Value::String(op.to_string()));
    let result = module(Value::Object(fields))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn lane_key(agent: &str, task: Option<&str>) -> String {
    match task {
        Some(task) => format!("{agent}\u{0}{task}"),
        None => agent.to_string(),
    }
}

fn split_lane(key: &str) -> (&str, Option<&str>) {
    key.split_once('\0')
        .map_or((key, None), |(agent, task)| (agent, Some(task)))
}

fn lane_value(agent: &str, task: Option<&str>) -> Value {
    let channel = task.and_then(|id| id.strip_prefix(CHANNEL_PREFIX));
    let messaging = task == Some(MESSAGING_LANE);
    let own_task = task.filter(|_| !messaging && channel.is_none());
    json!({
        "agentId": agent,
        "taskId": task,
        "key": lane_key(agent, task),
        "messaging": messaging,
        "channelId": channel,
        "ownTaskId": own_task,
    })
}

fn compaction_holds(
    task_id: Option<&str>,
    channel_id: Option<&str>,
    task_thread_id: Option<&str>,
    entries: &[Value],
) -> Result<bool, String> {
    for entry in entries {
        let row = entry.as_array().ok_or_else(invalid)?;
        let channel = row.get(1).and_then(Value::as_str);
        if let Some(channel) = channel {
            if Some(channel) == channel_id {
                return Ok(true);
            }
            continue;
        }
        if arg_bool(row, 2) {
            if task_id == Some(MESSAGING_LANE) {
                return Ok(true);
            }
            continue;
        }
        if !arg_bool(row, 3) {
            if task_id.is_none() {
                return Ok(true);
            }
            continue;
        }
        let public_thread = row.get(0).and_then(Value::as_str).unwrap_or("");
        if task_thread_id == Some(public_thread) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn op_lane_for(values: &[Value]) -> Result<Value, String> {
    let agent = arg_text(values, 0)?;
    let task = arg_optional_text(values, 1);
    Ok(lane_value(agent, task))
}

fn op_lane_of(values: &[Value]) -> Result<Value, String> {
    let key = arg_text(values, 0)?;
    let (agent, task) = split_lane(key);
    Ok(lane_value(agent, task))
}

fn op_owned_keys(values: &[Value]) -> Result<Value, String> {
    let agent = arg_text(values, 0)?;
    let keys = arg_array(values, 1)?;
    let mut owned = Vec::new();
    for item in keys {
        let key = item.as_str().ok_or_else(invalid)?;
        if split_lane(key).0 == agent {
            owned.push(Value::String(key.to_string()));
        }
    }
    Ok(Value::Array(owned))
}

fn op_lane_keys(values: &[Value]) -> Result<Value, String> {
    let messaging = arg_text(values, 0)?;
    let rows = arg_array(values, 1)?;
    let mut keys = Vec::new();
    for row in rows {
        let record = object(row)?;
        let agent = record
            .get("g")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        keys.push(Value::String(lane_key(agent, None)));
        keys.push(Value::String(lane_key(agent, Some(messaging))));
        for field in ["t", "c"] {
            let list = record
                .get(field)
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            for task in list {
                keys.push(Value::String(lane_key(
                    agent,
                    Some(task.as_str().ok_or_else(invalid)?),
                )));
            }
        }
    }
    Ok(Value::Array(keys))
}

fn op_lane_owners(values: &[Value]) -> Result<Value, String> {
    let keys = arg_array(values, 0)?;
    let mut owners = Vec::new();
    let mut seen = HashSet::new();
    for item in keys {
        let key = item.as_str().ok_or_else(invalid)?;
        let (agent, _) = split_lane(key);
        if seen.insert(agent) {
            owners.push(Value::String(agent.to_string()));
        }
    }
    Ok(Value::Array(owners))
}

fn runs_in_own_session(
    sender: &str,
    delivery_task_id: &Value,
    routine_thread: bool,
    channel_delivery: bool,
    messaging_delivery: bool,
) -> bool {
    sender == "routine"
        && if delivery_task_id.is_null() {
            !channel_delivery && !messaging_delivery
        } else {
            routine_thread
        }
}

fn op_delivery_plan(values: &[Value]) -> Result<Value, String> {
    let agent = arg_text(values, 0)?;
    let task = arg_optional_text(values, 1);
    let delivery_task_id = argument(values, 2)?;
    let sender = arg_text(values, 3)?;
    let continuation = arg_bool(values, 4);
    let channel = arg_bool(values, 5);
    let messaging_delivery = arg_bool(values, 6);
    let routine_thread = arg_bool(values, 7);
    let mut lane = lane_value(agent, task);
    let own_session = runs_in_own_session(
        sender,
        delivery_task_id,
        routine_thread,
        channel,
        messaging_delivery,
    );
    let bundle = !continuation && !channel && !own_session;
    let messaging_lane = task == Some(MESSAGING_LANE);
    if let Value::Object(map) = &mut lane {
        map.insert("ownSession".to_string(), Value::Bool(own_session));
        map.insert(
            "includeReplies".to_string(),
            Value::Bool(bundle && sender == "agent"),
        );
        map.insert(
            "includeUsers".to_string(),
            Value::Bool(bundle && !messaging_delivery),
        );
        map.insert(
            "startWithLater".to_string(),
            Value::Bool(continuation || sender == "user"),
        );
        map.insert(
            "holdRefresh".to_string(),
            Value::Bool(task.is_some() && !messaging_lane),
        );
        map.insert(
            "needsExecution".to_string(),
            Value::Bool(channel || messaging_delivery || !delivery_task_id.is_null()),
        );
        map.insert(
            "canWake".to_string(),
            Value::Bool(bundle && !messaging_delivery && delivery_task_id.is_null()),
        );
    }
    Ok(lane)
}

fn op_own_session(values: &[Value]) -> Result<Value, String> {
    let sender = arg_text(values, 0)?;
    let delivery_task_id = argument(values, 1)?;
    Ok(Value::Bool(runs_in_own_session(
        sender,
        delivery_task_id,
        arg_bool(values, 2),
        arg_bool(values, 3),
        arg_bool(values, 4),
    )))
}

fn capacity(task_limit: f64, busy: &[Value]) -> f64 {
    (task_limit - busy.len() as f64).max(1.0)
}

fn op_channel_turn_limit(values: &[Value]) -> Result<Value, String> {
    let limit = arg_number(values, 0)?;
    let busy = arg_array(values, 1)?;
    Ok(number_value(capacity(limit, busy)))
}

fn op_compaction_holds(values: &[Value]) -> Result<Value, String> {
    let task = arg_optional_text(values, 0);
    let channel = arg_optional_text(values, 1);
    let task_thread = arg_optional_text(values, 2);
    let entries = arg_array(values, 3)?;
    Ok(Value::Bool(compaction_holds(
        task,
        channel,
        task_thread,
        entries,
    )?))
}

fn op_lane_hold(values: &[Value]) -> Result<Value, String> {
    let task_value = argument(values, 0)?.clone();
    let task_text = task_value.as_str();
    let channel_id = arg_optional_text(values, 1);
    let deleting = arg_bool(values, 2);
    let settings_hold = arg_bool(values, 3);
    let lane_turn_active = arg_bool(values, 4);
    let provider_turn_hold = arg_bool(values, 5);
    let one_turn_flag = arg_bool(values, 6);
    let changing_flag = arg_bool(values, 7);
    let own_task_closed = arg_bool(values, 8);
    let busy_channels = arg_array(values, 9)?;
    let busy_tasks = arg_array(values, 10)?;
    let busy_chats = arg_array(values, 11)?;
    let task_limit = arg_number(values, 12)?;
    let provider_start = arg_bool(values, 13);
    let sign_in = arg_bool(values, 14);
    let channel_hold = arg_bool(values, 15);
    let profile_save = arg_bool(values, 16);
    let duplication = arg_bool(values, 17);
    let entries = arg_array(values, 18)?;
    let task_thread_id = arg_optional_text(values, 19);
    let routine = arg_bool(values, 20);
    let usage_limit_blocked = arg_bool(values, 21);
    let usage_limit_passes = arg_bool(values, 22);
    let pending_runtime = arg_bool(values, 23);
    let others = |lanes: &[Value]| lanes.iter().filter(|lane| **lane != task_value).count();
    let other_tasks = others(busy_tasks);
    let other_channels = others(busy_channels);
    let other_chats = others(busy_chats);
    let other_work = other_tasks > 0 || other_channels > 0 || other_chats > 0;
    let extra = busy_channels.len().saturating_sub(1);
    let available = capacity(task_limit, busy_tasks);
    let one_turn = other_work && one_turn_flag;
    let changing = other_work && changing_flag;
    let channel_id_present = task_text.is_some_and(|text| text.starts_with(CHANNEL_PREFIX));
    let own_task_present =
        task_text.is_some_and(|text| text != MESSAGING_LANE && !text.starts_with(CHANNEL_PREFIX));
    let compaction = compaction_holds(task_text, channel_id, task_thread_id, entries)?;
    let reason = if deleting {
        Some("deleting")
    } else if settings_hold {
        Some("session-settings")
    } else if lane_turn_active {
        Some("active-turn")
    } else if provider_turn_hold {
        Some("provider-turn")
    } else if one_turn {
        Some("one-turn")
    } else if channel_id_present && other_channels as f64 >= available {
        Some("channel-turn")
    } else if own_task_closed {
        Some("task-closed")
    } else if own_task_present && (other_tasks as f64) + (extra as f64) >= task_limit {
        Some("task-limit")
    } else if changing {
        Some("agent-client-changing")
    } else if provider_start {
        Some("provider-start")
    } else if sign_in {
        Some("sign-in")
    } else if channel_hold {
        Some("channel")
    } else if profile_save {
        Some("profile-save")
    } else if duplication {
        Some("duplication")
    } else if compaction {
        Some("compaction")
    } else if routine {
        Some("routine")
    } else if usage_limit_blocked || usage_limit_passes {
        Some("usage-limit")
    } else if pending_runtime {
        Some("pending-runtime")
    } else {
        None
    };
    Ok(reason.map_or(Value::Null, |text| Value::String(text.to_string())))
}

fn op_task_report_waiting(values: &[Value]) -> Result<Value, String> {
    let guards_pass = arg_bool(values, 0);
    let busy = arg_bool(values, 1);
    let requests = arg_array(values, 2)?;
    let mut sender_ids: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    if guards_pass && !busy {
        for entry in requests {
            let row = entry.as_array().ok_or_else(invalid)?;
            if arg_bool(row, 0) || arg_bool(row, 1) {
                continue;
            }
            let ids = row.get(2).and_then(Value::as_array).ok_or_else(invalid)?;
            for id in ids.iter().filter_map(Value::as_str) {
                if seen.insert(id.to_string()) {
                    sender_ids.push(Value::String(id.to_string()));
                }
            }
        }
    }
    Ok(Value::Array(sender_ids))
}

fn op_report_hold_plan(values: &[Value]) -> Result<Value, String> {
    let already_reported = arg_bool(values, 0);
    let has_next_queued = arg_bool(values, 1);
    let is_endpoint_reload = arg_bool(values, 2);
    let is_usage_limit = arg_bool(values, 3);
    let provider_present = arg_bool(values, 4);
    let task_id = arg_optional_text(values, 5);
    let channel_id = arg_optional_text(values, 6);
    let working_present = arg_bool(values, 7);
    let thread_id = arg_optional_text(values, 8);
    let turn_id = arg_optional_text(values, 9);
    let agent_id = arg_text(values, 10)?;
    let reason = arg_text(values, 11)?;
    let provider = arg_optional_text(values, 12);
    let proceed = !already_reported && has_next_queued;
    let mut log = Map::new();
    log.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    if let Some(task) = task_id {
        if task == MESSAGING_LANE {
            log.insert("lane".to_string(), Value::String("messaging".to_string()));
        } else if let Some(channel) = channel_id {
            log.insert("channelId".to_string(), Value::String(channel.to_string()));
        } else {
            log.insert("taskId".to_string(), Value::String(task.to_string()));
        }
    }
    log.insert("reason".to_string(), Value::String(reason.to_string()));
    if let Some(provider) = provider {
        log.insert("provider".to_string(), Value::String(provider.to_string()));
    }
    if working_present {
        log.insert(
            "threadId".to_string(),
            thread_id.map_or(Value::Null, |text| Value::String(text.to_string())),
        );
        log.insert(
            "turnId".to_string(),
            turn_id.map_or(Value::Null, |text| Value::String(text.to_string())),
        );
    }
    let log_json = serde_json::to_string(&Value::Object(log)).map_err(|_| invalid())?;
    Ok(json!({
        "proceed": proceed,
        "emitQueue": proceed && is_endpoint_reload,
        "signInWait": proceed && provider_present,
        "announceUsage": proceed && is_usage_limit,
        "logJson": log_json,
    }))
}

fn op_hold_plan(values: &[Value]) -> Result<Value, String> {
    let hold = arg_optional_text(values, 0);
    let follow = arg_bool(values, 1);
    Ok(json!({
        "blocked": hold.is_some(),
        "report": hold.is_some(),
        "settleStale": hold == Some("active-turn"),
        "settleTaskTurns": hold == Some("pending-runtime"),
        "recoverIdle": hold == Some("machine"),
        "followPending": follow && hold == Some("sign-in"),
        "followUsage": follow && (hold.is_none() || hold == Some("usage-limit")),
    }))
}

fn op_failure_limit(values: &[Value]) -> Result<Value, String> {
    let plan_limit = arg_bool(values, 0);
    let channel_delivery = arg_bool(values, 1);
    let action = if !plan_limit {
        "normal"
    } else if channel_delivery {
        "channel"
    } else {
        "restore"
    };
    Ok(Value::String(action.to_string()))
}

fn op_first_start_plan(values: &[Value]) -> Result<Value, String> {
    let routine_thread = arg_bool(values, 0);
    let compaction_refusal = arg_bool(values, 1);
    let missing_session = arg_bool(values, 2);
    let action = if !routine_thread && compaction_refusal {
        "compaction"
    } else if routine_thread || !missing_session {
        "throw"
    } else {
        "recover"
    };
    Ok(Value::String(action.to_string()))
}

fn op_stalled_starts(values: &[Value]) -> Result<Value, String> {
    let deliveries = arg_array(values, 0)?;
    let mut unstarted = Vec::new();
    let mut forget = Vec::new();
    for entry in deliveries {
        let row = entry.as_array().ok_or_else(invalid)?;
        let id = arg_text(row, 0)?;
        if !arg_bool(row, 1) {
            continue;
        }
        let status = arg_optional_text(row, 2);
        let turn_id = arg_optional_text(row, 3);
        let unconfirmed = arg_bool(row, 4);
        if status == Some("starting") && turn_id.is_none_or(str::is_empty) && !unconfirmed {
            unstarted.push(Value::String(id.to_string()));
        } else {
            forget.push(Value::String(id.to_string()));
        }
    }
    Ok(json!({ "unstarted": unstarted, "forget": forget }))
}

fn op_stalled_start_wait(values: &[Value]) -> Result<Value, String> {
    let started_at = arg_number(values, 0)?;
    let now = arg_number(values, 1)?;
    Ok(number_value(
        (started_at + TURN_START_GRACE_MS - now).max(0.0),
    ))
}

fn op_stalled_start_decision(values: &[Value]) -> Result<Value, String> {
    let stopping = arg_bool(values, 0);
    let stalled_count = arg_number(values, 1)?;
    let confirmed_present = arg_bool(values, 2);
    let confirmed_runs = arg_bool(values, 3);
    let start_may_confirm = arg_bool(values, 4);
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
    Ok(Value::String(action.to_string()))
}

fn op_start_message(values: &[Value]) -> Result<Value, String> {
    let item = argument(values, 0)?;
    let exchange = values.get(1).cloned().unwrap_or(Value::Null);
    let welcome = arg_bool(values, 2);
    let resume = arg_bool(values, 3);
    let sender = item.get("sender").ok_or_else(invalid)?;
    let kind = item_text(sender, "kind").unwrap_or("");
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
        json!({"id": id, "status": "starting", "position": null}),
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
        message.insert("exchange".to_string(), exchange);
    } else if welcome {
        message.insert(
            "itemType".to_string(),
            Value::String("agent_welcome".to_string()),
        );
    } else if resume {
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
    Ok(Value::Object(message))
}

fn op_merge_handoff(values: &[Value]) -> Result<Value, String> {
    let input = arg_array(values, 0)?;
    let handoff = arg_text(values, 1)?;
    let separator = arg_text(values, 2)?;
    let images = values
        .get(3)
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
        .any(|item| item_text(item, "type") == Some("localImage"));
    if !has_local_image {
        for path in images.iter().filter_map(Value::as_str) {
            output.push(json!({"type": "localImage", "path": path}));
        }
    }
    Ok(Value::Array(output))
}

fn op_start_failure_plan(values: &[Value]) -> Result<Value, String> {
    let recipient_present = arg_bool(values, 0);
    let provider_stopped = arg_bool(values, 1);
    let settings_conflict = arg_bool(values, 2);
    let resume_timeout = arg_bool(values, 3);
    let turn_active = arg_bool(values, 4);
    let resume_timed_out = arg_bool(values, 5);
    let sign_in_wait = arg_bool(values, 6);
    let drain_calls_same = arg_bool(values, 7);
    let provider_session_busy = arg_bool(values, 8);
    let model_limited = arg_bool(values, 9);
    let model_not_offered = arg_bool(values, 10);
    let may_fail_over = arg_bool(values, 11);
    let channel_delivery = arg_bool(values, 12);
    let messaging_delivery = arg_bool(values, 13);
    let provider_start_failed = arg_bool(values, 14);
    let session_start_timed_out = arg_bool(values, 15);
    let batch_length = arg_number(values, 16)?;
    let turn_start_timed_out = arg_bool(values, 17);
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
    Ok(json!({
        "action": action,
        "tail": tail,
        "holdProviderTurn": (turn_active || resume_timed_out) && drain_calls_same,
        "resumeTimedOut": resume_timed_out,
        "waitMessage": wait_message,
        "modelMessage": model_message,
        "routineMessage": routine_message,
        "retryBusy": provider_session_busy || resume_timed_out,
        "modelLimited": model_limited,
        "stoppedKey": stopped_key,
    }))
}

fn op_start_reason(values: &[Value]) -> Result<Value, String> {
    let missing_key_match = arg_bool(values, 0);
    let sign_in_text = arg_bool(values, 1);
    let fixed_source_text = arg_bool(values, 2);
    let auth_class = arg_bool(values, 3);
    let kind = if missing_key_match || (sign_in_text && fixed_source_text) {
        "raw"
    } else if sign_in_text || auth_class {
        "sign-in"
    } else {
        "none"
    };
    Ok(Value::String(kind.to_string()))
}

fn op_service_tier(values: &[Value]) -> Result<Value, String> {
    let fast_mode = values.get(0).cloned().unwrap_or(Value::Null);
    let ultrafast = arg_bool(values, 1);
    let model_id = arg_text(values, 2)?;
    let provider = arg_text(values, 3)?;
    let models = arg_array(values, 4)?;
    let model = models.iter().find(|candidate| {
        item_text(candidate, "provider") == Some(provider)
            && item_text(candidate, "id") == Some(model_id)
    });
    let model_found = model.is_some();
    let model_fast = model.and_then(|value| value.get("fastServiceTier"));
    let model_ultra = model.and_then(|value| value.get("ultrafastServiceTier"));
    let (kind, tier): (&str, Option<Value>) = if fast_mode == Value::Bool(false) {
        ("tier", None)
    } else if !model_found {
        ("empty", None)
    } else if fast_mode.is_null() {
        if provider == "codex" && model_fast.is_some_and(|value| !value.is_null()) {
            ("tier", None)
        } else {
            ("empty", None)
        }
    } else if ultrafast {
        let candidate = model_ultra
            .filter(|value| !value.is_null())
            .cloned()
            .or_else(|| model_fast.cloned());
        ("tier", candidate)
    } else {
        ("tier", model_fast.cloned())
    };
    if kind == "empty" {
        return Ok(json!({}));
    }
    let mut result = Map::new();
    result.insert("serviceTier".to_string(), tier.unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn hosted_state(
    state_instance: &Value,
    op: &str,
    mut fields: Map<String, Value>,
) -> Result<Value, String> {
    let instance = state_instance.as_u64().ok_or_else(invalid)?;
    fields.insert("instance".to_string(), Value::from(instance));
    call_module(
        crate::hosted_site_state::run,
        &format!("hostedSiteState.{op}"),
        fields,
    )
}

fn op_hosted_create() -> Result<Value, String> {
    let created = call_module(
        crate::hosted_site_state::run,
        "hostedSiteState.create",
        Map::new(),
    )?;
    created.get("instance").cloned().ok_or_else(invalid)
}

fn op_hosted_drop(values: &[Value]) -> Result<Value, String> {
    let instance = argument(values, 0)?.clone();
    hosted_state(&instance, "drop", Map::new())
}

fn op_hosted_tool_failure(values: &[Value]) -> Result<Value, String> {
    let message = arg_text(values, 0)?;
    let text = json!({ "error": message }).to_string();
    Ok(json!({
        "success": false,
        "contentItems": [{
            "type": "inputText",
            "text": text,
        }],
    }))
}

fn op_hosted_approval(values: &[Value]) -> Result<Value, String> {
    let request_id = argument(values, 0)?.clone();
    let agent_id = arg_text(values, 1)?;
    let public_thread_id = arg_text(values, 2)?;
    let turn_id = arg_text(values, 3)?;
    let operation_id = arg_text(values, 4)?;
    let params = argument(values, 5)?.clone();
    let details = arg_object(values, 6)?;
    let action = details.get("action").cloned().unwrap_or(Value::Null);
    let reason = details.get("reason").cloned().unwrap_or(Value::Null);
    let permissions = details.get("permissions").cloned().unwrap_or(Value::Null);
    let event_details = details
        .get("eventDetails")
        .cloned()
        .unwrap_or_else(|| json!({}));
    Ok(json!({
        "approval": {
            "requestId": request_id,
            "agentId": agent_id,
            "threadId": public_thread_id,
            "turnId": turn_id,
            "kind": "permissions",
            "command": null,
            "cwd": null,
            "reason": reason,
            "grantRoot": null,
            "permissions": permissions,
        },
        "mutation": {
            "agentId": agent_id,
            "operationId": operation_id,
            "action": action,
            "params": params,
            "eventDetails": event_details,
        },
    }))
}

fn op_hosted_terminal_record(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let context = argument(values, 1)?.clone();
    let status = argument(values, 2)?.clone();
    let details = argument(values, 3)?.clone();
    let thread_id = argument(values, 4)?.clone();
    let created_at = argument(values, 5)?.clone();
    let has_delivery = arg_bool(values, 6);
    let mut event_fields = Map::new();
    event_fields.insert("context".to_string(), context);
    event_fields.insert("status".to_string(), status);
    event_fields.insert("details".to_string(), details);
    event_fields.insert("threadId".to_string(), thread_id);
    event_fields.insert("createdAt".to_string(), created_at);
    let event = call_module(
        crate::hosted_site_state::run,
        "hostedSiteState.terminalEvent",
        event_fields,
    )?;
    let key = event
        .get("markerCommandId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let mut pending_fields = Map::new();
    pending_fields.insert("key".to_string(), Value::String(key));
    pending_fields.insert("event".to_string(), event.clone());
    pending_fields.insert("hasDelivery".to_string(), Value::Bool(has_delivery));
    hosted_state(state_instance, "recordPending", pending_fields)?;
    Ok(event)
}

fn op_hosted_forget_agent(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let agent_id = arg_text(values, 1)?;
    let mut forget_fields = Map::new();
    forget_fields.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    let empty = hosted_state(state_instance, "forgetAgent", forget_fields)? == Value::Bool(true);
    let entries = hosted_state(state_instance, "entries", Map::new())?;
    let mut keep = Vec::new();
    if let Value::Array(items) = entries {
        for entry in items {
            if let Some(key) = item_text(&entry, "key") {
                keep.push(Value::String(key.to_string()));
            }
        }
    }
    Ok(json!({ "empty": empty, "keep": keep }))
}

fn op_hosted_clear(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    hosted_state(state_instance, "clear", Map::new())
}

fn op_hosted_restore_pending(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let events = argument(values, 1)?.clone();
    let mut fields = Map::new();
    fields.insert("events".to_string(), events);
    hosted_state(state_instance, "restorePending", fields)
}

fn op_hosted_flush_entries(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let entries = hosted_state(state_instance, "entries", Map::new())?;
    let mut out = Vec::new();
    if let Value::Array(items) = entries {
        for entry in items {
            if let Some(key) = item_text(&entry, "key") {
                let event = entry.get("event").cloned().ok_or_else(invalid)?;
                out.push(json!([key, event]));
            }
        }
    }
    Ok(Value::Array(out))
}

fn op_hosted_terminal_context(values: &[Value]) -> Result<Value, String> {
    let event = argument(values, 0)?.clone();
    let mut fields = Map::new();
    fields.insert("event".to_string(), event);
    call_module(
        crate::hosted_site_state::run,
        "hostedSiteState.terminalContext",
        fields,
    )
}

fn op_hosted_finish_flush(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let key = arg_text(values, 1)?.to_string();
    let record_ok = arg_bool(values, 2);
    let try_record_ok = arg_bool(values, 3);
    let mut fields = Map::new();
    fields.insert("key".to_string(), Value::String(key));
    fields.insert("recordOk".to_string(), Value::Bool(record_ok));
    fields.insert("tryRecordOk".to_string(), Value::Bool(try_record_ok));
    let outcome = hosted_state(state_instance, "finishFlushEntry", fields)?;
    Ok(Value::Bool(item_bool(&outcome, "deliver")))
}

fn op_hosted_has_pending(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let has_pending = hosted_state(state_instance, "hasPending", Map::new())?;
    Ok(Value::Bool(has_pending == Value::Bool(true)))
}

fn op_hosted_reconcile_contexts(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let active_events = argument(values, 1)?.clone();
    let mut fields = Map::new();
    fields.insert("activeEvents".to_string(), active_events);
    hosted_state(state_instance, "reconcileContexts", fields)
}

fn op_compaction_error(values: &[Value]) -> Result<Value, String> {
    let key = arg_text(values, 0)?;
    let value = values.get(1).cloned().unwrap_or(Value::Null);
    let mapped: Option<&str> = match key {
        "error.backend.contextCompactionIneffective" => {
            Some("error.backend.contextCompactionIneffective")
        }
        "error.backend.contextCompactionStopped" => Some("error.backend.contextCompactionStopped"),
        "error.backend.contextCompactionFailed" => Some("error.backend.contextCompactionFailed"),
        "error.backend.contextCompactionTimedOut" => {
            Some("error.backend.contextCompactionTimedOut")
        }
        "error.backend.contextCompactionRetrying" => {
            Some("error.backend.contextCompactionRetrying")
        }
        _ => None,
    };
    let Some(mapped) = mapped else {
        return Ok(Value::Null);
    };
    let percent = if mapped == "error.backend.contextCompactionIneffective" {
        let text = match &value {
            Value::Null => "0".to_string(),
            Value::String(text) => text.clone(),
            Value::Bool(flag) => flag.to_string(),
            Value::Number(number) => number.to_string(),
            other => other.to_string(),
        };
        Value::String(text)
    } else {
        Value::Null
    };
    Ok(json!([mapped, percent]))
}

fn op_routine_state(values: &[Value]) -> Result<Value, String> {
    let instance = argument(values, 0)?.as_u64().ok_or_else(invalid)?;
    let suffix = arg_text(values, 1)?;
    let mut fields = values
        .get(2)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    fields.insert("instance".to_string(), Value::from(instance));
    let op = if suffix.starts_with("routineScheduler.") {
        suffix.to_string()
    } else {
        format!("routineScheduler.{suffix}")
    };
    call_module(crate::routine_scheduler::run, &op, fields)
}

fn op_routine_plan(values: &[Value]) -> Result<Value, String> {
    let value = op_routine_state(values)?;
    if let Value::Object(map) = &value
        && map.get("e").is_some_and(Value::is_string)
        && map.get("p").is_some_and(Value::is_boolean)
    {
        return Ok(json!({
            "ok": false,
            "e": map.get("e").cloned().unwrap_or(Value::Null),
            "p": map.get("p").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(json!({ "ok": true, "v": value }))
}

fn op_routine_create() -> Result<Value, String> {
    let created = call_module(
        crate::routine_scheduler::run,
        "routineScheduler.create",
        Map::new(),
    )?;
    created.get("instance").cloned().ok_or_else(invalid)
}

fn op_routine_drop(values: &[Value]) -> Result<Value, String> {
    let instance = argument(values, 0)?.as_u64().ok_or_else(invalid)?;
    let mut fields = Map::new();
    fields.insert("instance".to_string(), Value::from(instance));
    call_module(
        crate::routine_scheduler::run,
        "routineScheduler.drop",
        fields,
    )
}

fn voice_state(
    state_instance: &Value,
    op: &str,
    mut fields: Map<String, Value>,
) -> Result<Value, String> {
    let instance = state_instance.as_u64().ok_or_else(invalid)?;
    fields.insert("instance".to_string(), Value::from(instance));
    call_module(
        crate::live_voice_state::run,
        &format!("liveVoiceState.{op}"),
        fields,
    )
}

fn request_words(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut out = String::new();
    let mut in_run = false;
    for character in lowered.chars() {
        if character.is_alphanumeric() {
            out.push(character);
            in_run = false;
        } else if !in_run {
            out.push(' ');
            in_run = true;
        }
    }
    out.trim_matches(' ').to_string()
}

fn narration_key(text: &str) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for character in text.chars() {
        if character.is_whitespace() || character == '\u{feff}' {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(character);
            in_space = false;
        }
    }
    js_trim(&out).to_string()
}

static NARRATION_ITEM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(":(?:narration:[0-9]+|assistant(?::[0-9]+)?|text:[0-9]+)$").unwrap()
});
static CODEX_ITEM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^msg_[0-9a-f]+$").unwrap());
static CONTENT_CHAR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new("[\\p{L}\\p{N}]").unwrap());

fn is_narration_item_id(id: Option<&str>, provider: Option<&str>) -> bool {
    let Some(id) = id else {
        return false;
    };
    if NARRATION_ITEM_RE.is_match(id) {
        return true;
    }
    provider == Some("codex") && CODEX_ITEM_RE.is_match(id)
}

fn op_voice_notification(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let session_id = arg_text(values, 1)?;
    let has_session = arg_bool(values, 2);
    let has_user_line = arg_bool(values, 3);
    let thread_id = values.get(4).and_then(Value::as_str);
    let notification = arg_object(values, 5)?;
    let mut snapshot_fields = Map::new();
    snapshot_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    let snapshot = voice_state(state_instance, "sessionSnapshot", snapshot_fields)?;
    let snap = snapshot.as_object();
    let user_spoke = snap.is_some_and(|value| value.get("userSpoke") == Some(&Value::Bool(true)));
    let user_line_given =
        snap.is_some_and(|value| value.get("userLineGiven") == Some(&Value::Bool(true)));
    let heard_length = snap
        .and_then(|value| value.get("heardLength"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let method = notification
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("");
    let null_params = Value::Null;
    let params = notification.get("params").unwrap_or(&null_params);
    let thread_matches = item_text(params, "threadId") == thread_id;
    if !has_session || !method.starts_with("thread/realtime/") || !thread_matches {
        return Ok(json!({ "kind": "ignore" }));
    }
    match method {
        "thread/realtime/sdp" => Ok(json!({
            "kind": "sdp",
            "sdp": item_text(params, "sdp").map(Value::from).unwrap_or(Value::Null),
        })),
        "thread/realtime/error" => Ok(json!({
            "kind": "error",
            "message": item_text(params, "message").map(Value::from).unwrap_or(Value::Null),
        })),
        "thread/realtime/closed" => Ok(json!({
            "kind": "closed",
            "reason": item_text(params, "reason").map(Value::from).unwrap_or(Value::Null),
        })),
        "thread/realtime/transcript/delta" | "thread/realtime/transcript/done" => {
            let Some(role) =
                item_text(params, "role").filter(|value| *value == "user" || *value == "assistant")
            else {
                return Ok(json!({ "kind": "ignore" }));
            };
            let final_message = method == "thread/realtime/transcript/done";
            let chosen_text = if final_message {
                item_text(params, "text")
            } else {
                item_text(params, "delta")
            };
            let emit = chosen_text.is_some_and(|text| !text.is_empty());
            let trimmed_nonempty = chosen_text.is_some_and(|text| !js_trim(text).is_empty());
            let given = role == "user" && final_message && user_line_given;
            let new_user_spoke = user_spoke || (role == "user" && trimmed_nonempty);
            let line = if final_message {
                chosen_text.map(js_trim).filter(|text| !text.is_empty())
            } else {
                None
            };
            let heard_item = line.and_then(|text| {
                if !given && new_user_spoke {
                    Some(json!({ "role": role, "text": text }))
                } else {
                    None
                }
            });
            let shift_heard = heard_item.is_some() && heard_length >= 20.0;
            let track = role == "user"
                && (final_message || chosen_text.is_some_and(|text| !text.is_empty()));
            let append = track && !final_message;
            let finish = track && final_message;
            let start_new = append && !has_user_line;
            let finish_increment = finish && !has_user_line && !user_line_given;
            let user_line = if !track {
                json!({ "action": "none" })
            } else if append {
                json!({
                    "action": "append",
                    "startNew": start_new,
                    "text": chosen_text.unwrap_or(""),
                })
            } else {
                json!({
                    "action": "finish",
                    "complete": has_user_line,
                })
            };
            let mut flags_fields = Map::new();
            flags_fields.insert(
                "sessionId".to_string(),
                Value::String(session_id.to_string()),
            );
            flags_fields.insert("userSpoke".to_string(), Value::Bool(new_user_spoke));
            voice_state(state_instance, "sessionUpdateFlags", flags_fields)?;
            if let Some(heard) = heard_item {
                let mut heard_fields = Map::new();
                heard_fields.insert(
                    "sessionId".to_string(),
                    Value::String(session_id.to_string()),
                );
                heard_fields.insert("line".to_string(), heard);
                heard_fields.insert("shiftHeard".to_string(), Value::Bool(shift_heard));
                voice_state(state_instance, "heardPush", heard_fields)?;
            }
            if start_new || finish_increment {
                let mut increment_fields = Map::new();
                increment_fields.insert(
                    "sessionId".to_string(),
                    Value::String(session_id.to_string()),
                );
                increment_fields.insert("incrementUserLines".to_string(), Value::Bool(true));
                voice_state(state_instance, "sessionUpdateFlags", increment_fields)?;
            }
            if finish {
                let mut finish_fields = Map::new();
                finish_fields.insert(
                    "sessionId".to_string(),
                    Value::String(session_id.to_string()),
                );
                finish_fields.insert("userLineGiven".to_string(), Value::Bool(false));
                voice_state(state_instance, "sessionUpdateFlags", finish_fields)?;
            }
            Ok(json!({
                "kind": "transcript",
                "role": role,
                "final": final_message,
                "text": if emit { chosen_text.map(Value::from).unwrap_or(Value::Null) } else { Value::Null },
                "emit": emit,
                "userLine": user_line,
            }))
        }
        _ => Ok(json!({ "kind": "ignore" })),
    }
}

fn prepare_send_plan(
    active: bool,
    pending_text: Option<&str>,
    heard: &[Value],
    text: &str,
    last_ask: Option<&Map<String, Value>>,
    user_lines: f64,
) -> Value {
    let partial_text = if active {
        pending_text
            .map(js_trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    } else {
        None
    };
    let mut user_parts: Vec<String> = Vec::new();
    for item in heard {
        if item_text(item, "role") == Some("user") {
            user_parts.push(item_text(item, "text").unwrap_or("").to_string());
        }
    }
    if let Some(partial) = &partial_text {
        user_parts.push(partial.clone());
    }
    let said = user_parts.join("\n");
    let text_words = request_words(text);
    let repeated = if said.is_empty() {
        false
    } else if let Some(last) = last_ask {
        let last_user_lines = last.get("userLines").and_then(Value::as_f64);
        let last_words = last.get("words").and_then(Value::as_array);
        last_user_lines.is_some_and(|value| user_lines > value)
            && last_words.is_some_and(|words| {
                words
                    .iter()
                    .any(|word| word.as_str() == Some(text_words.as_str()))
            })
    } else {
        false
    };
    let sent = if repeated {
        said.clone()
    } else {
        text.to_string()
    };
    let shown = if said.is_empty() {
        text.to_string()
    } else {
        said.clone()
    };
    let sent_words = request_words(&sent);
    let mut words = vec![Value::String(text_words.clone())];
    if sent_words != text_words {
        words.push(Value::String(sent_words));
    }
    json!({
        "taken": active,
        "partial": partial_text.map_or(Value::Null, |partial| json!({ "role": "user", "text": partial })),
        "said": said,
        "sent": sent,
        "shown": shown,
        "words": words,
        "repeated": repeated,
        "queuedNotice": "Your request is in the queue. The agent is still working on an earlier request. You hear the answer when the agent finishes.",
    })
}

fn op_voice_send_prepare(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let session_id = arg_text(values, 1)?;
    let active = arg_bool(values, 2);
    let pending_text = arg_optional_text(values, 3);
    let text = arg_text(values, 4)?;
    let mut snapshot_fields = Map::new();
    snapshot_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    let snapshot = voice_state(state_instance, "sessionSnapshot", snapshot_fields)?;
    let snap = snapshot.as_object();
    let user_lines = snap
        .and_then(|value| value.get("userLines"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let last_ask = snap
        .and_then(|value| value.get("lastAsk"))
        .and_then(Value::as_object);
    let mut heard_fields = Map::new();
    heard_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    let heard_value = voice_state(state_instance, "heardDrain", heard_fields)?;
    let heard = heard_value.as_array().cloned().unwrap_or_default();
    let mut plan = prepare_send_plan(active, pending_text, &heard, text, last_ask, user_lines);
    if active {
        let mut flags_fields = Map::new();
        flags_fields.insert(
            "sessionId".to_string(),
            Value::String(session_id.to_string()),
        );
        flags_fields.insert("userLineGiven".to_string(), Value::Bool(true));
        voice_state(state_instance, "sessionUpdateFlags", flags_fields)?;
    }
    if let Value::Object(map) = &mut plan {
        let partial = map.get("partial").cloned().unwrap_or(Value::Null);
        let mut sent_heard = heard.clone();
        if !partial.is_null() {
            sent_heard.push(partial);
        }
        map.insert("userLines".to_string(), number_value(user_lines));
        map.insert("heard".to_string(), Value::Array(heard.clone()));
        map.insert("sentHeard".to_string(), Value::Array(sent_heard));
    }
    Ok(plan)
}

fn op_voice_send_failed(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let session_id = arg_text(values, 1)?;
    let partial_present = arg_bool(values, 2);
    let heard = argument(values, 3)?.clone();
    let sent_heard = argument(values, 4)?.clone();
    let mut snapshot_fields = Map::new();
    snapshot_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    let snapshot = voice_state(state_instance, "sessionSnapshot", snapshot_fields)?;
    let user_line_given = snapshot
        .as_object()
        .is_some_and(|value| value.get("userLineGiven") == Some(&Value::Bool(true)));
    let replaced = partial_present && user_line_given;
    if replaced {
        let mut flags_fields = Map::new();
        flags_fields.insert(
            "sessionId".to_string(),
            Value::String(session_id.to_string()),
        );
        flags_fields.insert("userLineGiven".to_string(), Value::Bool(false));
        voice_state(state_instance, "sessionUpdateFlags", flags_fields)?;
    }
    let mut restore_fields = Map::new();
    restore_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    restore_fields.insert(
        "lines".to_string(),
        if replaced { heard } else { sent_heard },
    );
    voice_state(state_instance, "heardRestore", restore_fields)?;
    Ok(Value::Null)
}

fn op_voice_send_succeeded(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let session_id = arg_text(values, 1)?;
    let delivery_id = arg_text(values, 2)?;
    let words = argument(values, 3)?.clone();
    let user_lines = arg_number(values, 4)?;
    let since = arg_number(values, 5)?;
    let mut ask_fields = Map::new();
    ask_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    ask_fields.insert(
        "deliveryId".to_string(),
        Value::String(delivery_id.to_string()),
    );
    ask_fields.insert("words".to_string(), words);
    ask_fields.insert("userLines".to_string(), number_value(user_lines));
    voice_state(state_instance, "lastAskSet", ask_fields)?;
    let mut update_fields = Map::new();
    update_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    update_fields.insert(
        "deliveryId".to_string(),
        Value::String(delivery_id.to_string()),
    );
    update_fields.insert("since".to_string(), number_value(since));
    voice_state(state_instance, "updatesCreate", update_fields)?;
    Ok(Value::Null)
}

fn op_voice_narration(values: &[Value]) -> Result<Value, String> {
    let state_instance = argument(values, 0)?;
    let session_id = arg_text(values, 1)?;
    let delivery_id = arg_text(values, 2)?;
    let message = arg_object(values, 3)?;
    let turn_id = arg_text(values, 4)?;
    let provider = arg_optional_text(values, 5);
    let created_at_ms = arg_optional_number(values, 6);
    let since = arg_number(values, 7)?;
    let texts = arg_array(values, 8)?;
    let message_id = message.get("id").and_then(Value::as_str).unwrap_or("");
    let mut read_fields = Map::new();
    read_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    read_fields.insert(
        "messageId".to_string(),
        Value::String(message_id.to_string()),
    );
    let already_read =
        voice_state(state_instance, "readUpdateHas", read_fields)? == Value::Bool(true);
    let eligible = message.get("turnId").and_then(Value::as_str) == Some(turn_id)
        && message.get("author").and_then(Value::as_str) == Some("assistant")
        && message.get("itemType").and_then(Value::as_str) == Some("commentary")
        && message.get("status").and_then(Value::as_str) == Some("completed")
        && !already_read
        && is_narration_item_id(message.get("id").and_then(Value::as_str), provider);
    if !eligible {
        return Ok(json!({ "eligible": false, "show": false, "key": Value::Null }));
    }
    let message_text = message.get("text").and_then(Value::as_str).unwrap_or("");
    let key = narration_key(message_text);
    let time_skipped = created_at_ms.is_some_and(|created| created < since);
    let texts_contain = texts
        .iter()
        .any(|entry| entry.as_str() == Some(key.as_str()));
    let content_count = CONTENT_CHAR_RE.find_iter(&key).count();
    let show = !time_skipped && content_count >= 2 && !texts_contain;
    let mut mark_fields = Map::new();
    mark_fields.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    mark_fields.insert(
        "messageId".to_string(),
        Value::String(message_id.to_string()),
    );
    if show {
        mark_fields.insert(
            "deliveryId".to_string(),
            Value::String(delivery_id.to_string()),
        );
        mark_fields.insert("textKey".to_string(), Value::String(key.clone()));
    }
    voice_state(state_instance, "updatesMarkRead", mark_fields)?;
    Ok(json!({
        "eligible": true,
        "show": show,
        "key": if show { Value::String(key) } else { Value::Null },
    }))
}

fn memory_flow(op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert("op".to_string(), Value::String(format!("memoryFlow.{op}")));
    call_module(crate::memory_flow::run, &format!("memoryFlow.{op}"), fields)
}

fn op_memory_redacted_step(values: &[Value]) -> Result<Value, String> {
    let step = argument(values, 0)?.clone();
    let path = argument(values, 1)?.clone();
    let title = values.get(2).cloned().unwrap_or(Value::Null);
    let name = values.get(3).cloned().unwrap_or(Value::Null);
    let has_title = step.get("title").is_some();
    let has_name = step.get("name").is_some();
    let mut fields = Map::new();
    fields.insert("step".to_string(), step);
    fields.insert("path".to_string(), path);
    fields.insert("title".to_string(), title);
    fields.insert("name".to_string(), name);
    fields.insert("hasTitle".to_string(), Value::Bool(has_title));
    fields.insert("hasName".to_string(), Value::Bool(has_name));
    memory_flow("redactedStep", fields)
}

fn op_memory_redacted_message(values: &[Value]) -> Result<Value, String> {
    let message = argument(values, 0)?.clone();
    let text = argument(values, 1)?.clone();
    let redacted_steps = arg_array(values, 2)?;
    let trace_steps = message
        .get("trace")
        .and_then(|trace| trace.get("steps"))
        .and_then(Value::as_array);
    let mut preps: Vec<Value> = Vec::new();
    if let Some(steps) = trace_steps {
        if steps.len() != redacted_steps.len() {
            return Err(invalid());
        }
        for (index, step) in steps.iter().enumerate() {
            let tuple = redacted_steps[index].as_array().ok_or_else(invalid)?;
            let original = step.as_object().ok_or_else(invalid)?;
            preps.push(json!({
                "hasText": original.contains_key("text"),
                "text": tuple.first().cloned().unwrap_or(Value::Null),
                "hasCommand": original.contains_key("command"),
                "command": tuple.get(1).cloned().unwrap_or(Value::Null),
                "hasError": original.contains_key("error"),
                "error": tuple.get(2).cloned().unwrap_or(Value::Null),
            }));
        }
    } else if !redacted_steps.is_empty() {
        return Err(invalid());
    }
    let mut fields = Map::new();
    fields.insert("message".to_string(), message);
    fields.insert("text".to_string(), text);
    fields.insert("steps".to_string(), Value::Array(preps));
    memory_flow("redactedMessage", fields)
}

fn op_memory_learn_current(values: &[Value]) -> Result<Value, String> {
    let current = values.get(0).cloned().unwrap_or(Value::Null);
    let redacted_description = values.get(1).cloned().unwrap_or(Value::Null);
    let redacted_instructions = values.get(2).cloned().unwrap_or(Value::Null);
    let shown = if let Value::Object(current_map) = &current {
        let mut map = current_map.clone();
        map.insert("description".to_string(), redacted_description);
        map.insert("instructions".to_string(), redacted_instructions);
        Value::Object(map)
    } else {
        Value::Null
    };
    let problem = if let (Value::Object(current_map), Value::Object(shown_map)) = (&current, &shown)
    {
        let mut fields = Map::new();
        fields.insert(
            "currentDescription".to_string(),
            current_map
                .get("description")
                .cloned()
                .unwrap_or(Value::Null),
        );
        fields.insert(
            "currentInstructions".to_string(),
            current_map
                .get("instructions")
                .cloned()
                .unwrap_or(Value::Null),
        );
        fields.insert(
            "shownDescription".to_string(),
            shown_map.get("description").cloned().unwrap_or(Value::Null),
        );
        fields.insert(
            "shownInstructions".to_string(),
            shown_map
                .get("instructions")
                .cloned()
                .unwrap_or(Value::Null),
        );
        memory_flow("learnCurrentDecision", fields)?
            .as_str()
            .unwrap_or("")
            .to_string()
    } else {
        String::new()
    };
    Ok(json!({ "shown": shown, "problem": problem }))
}

fn op_memory_learn_capacity(values: &[Value]) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("userAsked".to_string(), Value::Bool(arg_bool(values, 0)));
    fields.insert("busy".to_string(), Value::Bool(arg_bool(values, 1)));
    fields.insert("hasSpare".to_string(), Value::Bool(arg_bool(values, 2)));
    fields.insert("stopping".to_string(), Value::Bool(arg_bool(values, 3)));
    let value = memory_flow("learnCapacity", fields)?;
    Ok(Value::Bool(value == Value::Bool(true)))
}

fn op_memory_skill_event_message(values: &[Value]) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("turnId".to_string(), argument(values, 0)?.clone());
    fields.insert("createdAt".to_string(), argument(values, 1)?.clone());
    fields.insert("event".to_string(), argument(values, 2)?.clone());
    fields.insert("text".to_string(), argument(values, 3)?.clone());
    memory_flow("skillEventMessage", fields)
}

fn op_memory_review_prompt(values: &[Value]) -> Result<Value, String> {
    let agent = argument(values, 0)?.clone();
    let base = argument(values, 1)?.clone();
    let redacted_texts = arg_array(values, 2)?;
    let memory_enabled = arg_bool(values, 3);
    let messages = argument(values, 4)?.clone();
    let skill_input = values.get(5).cloned().unwrap_or(Value::Null);
    let browsing = argument(values, 6)?.clone();
    let mut base_map = base.as_object().cloned().ok_or_else(invalid)?;
    let memories: Vec<Value> = if memory_enabled {
        let source = base
            .get("memories")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        source
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let mut map = entry.as_object().cloned().unwrap_or_default();
                let mut memory = map
                    .get("memory")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                memory.insert(
                    "text".to_string(),
                    redacted_texts
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new())),
                );
                map.insert("memory".to_string(), Value::Object(memory));
                Value::Object(map)
            })
            .collect()
    } else {
        Vec::new()
    };
    base_map.insert("memories".to_string(), Value::Array(memories));
    let mut fields = Map::new();
    fields.insert("agent".to_string(), agent);
    fields.insert("base".to_string(), Value::Object(base_map));
    fields.insert("messages".to_string(), messages);
    fields.insert("skillInput".to_string(), skill_input);
    fields.insert("browsing".to_string(), browsing);
    let prompt = memory_flow("reviewPrompt", fields)?;
    Ok(prompt)
}

fn memory_op(op: &str, input: &Map<String, Value>) -> Result<Value, String> {
    let values = args(input)?;
    match op {
        "mrs" => op_memory_redacted_step(values),
        "mrm" => op_memory_redacted_message(values),
        "mlc" => op_memory_learn_current(values),
        "mlp" => op_memory_learn_capacity(values),
        "msm" => op_memory_skill_event_message(values),
        "mrp" => op_memory_review_prompt(values),
        _ => Err(invalid()),
    }
}

fn live_op(op: &str, input: &Map<String, Value>) -> Result<Value, String> {
    let values = args(input)?;
    match op {
        "vnf" => op_voice_notification(values),
        "vsp" => op_voice_send_prepare(values),
        "vsf" => op_voice_send_failed(values),
        "vss" => op_voice_send_succeeded(values),
        "vnr" => op_voice_narration(values),
        _ => Err(invalid()),
    }
}

fn routine_op(op: &str, input: &Map<String, Value>) -> Result<Value, String> {
    let values = args(input)?;
    match op {
        "rts" => op_routine_state(values),
        "rtp" => op_routine_plan(values),
        "rtc" => op_routine_create(),
        "rtd" => op_routine_drop(values),
        _ => Err(invalid()),
    }
}

fn hosted_op(op: &str, input: &Map<String, Value>) -> Result<Value, String> {
    let values = args(input)?;
    match op {
        "hcr" => op_hosted_create(),
        "hdp" => op_hosted_drop(values),
        "htf" => op_hosted_tool_failure(values),
        "hap" => op_hosted_approval(values),
        "htr" => op_hosted_terminal_record(values),
        "hfa" => op_hosted_forget_agent(values),
        "hcl" => op_hosted_clear(values),
        "hrp" => op_hosted_restore_pending(values),
        "hfe" => op_hosted_flush_entries(values),
        "htc" => op_hosted_terminal_context(values),
        "hff" => op_hosted_finish_flush(values),
        "hhp" => op_hosted_has_pending(values),
        "hrc" => op_hosted_reconcile_contexts(values),
        "cme" => op_compaction_error(values),
        _ => Err(invalid()),
    }
}

fn incoming_exchange(item: &Value, sender_task_id: Option<&str>) -> Result<Value, String> {
    let sender = item.get("sender").ok_or_else(invalid)?;
    let sender_agent_id = item_text(sender, "agentId").ok_or_else(invalid)?;
    let recipient_agent_id = item_text(item, "recipientAgentId").ok_or_else(invalid)?;
    let message_id = item_text(item, "messageId").ok_or_else(invalid)?;
    let reply_to = match item.get("replyToMessageId") {
        Some(Value::String(text)) => Value::String(text.clone()),
        None | Some(Value::Null) => Value::Null,
        Some(_) => return Err(invalid()),
    };
    let mut exchange = Map::new();
    exchange.insert(
        "direction".to_string(),
        Value::String("incoming".to_string()),
    );
    exchange.insert(
        "messageId".to_string(),
        Value::String(message_id.to_string()),
    );
    exchange.insert(
        "senderAgentId".to_string(),
        Value::String(sender_agent_id.to_string()),
    );
    exchange.insert(
        "recipientAgentIds".to_string(),
        Value::Array(vec![Value::String(recipient_agent_id.to_string())]),
    );
    exchange.insert("replyToMessageId".to_string(), reply_to);
    exchange.insert("deliveries".to_string(), Value::Array(Vec::new()));
    if item.get("expectsReply") == Some(&Value::Bool(false)) {
        exchange.insert("expectsReply".to_string(), Value::Bool(false));
    }
    if let Some(task_id) = sender_task_id.filter(|text| !text.is_empty()) {
        exchange.insert(
            "senderTaskId".to_string(),
            Value::String(task_id.to_string()),
        );
    }
    Ok(Value::Object(exchange))
}

fn op_drain_start_messages(values: &[Value]) -> Result<Value, String> {
    let batch = arg_array(values, 0)?;
    let flags = arg_array(values, 1)?;
    let existing = arg_array(values, 2)?;
    let existing_ids: HashSet<&str> = existing
        .iter()
        .filter_map(|message| item_text(message, "id"))
        .collect();
    let mut messages = Vec::new();
    for (index, entry) in batch.iter().enumerate() {
        let item = entry.get("delivery").ok_or_else(invalid)?;
        let Some(id) = item_text(item, "id") else {
            continue;
        };
        if existing_ids.contains(id) {
            continue;
        }
        let sender = item.get("sender").ok_or_else(invalid)?;
        let kind = item_text(sender, "kind").unwrap_or("");
        let exchange = if kind == "agent" {
            incoming_exchange(item, entry.get("senderTaskId").and_then(Value::as_str))?
        } else {
            Value::Null
        };
        let flag = flags.get(index).and_then(Value::as_array);
        let welcome = flag.is_some_and(|values| arg_bool(values, 0));
        let resume = flag.is_some_and(|values| arg_bool(values, 1));
        messages.push(op_start_message(&[
            item.clone(),
            exchange,
            Value::Bool(welcome),
            Value::Bool(resume),
        ])?);
    }
    Ok(Value::Array(messages))
}

fn op_drain_turn_start_params(values: &[Value]) -> Result<Value, String> {
    let thread_id = arg_text(values, 0)?;
    let model = arg_text(values, 1)?;
    let effort = values.get(2).and_then(Value::as_str);
    let session_settings = values.get(3).cloned().unwrap_or_else(|| json!({}));
    let message_id = arg_text(values, 4)?;
    let client_turn_id = values.get(5).and_then(Value::as_str);
    let answer_optional = arg_bool(values, 6);
    let wake_after_commands = arg_bool(values, 7);
    let write_areas = values.get(8).cloned().unwrap_or_else(|| json!({}));
    let input = argument(values, 9)?.clone();
    let stop_note = values.get(10).cloned().unwrap_or(Value::Null);
    let cwd = argument(values, 11)?.clone();
    let runtime_roots = values.get(12).cloned().unwrap_or_else(|| json!([]));
    let approval_policy = values.get(13).cloned().unwrap_or(Value::Null);
    let sandbox_policy = values.get(14).cloned().unwrap_or(Value::Null);
    let service_tier = values.get(15).cloned().unwrap_or(Value::Null);
    let mut params = Map::new();
    params.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    params.insert("model".to_string(), Value::String(model.to_string()));
    if let Some(effort) = effort {
        params.insert("effort".to_string(), Value::String(effort.to_string()));
    }
    params.insert("sessionSettings".to_string(), session_settings);
    params.insert(
        "clientUserMessageId".to_string(),
        Value::String(message_id.to_string()),
    );
    if let Some(turn_id) = client_turn_id {
        params.insert(
            "clientTurnId".to_string(),
            Value::String(turn_id.to_string()),
        );
    }
    params.insert("answerOptional".to_string(), Value::Bool(answer_optional));
    params.insert(
        "wakeAfterCommands".to_string(),
        Value::Bool(wake_after_commands),
    );
    if let Value::Object(extra) = write_areas {
        for (key, value) in extra {
            params.insert(key, value);
        }
    }
    params.insert("input".to_string(), input);
    if let Value::Object(note) = stop_note {
        for (key, value) in note {
            params.insert(key, value);
        }
    }
    params.insert("cwd".to_string(), cwd);
    params.insert("runtimeWorkspaceRoots".to_string(), runtime_roots);
    params.insert("approvalPolicy".to_string(), approval_policy);
    params.insert(
        "approvalsReviewer".to_string(),
        Value::String("user".to_string()),
    );
    params.insert("sandboxPolicy".to_string(), sandbox_policy);
    if let Value::Object(tier) = service_tier {
        for (key, value) in tier {
            params.insert(key, value);
        }
    }
    Ok(Value::Object(params))
}

const TEXTS: &[&str] = &[
    "Native operation is unavailable.",
    "recoveringAgents",
    "settingsHoldHas",
    "providerTurnHolds",
    "reportedHoldMatches",
    "endpoint-reload",
    "reportedHoldSet",
    "A queued message waits.",
    "providers-not-ready",
    "provider-cli-replaced",
    "drainCallIncrement",
    "busyRetryStart",
    "busyRetryFinish",
    "busyRetryResume",
    "slotWaitersBeginWake",
    "slotWaitersEndWake",
    "scheduledDrains",
    "settingsHoldAcquire",
    "settingsHoldRelease",
    "reportedHoldDelete",
    "requeuedAtLimit",
    "DrainScheduler.endPlanContinuation",
    "delivery_reconciliation_pending",
    "DrainScheduler.startDelivery",
    "drainCallCount",
    "startingAdjust",
    "startAttemptNew",
    "startAttemptSet",
    "The channel was deleted before starting.",
    "The messaging thread was removed before starting.",
    "busyRetryDelete",
    "Could not save that the continuation recap was sent.",
    "history_handoff_cleanup_failed",
    "model-failover",
    "turn-start-timeout",
    "delivery_start_unconfirmed",
    "A message did not start.",
    "delivery_start_failed",
    "failed_request_answer_failed",
    "startAttemptMatches",
    "startAttemptForget",
    "settle-unstarted",
    "turnModelForTurn",
    "OpenBot could not keep why a run paused its routine.",
    "A routine that a run paused could not be turned on again.",
    "RoutineScheduler.receiveWebhook",
    "routine_delivery_failed",
    "RoutineScheduler.delete",
    "RoutineScheduler.stopRun",
    "A stopped routine run's turn did not stop.",
    "RoutineScheduler.test",
    "RoutineScheduler.runWithPayload",
    "instructionTruncated",
    "RoutineScheduler.resumePendingRuns",
    "routine_delivery_recovery_failed",
    "needs-attention",
    "routines-changed",
    "RoutineScheduler.processDue",
    "routine_scheduler_failed",
    "RoutineScheduler.enqueueHandoff",
    "Unable to create the routine handoff delivery.",
    "agents-changed",
    "Unable to create the routine delivery.",
    "routine.run-queued",
    "Could not continue open waits in the chat of their request.",
    "routine_event_record_failed",
    "LiveVoice.start",
    "voiceNameNormalize",
    "thread/realtime/start",
    "realtimeStartParams",
    "LiveVoice.stop",
    "turn-completed",
    "answeredTurnDelete",
    "LiveVoice.dispose",
    "Live voice gave its previous request again after new speech. The new speech is sent in its place.",
    "repeatedAskCheck",
    "Live voice gave the same request again without new speech. It is not sent again.",
    "summaryFallback",
    "Could not make a summary of an answer for live voice.",
    "thread/realtime/appendSpeech",
    "Live voice could not say an answer.",
    "Codex could not start live voice.",
    "thread/realtime/stop",
    "error.backend.contextCompactionIneffective",
    "ContextCompaction.request",
    "thread/compact/start",
    "context_compaction_failed",
    "turn/interrupt",
    "MemoryReview.turnEnded",
    "MemoryReview.chatCleared",
    "MemoryReview.threadClosed",
    "MemoryReview.forgetThread",
    "MemoryReview.cancel",
    "MemoryReview.saveSuggestion",
    "Could not show the saved skill in the chat.",
    "MemoryReview.dispose",
    "Could not review the agent's memories.",
    "Could not list the agent's skills for its memory review.",
    "Could not save the skill that the memory review found. The user can still agree in the chat.",
    "Could not show the memory review's changes.",
    "HostedSiteCoordinator.prepareApproval",
    "OpenBot could not identify this hosted site request.",
    "server_request_failed",
    "HostedSiteCoordinator.resolveApproval",
    "The user declined this hosted site change.",
    "The hosted site change could not be recorded.",
    "server_response_failed",
    "hosted_site_marker_persistence_failed",
    "OpenBot site hosting is unavailable.",
    "The hosted site was not found.",
    "number",
    "value",
    "flagHas",
    "flagAdd",
    "flagDelete",
    "drainingLanes",
    "settlingTurns",
    "active-turn",
    "sign-in",
    "usage-limit",
    "slotWaiters",
    "machine",
    "drain-running",
    "forgetAgent",
    "dispose",
    "routine",
    "failed",
    "starting",
    "interrupted",
    "agent",
    "localImage",
    "turn/start",
    "codex",
    "claude",
    "compaction",
    "recover",
    "resumed",
    "turnModelSet",
    "running",
    "providerName",
    "string",
    "thread/resume",
    "thread/start",
    "wait-turn",
    "usage_limit",
    "routine-check",
    "normal",
    "restore",
    "queued",
    "available",
    "break",
    "startingCount",
    "scheduled",
    "skippedReport",
    "created",
    "updated",
    "schedule",
    "unavailable",
    "started",
    "webhook",
    "cancelled",
    "deleted",
    "eventPayload",
    "create",
    "createWebhook",
    "updateWebhook",
    "missing",
    "update",
    "delete",
    "dueAction",
    "stale",
    "checkLimit",
    "handoff",
    "cancel",
    "succeed",
    "succeeded",
    "thread",
    "person",
    "voiceNameClip",
    "startBegin",
    "sessionCreate",
    "notification",
    "request",
    "relaySetup",
    "startMatches",
    "conversation",
    "queue-changed",
    "completed",
    "ignore",
    "error",
    "closed",
    "transcript",
    "append",
    "finish",
    "respondError",
    "emptyText",
    "abort",
    "answerSettled",
    "updatesList",
    "updatesDelete",
    "refused",
    "sessionRemove",
    "ended",
    "context",
    "cacheExpiry",
    "requested",
    "warning",
    "resetSkip",
    "resetCursor",
    "ready",
    "saved",
    "start",
    "automatic",
    "decline",
    "publish",
];

fn op_text(values: &[Value]) -> Result<Value, String> {
    let index = arg_number(values, 0)?;
    if index < 0.0 || index.fract() != 0.0 {
        return Err(invalid());
    }
    let index = index as usize;
    TEXTS
        .get(index)
        .map(|text| Value::String((*text).to_string()))
        .ok_or_else(invalid)
}

fn drain_op(op: &str, input: &Map<String, Value>) -> Result<Value, String> {
    let values = args(input)?;
    match op {
        "lnf" => op_lane_for(values),
        "lof" => op_lane_of(values),
        "owk" => op_owned_keys(values),
        "lks" => op_lane_keys(values),
        "lwo" => op_lane_owners(values),
        "dlp" => op_delivery_plan(values),
        "cmh" => op_compaction_holds(values),
        "lhd" => op_lane_hold(values),
        "ctl" => op_channel_turn_limit(values),
        "osn" => op_own_session(values),
        "trw" => op_task_report_waiting(values),
        "rhp" => op_report_hold_plan(values),
        "hlp" => op_hold_plan(values),
        "flm" => op_failure_limit(values),
        "fsp" => op_first_start_plan(values),
        "sts" => op_stalled_starts(values),
        "ssw" => op_stalled_start_wait(values),
        "ssd" => op_stalled_start_decision(values),
        "stm" => op_start_message(values),
        "mgh" => op_merge_handoff(values),
        "sfp" => op_start_failure_plan(values),
        "str" => op_start_reason(values),
        "srt" => op_service_tier(values),
        "dsm" => op_drain_start_messages(values),
        "dtp" => op_drain_turn_start_params(values),
        _ => Err(invalid()),
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = input
        .get("op")
        .and_then(Value::as_str)
        .and_then(|text| text.strip_prefix("schedulerVoiceLogic."))
        .ok_or_else(invalid)?;
    if op == "txt" {
        return value_result(op_text(args(input)?)?);
    }
    let value = drain_op(op, input).or_else(|error| {
        if error != invalid() {
            return Err(error);
        }
        routine_op(op, input).or_else(|error| {
            if error != invalid() {
                return Err(error);
            }
            memory_op(op, input).or_else(|error| {
                if error != invalid() {
                    return Err(error);
                }
                live_op(op, input).or_else(|error| {
                    if error != invalid() {
                        return Err(error);
                    }
                    hosted_op(op, input)
                })
            })
        })
    })?;
    value_result(value)
}
