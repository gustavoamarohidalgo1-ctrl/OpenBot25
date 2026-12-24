use super::{ServiceState, invalid, object, text_field};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

type Input = Map<String, Value>;

fn flag(input: &Input, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn nullable<'a>(input: &'a Input, key: &str) -> Result<Option<&'a str>, String> {
    match input.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        _ => Err(invalid()),
    }
}

fn list<'a>(input: &'a Input, key: &str) -> Result<&'a [Value], String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

fn stop_holds(state: &ServiceState, input: &Input, turn: &str) -> Result<bool, String> {
    let agent = text_field(input, "agentId")?;
    let (stopped, key) = match nullable(input, "taskId")? {
        Some(task) => (
            nullable(input, "taskStoppedTurnId")?,
            format!("{agent}\0{task}"),
        ),
        None => (
            state.stopped_turns.get(agent).map(String::as_str),
            agent.to_string(),
        ),
    };
    Ok(stopped == Some(turn) && state.failed_stops.get(&key).map(String::as_str) != Some(turn))
}

fn steer(state: &mut ServiceState, input: &Input) -> Result<Value, String> {
    let explain = flag(input, "explain")?;
    let steers = text_field(input, "mode")? == "steer";
    let facts = object(input.get("facts").ok_or_else(invalid)?)?;
    let observed = |key: &str| facts.get(key).and_then(Value::as_bool);
    let queued = |reason: Option<&str>, fallback: Option<&str>| {
        json!({
            "action": "queue",
            "reason": reason,
            "fallback": fallback.filter(|_| explain && steers)
        })
    };
    let Some(turn) = nullable(input, "turnId")? else {
        if explain
            && steers
            && let Some(thread) = nullable(input, "threadId")?.filter(|id| !id.is_empty())
        {
            match observed("lane") {
                None => return Ok(json!({"probe": "lane", "turnId": ""})),
                Some(true) => {
                    let pending = json!({
                        "agentId": text_field(input, "agentId")?,
                        "taskId": nullable(input, "taskId")?,
                        "threadId": thread
                    });
                    state
                        .steers_after_turn_start
                        .insert(text_field(input, "deliveryId")?.to_string(), pending);
                }
                Some(false) => {}
            }
        }
        return Ok(queued(None, None));
    };
    if turn.is_empty() || stop_holds(state, input, turn)? {
        return Ok(queued(None, None));
    }
    let probe = |key: &str| json!({"probe": key, "turnId": turn});
    match observed("provider") {
        None => return Ok(probe("provider")),
        Some(false) => {
            return Ok(queued(
                Some("provider-unsupported"),
                Some("provider-unsupported"),
            ));
        }
        Some(true) => {}
    }
    match observed("routine") {
        None => return Ok(probe("routine")),
        Some(true) => return Ok(queued(Some("routine-run"), Some("steer-failed"))),
        Some(false) => {}
    }
    if !steers {
        return Ok(queued(Some("recipient-queues"), None));
    }
    if explain && !flag(input, "answersQuestion")? {
        match observed("request") {
            None => return Ok(probe("request")),
            Some(true) => return Ok(queued(Some("recipient-queues"), Some("steer-failed"))),
            Some(false) => {}
        }
    }
    Ok(json!({"action": "steer", "turnId": turn}))
}

fn take_steers(state: &mut ServiceState, input: &Input) -> Result<Value, String> {
    let agent = text_field(input, "agentId")?;
    let thread = text_field(input, "threadId")?;
    let mut ready = HashMap::new();
    for item in list(input, "deliveries")? {
        let row = object(item)?;
        let queued = nullable(row, "status")? == Some("queued") && !flag(row, "fallback")?;
        ready.insert(text_field(row, "deliveryId")?, queued);
    }
    let mut waiting = Vec::new();
    state
        .steers_after_turn_start
        .retain(|id, pending| match ready.get(id.as_str()) {
            Some(false) => false,
            Some(true) if pending["agentId"] == agent && pending["threadId"] == thread => {
                waiting.push(json!({"deliveryId": id, "taskId": pending["taskId"]}));
                false
            }
            _ => true,
        });
    Ok(Value::Array(waiting))
}

fn skip_welcome(state: &mut ServiceState, input: &Input) -> Result<Value, String> {
    if text_field(input, "status")? == "queued" {
        return Ok(json!({"action": "cancel"}));
    }
    let turn = nullable(input, "turnId")?.or(nullable(input, "startedTurnId")?);
    if let Some(turn) = turn.filter(|turn| !turn.is_empty()) {
        return Ok(json!({"action": "interrupt", "turnId": turn}));
    }
    state
        .welcome_skips
        .insert(text_field(input, "agentId")?.to_string(), true);
    Ok(json!({"action": "defer"}))
}

fn unsaved_turns(state: &ServiceState, input: &Input) -> Result<Value, String> {
    let queued = list(input, "queuedIds")?
        .iter()
        .map(|id| id.as_str().ok_or_else(invalid))
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");
    let mut turns = Vec::new();
    for item in list(input, "running")? {
        let row = object(item)?;
        let turn = text_field(row, "turnId")?;
        let previous = state.unsaved_turn_ends.get(turn);
        if previous != Some(&queued) && (previous.is_some() || flag(row, "ended")?) {
            turns.push(turn);
        }
    }
    Ok(json!({"queued": queued, "turnIds": turns}))
}

