use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn string_list(record: &Map<String, Value>, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn members_decision(stored_ids: &[String], removed: &[String], added: &[String]) -> Value {
    let kept: Vec<String> = stored_ids
        .iter()
        .filter(|id| !removed.iter().any(|gone| gone == *id))
        .cloned()
        .collect();
    let mut added_kept: Vec<String> = Vec::new();
    for id in added {
        if !removed.iter().any(|gone| gone == id) && !kept.iter().any(|existing| existing == id) {
            added_kept.push(id.clone());
        }
    }
    let mut out = Map::new();
    out.insert(
        "keptIds".to_string(),
        Value::Array(kept.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert(
        "addedIds".to_string(),
        Value::Array(added_kept.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    Value::Object(out)
}

fn lead_decision(
    has_explicit: bool,
    explicit_lead: Option<&str>,
    stored_lead: Option<&str>,
    removed: &[String],
    member_ids: &[String],
) -> Value {
    let lead: Option<String> = if has_explicit {
        explicit_lead.map(|text| text.to_string())
    } else {
        match stored_lead {
            Some(lead) if removed.iter().any(|gone| gone == lead) => None,
            other => other.map(|text| text.to_string()),
        }
    };
    let valid = match &lead {
        None => true,
        Some(value) => member_ids.iter().any(|member| member == value),
    };
    let mut out = Map::new();
    out.insert(
        "lead".to_string(),
        match lead {
            Some(text) => Value::String(text),
            None => Value::Null,
        },
    );
    out.insert("valid".to_string(), Value::Bool(valid));
    Value::Object(out)
}

fn draft_error(message: String) -> Value {
    serde_json::json!({ "decision": "error", "message": message })
}

fn draft_decision(decision: &str) -> Value {
    serde_json::json!({ "decision": decision })
}

fn required_bool(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    record
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn optional_string(record: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match record.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_number(record: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match record.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number.as_f64().map(Some).ok_or_else(|| "invalidRequest".to_string()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn draft_change(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let tool = record
        .get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let instructions = optional_string(record, "instructions")?;
    let instructions_length = optional_number(record, "instructionsLength")?;
    let agent_id = optional_string(record, "agentId")?;
    let member_ids: Vec<String> = match record.get("memberIds") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(|| "invalidRequest".to_string()))
            .collect::<Result<_, _>>()?,
        _ => return Err("invalidRequest".to_string()),
    };
    let agent_exists = required_bool(record, "agentExists")?;
    let agent_name = optional_string(record, "agentName")?.unwrap_or_default();
    let member_count = optional_number(record, "memberCount")?.ok_or_else(|| "invalidRequest".to_string())?;
    let caller_agent_id = optional_string(record, "callerAgentId")?.unwrap_or_default();
    let work_owner = required_bool(record, "workOwner")?;
    let description_limit = optional_number(record, "agentDescriptionLimit")?.ok_or_else(|| "invalidRequest".to_string())?;
    let host_agents_limit = optional_number(record, "hostAgentsLimit")?.ok_or_else(|| "invalidRequest".to_string())?;
    let chat_rank = optional_number(record, "chatRank")?.ok_or_else(|| "invalidRequest".to_string())?;
    let level_rank = optional_number(record, "levelRank")?;
    let level_is_none = match record.get("levelIsNone") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(flag)) => Some(*flag),
        _ => return Err("invalidRequest".to_string()),
    };
    if tool == "channel_set_instructions" {
        if let (Some(_), Some(length)) = (&instructions, instructions_length)
            && length <= description_limit
        {
            return Ok(draft_decision("instructions"));
        }
        return Ok(draft_error(format!(
            "Provide instructions of at most {} characters.",
            description_limit as u64
        )));
    }
    let Some(agent_id) = agent_id.filter(|value| !value.is_empty()) else {
        return Ok(draft_error("Provide the agentId of the member.".to_string()));
    };
    let name = if agent_name.is_empty() {
        agent_id.clone()
    } else {
        agent_name
    };
    if tool == "channel_add_member" {
        if member_ids.iter().any(|id| id == &agent_id) {
            return Ok(draft_error(format!(
                "{name} is already a member of this channel."
            )));
        }
        if !agent_exists {
            return Ok(draft_error(
                "No agent has that id. Get the id from openbot.list_agents.".to_string(),
            ));
        }
        let Some(rank) = level_rank else {
            return Ok(draft_decision("needsLevel"));
        };
        if rank < chat_rank {
            return Ok(draft_error(format!(
                "The person who asked cannot chat with {name}, so it stays out."
            )));
        }
        if member_count >= host_agents_limit {
            return Ok(draft_error(format!(
                "A channel has at most {} members.",
                host_agents_limit as u64
            )));
        }
        return Ok(draft_decision("add"));
    }
    if tool != "channel_remove_member" {
        return Ok(draft_error("Unknown channel tool.".to_string()));
    }
    if !member_ids.iter().any(|id| id == &agent_id) {
        return Ok(draft_error(format!(
            "{name} is not a member of this channel."
        )));
    }
    let Some(is_none) = level_is_none else {
        return Ok(draft_decision("needsLevel"));
    };
    if is_none {
        return Ok(draft_error(format!(
            "{name} is not a member of this channel."
        )));
    }
    if agent_id == caller_agent_id {
        return Ok(draft_error(
            "You cannot remove yourself. Ask a person to do it.".to_string(),
        ));
    }
    if work_owner {
        return Ok(draft_error(format!(
            "{name} owns the work that this task is part of. Ask a person to remove {name} after it ends."
        )));
    }
    Ok(draft_decision("remove"))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "draftChange" => draft_change(&request),
        "channelMembersAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(members_decision(
                &string_list(input, "storedIds"),
                &string_list(input, "removed"),
                &string_list(input, "added"),
            ))
        }
        "channelLeadAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let has_explicit = input.get("hasExplicit").and_then(Value::as_bool).unwrap_or(false);
            let explicit_lead = input.get("explicitLead").and_then(Value::as_str);
            let stored_lead = input.get("storedLead").and_then(Value::as_str);
            value_result(lead_decision(
                has_explicit,
                explicit_lead,
                stored_lead,
                &string_list(input, "removed"),
                &string_list(input, "memberIds"),
            ))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_draft_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_draft_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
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
