use serde_json::{Value, json};
use std::collections::HashSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    request.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn flag(request: &Value, key: &str) -> Result<bool, String> {
    request.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn ids<'a>(request: &'a Value, key: &str) -> Result<Vec<&'a str>, String> {
    request[key]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_str().ok_or_else(invalid))
        .collect()
}

fn edit_plan(request: &Value) -> Result<Value, String> {
    let action = text(request, "action")?;
    if !matches!(action, "begin" | "retain-attachments" | "save" | "cancel") {
        return Err(invalid());
    }
    let finished = match request.get("finished") {
        Some(Value::Null) => None,
        Some(Value::String(value)) if matches!(value.as_str(), "save" | "cancel") => Some(value.as_str()),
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
        return Ok(json!({ "order": null }));
    }
    let positions = order.iter_mut().filter(|id| requested.contains(**id));
    for (slot, id) in positions.zip(requested_list) {
        *slot = id;
    }
    Ok(json!({ "order": order }))
}

fn steer_route(request: &Value) -> Result<Value, String> {
    let expected = text(request, "expectedTurnId")?;
    let active = match request.get("activeTurnId") {
        Some(Value::Null) => None,
        Some(Value::String(id)) => Some(id.as_str()),
        _ => return Err(invalid()),
    };
    let active_routine = match request.get("activeSessionIsRoutine") {
        Some(Value::Null) => None,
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
    Ok(json!({ "route": route }))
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
    Ok(json!({ "outcome": outcome }))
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

fn run(request: Value) -> Result<Value, String> {
    match text(&request, "op")? {
        "editPlan" => edit_plan(&request),
        "laneOrder" => lane_order(&request),
        "steerRoute" => steer_route(&request),
        "steerDelivery" => steer_delivery(&request),
        "steerPlan" => steer_plan(&request),
        "steerNoteKind" => Ok(json!({
            "kind": note_kind(
                text(&request, "provider")?,
                text(&request, "senderKind")?,
                flag(&request, "slash")?
            )
        })),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_queue_controls_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_queue_controls_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