fn provider_status(state: &mut ServiceState, input: &Input) -> Result<Value, String> {
    let mut current = IndexMap::new();
    for entry in list(input, "providers")? {
        let provider = object(entry)?;
        if text_field(provider, "state")? == "sign-in-required" {
            current.insert(text_field(provider, "id")?.to_owned(), true);
        }
    }
    let previous = std::mem::replace(&mut state.sign_in_providers, current);
    let resumed: Vec<_> = previous.keys()
        .filter(|id| !state.sign_in_providers.contains_key(*id))
        .collect();
    let changed: Vec<_> = state.sign_in_providers.keys()
        .filter(|id| !previous.contains_key(*id))
        .chain(resumed.iter().copied())
        .collect();
    Ok(json!({"changed": changed, "resumed": resumed}))
}

fn active_work(input: &Input) -> Result<Value, String> {
    let mut active = flag(input, "agentTurn")?;
    let mut queued = false;
    let mut draining = false;
    for entry in list(input, "agents")? {
        let agent = object(entry)?;
        let started = flag(agent, "started")?;
        let runnable = flag(agent, "queued")? && !flag(agent, "waiting")?;
        active |= started;
        queued |= runnable;
        draining |= flag(agent, "draining")? && (started || runnable || flag(agent, "working")?);
    }
    let work = [
        ("agent-turn", active),
        ("queued-delivery", queued),
        ("drain-task", draining),
        ("routine-run", flag(input, "routine")? || flag(input, "channelRoutine")?),
        ("channel-work", flag(input, "channel")?),
        ("provider-process", flag(input, "provider")?),
        ("open-question", flag(input, "question")?),
    ];
    Ok(Value::Array(work.into_iter()
        .filter(|(_, present)| *present)
        .map(|(reason, _)| Value::from(reason))
        .collect()))
}

fn begin_pool_read(state: &mut ServiceState, input: &Input) -> Result<Value, String> {
    let provider = text_field(input, "provider")?;
    let now = input
        .get("now")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let interval = input
        .get("interval")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let last = state.pool_reads.get(provider).copied().unwrap_or(0);
    if state.pool_reading.contains_key(provider) || now.saturating_sub(last) < interval {
        return Ok(Value::Bool(false));
    }
    state.pool_reads.insert(provider.to_string(), now);
    state.pool_reading.insert(provider.to_string(), true);
    Ok(Value::Bool(true))
}

fn retain_latest<T>(entries: &mut IndexMap<String, T>, limit: usize) {
    let excess = entries.len().saturating_sub(limit);
    if excess > 0 {
        drop(entries.drain(..excess));
    }
}

pub(super) fn run(
    operation: &str,
    state: &mut ServiceState,
    input: &Input,
) -> Result<Value, String> {
    match operation {
        "agentService.dispatch.providerStatus" => provider_status(state, input),
        "agentService.dispatch.activeWork" => active_work(input),
        "agentService.dispatch.steer" => steer(state, input),
        "agentService.dispatch.steerIds" => Ok(json!(
            state.steers_after_turn_start.keys().collect::<Vec<_>>()
        )),
        "agentService.dispatch.takeSteers" => take_steers(state, input),
        "agentService.dispatch.stopHolds" => Ok(Value::Bool(stop_holds(
            state,
            input,
            text_field(input, "turnId")?,
        )?)),
        "agentService.dispatch.skipWelcome" => skip_welcome(state, input),
        "agentService.dispatch.takeWelcome" => {
            let matching = nullable(input, "ownThreadId")? == Some(text_field(input, "threadId")?);
            Ok(Value::Bool(
                matching
                    && state
                        .welcome_skips
                        .shift_remove(text_field(input, "agentId")?)
                        .is_some(),
            ))
        }
        "agentService.dispatch.unsavedTurns" => unsaved_turns(state, input),
        "agentService.dispatch.beginTaskSettlement" => {
            let id = text_field(input, "agentId")?;
            Ok(Value::Bool(
                state
                    .settling_stale_task_turns
                    .insert(id.to_string(), true)
                    .is_none(),
            ))
        }
        "agentService.dispatch.beginPoolRead" => begin_pool_read(state, input),
        "agentService.dispatch.noteChrome" => {
            let ids = list(input, "deliveryIds")?
                .iter()
                .map(|id| id.as_str().ok_or_else(invalid))
                .collect::<Result<Vec<_>, _>>()?;
            state
                .from_chrome
                .extend(ids.into_iter().map(|id| (id.to_string(), true)));
            retain_latest(&mut state.from_chrome, 200);
            Ok(Value::Null)
        }
        "agentService.dispatch.noteVoice" => {
            let id = text_field(input, "deliveryId")?;
            let value = input.get("value").ok_or_else(invalid)?;
            state
                .live_voice_relayed
                .insert(id.to_string(), value.clone());
            retain_latest(&mut state.live_voice_relayed, 50);
            Ok(Value::Null)
        }
        _ => Err(invalid()),
    }
}
