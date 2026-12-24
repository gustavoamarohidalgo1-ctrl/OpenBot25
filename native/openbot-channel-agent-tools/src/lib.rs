use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn str_array(request: &Value, key: &str) -> Result<Vec<String>, String> {
    let values = request.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn ca_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn ca_op_channel_result(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let channel = record.get("channel").and_then(Value::as_object).cloned().unwrap_or_default();
    let agent_names = record.get("agentNames").and_then(Value::as_array).cloned().unwrap_or_default();
    let name_of = |id: &str| -> String {
        for pair in &agent_names {
            if let Some(items) = pair.as_array() {
                if items.len() == 2 && items[0].as_str() == Some(id) {
                    if let Some(name) = items[1].as_str() {
                        return name.to_string();
                    }
                }
            }
        }
        id.to_string()
    };
    let members: Vec<Value> = channel
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| {
                    let entry = member.as_object()?;
                    let agent_id = entry.get("agentId").and_then(Value::as_str)?;
                    let mut out = Map::new();
                    out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
                    out.insert("name".to_string(), Value::String(name_of(agent_id)));
                    Some(Value::Object(out))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".to_string(), channel.get("id").cloned().unwrap_or(Value::Null));
    out.insert("name".to_string(), channel.get("name").cloned().unwrap_or(Value::Null));
    out.insert("title".to_string(), channel.get("title").cloned().unwrap_or(Value::Null));
    out.insert(
        "instructions".to_string(),
        channel.get("instructions").cloned().unwrap_or(Value::Null),
    );
    out.insert("members".to_string(), Value::Array(members));
    out.insert(
        "leadAgentId".to_string(),
        channel.get("leadAgentId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "isolated".to_string(),
        Value::Bool(channel.get("isolated") == Some(&Value::Bool(true))),
    );
    out.insert(
        "icon".to_string(),
        match channel.get("icon") {
            Some(Value::String(text)) => Value::String(text.clone()),
            _ => Value::Null,
        },
    );
    out.insert(
        "hasImage".to_string(),
        Value::Bool(channel.get("imageUrl").map_or(false, |value| !value.is_null())),
    );
    out.insert(
        "archived".to_string(),
        channel.get("archived").cloned().unwrap_or(Value::Null),
    );
    ca_value_result(Value::Object(out))
}

fn ca_op_updated_draft(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let text_list = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
            .unwrap_or_default()
    };
    let flag_list = |key: &str| -> Vec<bool> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().map(|item| item == &Value::Bool(true)).collect())
            .unwrap_or_default()
    };
    let error_result = |message: String| {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(format!("error:{message}")));
        Ok(Value::Object(result))
    };
    let removed = text_list("removed");
    let kept: Vec<String> = text_list("storedMembers")
        .into_iter()
        .filter(|member| !removed.iter().any(|gone| gone == member))
        .collect();
    let added_raw = text_list("added");
    let available = flag_list("availableFlags");
    let unknown_messages = record
        .get("unknownMessages")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let filtered_added: Vec<String> = added_raw
        .iter()
        .enumerate()
        .filter(|(_index, id)| !removed.iter().any(|gone| gone == *id) && !kept.iter().any(|member| member == *id))
        .map(|(index, id)| {
            let _ = index;
            id.clone()
        })
        .collect();
    for id in &filtered_added {
        let position = added_raw.iter().position(|candidate| candidate == id).unwrap_or(usize::MAX);
        if !available.get(position).copied().unwrap_or(false) {
            let message = unknown_messages
                .get(position)
                .cloned()
                .unwrap_or_else(|| format!("Unknown agent: {id}"));
            return error_result(message);
        }
    }
    let mut members: Vec<String> = kept.clone();
    for id in &filtered_added {
        members.push(id.clone());
    }
    let limit = record.get("memberLimit").and_then(Value::as_i64).unwrap_or(0);
    if members.len() as i64 > limit {
        return error_result(format!("A channel has at most {limit} members."));
    }
    let has_explicit = record.get("leadExplicit") != Some(&Value::Null);
    let explicit = text_of("leadExplicit");
    let stored_lead = record.get("storedLead").and_then(Value::as_str).map(|text| text.to_string());
    let lead: Option<String> = if has_explicit && record.get("leadHasExplicit") == Some(&Value::Bool(true)) {
        Some(explicit)
    } else if let Some(stored) = &stored_lead {
        if removed.iter().any(|gone| gone == stored) {
            None
        } else {
            Some(stored.clone())
        }
    } else {
        None
    };
    if let Some(lead_id) = &lead {
        if !members.iter().any(|member| member == lead_id) {
            return error_result("leadAgentId must be a member of the channel after this change.".to_string());
        }
    }
    let pick_text = |key: &str, fallback: &str| -> String {
        match record.get(key).and_then(Value::as_str) {
            Some(text) => text.to_string(),
            None => fallback.to_string(),
        }
    };
    let mut out = Map::new();
    out.insert(
        "name".to_string(),
        Value::String(pick_text("argName", &text_of("storedName"))),
    );
    out.insert(
        "title".to_string(),
        Value::String(pick_text("argTitle", &text_of("storedTitle"))),
    );
    out.insert(
        "instructions".to_string(),
        Value::String(pick_text("argInstructions", &text_of("storedInstructions"))),
    );
    out.insert(
        "members".to_string(),
        Value::Array(
            members
                .into_iter()
                .map(|id| {
                    let mut member = Map::new();
                    member.insert("agentId".to_string(), Value::String(id));
                    Value::Object(member)
                })
                .collect(),
        ),
    );
    out.insert(
        "leadAgentId".to_string(),
        lead.map(Value::String).unwrap_or(Value::Null),
    );
    if record.get("isolated").map_or(false, |value| !value.is_null()) {
        out.insert(
            "isolated".to_string(),
            record.get("isolated").cloned().unwrap_or(Value::Null),
        );
    }
    if record.get("iconPresent") == Some(&Value::Bool(true)) {
        out.insert("icon".to_string(), Value::String(text_of("iconValue")));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "updatedChannelDraft" => ca_op_updated_draft(&request),
        "channelResult" => ca_op_channel_result(&request),
        "createdChannelId" => {
            let key = request.get("key").and_then(Value::as_str).ok_or_else(invalid)?;
            let mut hasher = Sha256::new();
            hasher.update(format!("create_channel:{key}").as_bytes());
            let hex: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
            let value = format!(
                "{}-{}-8{}-a{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[13..16],
                &hex[17..20],
                &hex[20..32]
            );
            string_result(&value)
        }
        "createdLead" => {
            let members = str_array(&request, "members")?;
            let explicit = request.get("explicitLead").and_then(Value::as_str);
            let lead: Option<String> = match explicit {
                Some(value) => Some(value.to_string()),
                None => members.first().cloned(),
            };
            let valid = lead.as_ref().is_none_or(|value| members.contains(value));
            let mut result = Map::new();
            result.insert("lead".to_string(), lead.map_or(Value::Null, Value::String));
            result.insert("valid".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        "updatedMembers" => {
            let stored = str_array(&request, "storedMembers")?;
            let removed = str_array(&request, "removed")?;
            let added_in = str_array(&request, "added")?;
            let kept: Vec<String> = stored.iter().filter(|id| !removed.contains(id)).cloned().collect();
            let added: Vec<String> = added_in
                .iter()
                .filter(|id| !removed.contains(id) && !kept.contains(id))
                .cloned()
                .collect();
            let mut members = kept;
            members.extend(added.iter().cloned());
            let mut result = Map::new();
            result.insert(
                "members".to_string(),
                Value::Array(members.iter().cloned().map(Value::String).collect()),
            );
            result.insert(
                "added".to_string(),
                Value::Array(added.iter().cloned().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "leadAfterUpdate" => {
            let has_explicit = request.get("hasExplicit").and_then(Value::as_bool).unwrap_or(false);
            let explicit = request.get("explicitLead").and_then(Value::as_str);
            let stored_lead = request.get("storedLead").and_then(Value::as_str);
            let removed = str_array(&request, "removed")?;
            let members = str_array(&request, "members")?;
            let lead: Option<String> = if has_explicit {
                explicit.map(str::to_string)
            } else {
                match stored_lead {
                    Some(value) if !removed.iter().any(|id| id == value) => Some(value.to_string()),
                    _ => None,
                }
            };
            let valid = lead.as_ref().is_none_or(|value| members.contains(value));
            let mut result = Map::new();
            result.insert("lead".to_string(), lead.map_or(Value::Null, Value::String));
            result.insert("valid".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        "memberCountExceeded" => {
            let count = request.get("count").and_then(Value::as_u64).ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(count > limit));
            Ok(Value::Object(result))
        }
        "iconPresent" => {
            let has = request.get("hasIcon").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(has));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_agent_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_agent_tools_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
