use serde_json::{Value, json};
use std::collections::HashSet;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    request.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn flag(request: &Value, key: &str) -> Result<bool, String> {
    request
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(invalid)
}

fn ids<'a>(request: &'a Value, key: &str) -> Result<Vec<&'a str>, String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_str().ok_or_else(invalid))
        .collect()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn edit_plan(request: &Value) -> Result<Value, String> {
    let action = text(request, "action")?;
    if !matches!(action, "begin" | "retain-attachments" | "save" | "cancel") {
        return Err(invalid());
    }
    let finished = match request.get("finished") {
        Some(Value::Null) | None => None,
        Some(Value::String(value)) if matches!(value.as_str(), "save" | "cancel") => {
            Some(value.as_str())
        }
        _ => return Err(invalid()),
    };
    let outcome = match (finished, action) {
        (None, _) => "apply",
        (Some(_), "begin" | "retain-attachments") => "finished",
        (Some("save"), "save") => "verifySave",
        (Some("cancel"), "cancel") => "replay",
        (Some("cancel"), _) => "cancelled",
        (Some("save"), _) => "saved",
        _ => return Err(invalid()),
    };
    Ok(json!({
        "outcome": outcome,
        "discardDrafts": finished.is_some() && action == "save"
    }))
}

fn lane_order(request: &Value) -> Result<Value, String> {
    let lane: HashSet<_> = ids(request, "lane")?.into_iter().collect();
    let requested_list = ids(request, "requested")?;
    let requested: HashSet<_> = requested_list.iter().copied().collect();
    let held: HashSet<_> = ids(request, "editing")?.into_iter().collect();
    let mut order = ids(request, "queue")?;
    if !requested.is_subset(&lane) || lane.difference(&requested).any(|id| !held.contains(id)) {
        return Ok(Value::Null);
    }
    let positions = order.iter_mut().filter(|id| requested.contains(**id));
    for (slot, id) in positions.zip(requested_list) {
        *slot = id;
    }
    Ok(json!(order))
}

fn steer_route(request: &Value) -> Result<Value, String> {
    let expected = text(request, "expectedTurnId")?;
    let active = match request.get("activeTurnId") {
        Some(Value::Null) | None => None,
        Some(Value::String(id)) => Some(id.as_str()),
        _ => return Err(invalid()),
    };
    let active_routine = match request.get("activeSessionIsRoutine") {
        Some(Value::Null) | None => None,
        Some(Value::Bool(value)) => Some(*value),
        _ => return Err(invalid()),
    };
    let route = if expected.is_empty() || active != Some(expected) {
        "turnChanged"
    } else if flag(request, "hasRoutineSession")? && active_routine != Some(false) {
        "routine"
    } else if flag(request, "hasTaskThread")? {
        "task"
    } else {
        "agent"
    };
    Ok(Value::String(route.to_string()))
}

fn steer_delivery(request: &Value) -> Result<Value, String> {
    let owner = text(request, "agentId")?;
    let outcome = if flag(request, "channelAssignment")? {
        "channel"
    } else if request.get("recipientAgentId").and_then(Value::as_str) == Some(owner)
        && request.get("status").and_then(Value::as_str) == Some("queued")
    {
        "queued"
    } else {
        "unavailable"
    };
    Ok(Value::String(outcome.to_string()))
}

fn note_kind(provider: &str, sender_kind: &str, slash: bool) -> &'static str {
    if matches!(provider, "claude" | "grok") {
        "none"
    } else if sender_kind == "user" {
        if slash { "none" } else { "user" }
    } else if sender_kind == "agent" {
        "teammate"
    } else {
        "none"
    }
}

fn steer_plan(request: &Value) -> Result<Value, String> {
    if flag(request, "routineTurn")? {
        return Ok(json!({ "fallback": "steer-failed" }));
    }
    if !flag(request, "supported")? {
        return Ok(json!({ "fallback": "provider-unsupported" }));
    }
    let provider = text(request, "provider")?;
    let sender = text(request, "senderKind")?;
    let wait = match (provider, flag(request, "busyModeSteer")?, sender) {
        ("claude", true, "user") => "ifAskingUser",
        ("claude", true, _) => "always",
        _ => "never",
    };
    Ok(json!({
        "fallback": null,
        "wait": wait,
        "framedAsUser": provider == "claude",
        "note": note_kind(provider, sender, flag(request, "slash")?)
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = text(&request, "op")?;
    let value = match op {
        "queueControlsState.editPlan" => edit_plan(&request)?,
        "queueControlsState.laneOrder" => lane_order(&request)?,
        "queueControlsState.steerRoute" => steer_route(&request)?,
        "queueControlsState.steerDelivery" => steer_delivery(&request)?,
        "queueControlsState.steerPlan" => steer_plan(&request)?,
        "queueControlsState.steerNoteKind" => Value::String(
            note_kind(
                text(&request, "provider")?,
                text(&request, "senderKind")?,
                flag(&request, "slash")?,
            )
            .to_string(),
        ),
        _ => return Err(invalid()),
    };
    value_result(value)
}
