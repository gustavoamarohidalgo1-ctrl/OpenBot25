use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_limit(limits: &Map<String, Value>, field: &str) -> Result<usize, String> {
    let limit = match limits.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if limit < 0 {
        return Err(invalid());
    }
    Ok(limit as usize)
}

fn required_limits(request: &Value) -> Result<Map<String, Value>, String> {
    match request.get("limits") {
        Some(Value::Object(limits)) => Ok(limits.clone()),
        _ => Err(invalid()),
    }
}

fn slice_text(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn optional_string(record: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn compact_question_op(request: &Value) -> Result<Value, String> {
    let limits = required_limits(request)?;
    let header_limit = required_limit(&limits, "header")?;
    let text_limit = required_limit(&limits, "text")?;
    let description_limit = required_limit(&limits, "description")?;
    let question = match request.get("question") {
        Some(Value::Object(record)) => record,
        _ => return Err(invalid()),
    };
    let id = match question.get("id") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let header = match question.get("header") {
        Some(Value::String(text)) => slice_text(text, header_limit),
        _ => return Err(invalid()),
    };
    let question_text = match question.get("question") {
        Some(Value::String(text)) => slice_text(text, text_limit),
        _ => return Err(invalid()),
    };
    let is_secret = match question.get("isSecret") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let mut result = Map::new();
    result.insert("id".to_string(), Value::String(id));
    result.insert("header".to_string(), Value::String(header));
    result.insert("question".to_string(), Value::String(question_text));
    match question.get("detail") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => {}
        Some(Value::String(detail)) => {
            if !detail.is_empty() {
                result.insert("detail".to_string(), Value::String(slice_text(detail, text_limit)));
            }
        }
        Some(Value::Number(number)) => {
            if number.as_f64() != Some(0.0) {
                return Err(invalid());
            }
        }
        Some(_) => return Err(invalid()),
    }
    result.insert("isSecret".to_string(), Value::Bool(is_secret));
    match question.get("options") {
        None | Some(Value::Null) => {
            result.insert("options".to_string(), Value::Null);
        }
        Some(Value::Array(options)) => {
            let mut mapped: Vec<Value> = Vec::new();
            for option in options {
                let Value::Object(record) = option else {
                    return Err(invalid());
                };
                let label = match record.get("label") {
                    Some(Value::String(text)) => text.clone(),
                    _ => return Err(invalid()),
                };
                let description = match record.get("description") {
                    Some(Value::String(text)) => slice_text(text, description_limit),
                    _ => return Err(invalid()),
                };
                let mut entry = Map::new();
                entry.insert("label".to_string(), Value::String(label));
                entry.insert("description".to_string(), Value::String(description));
                mapped.push(Value::Object(entry));
            }
            result.insert("options".to_string(), Value::Array(mapped));
        }
        Some(_) => return Err(invalid()),
    }
    match question.get("multiSelect") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => {
            result.insert("multiSelect".to_string(), Value::Bool(true));
        }
        Some(_) => return Err(invalid()),
    }
    let mut output = Map::new();
    output.insert("question".to_string(), Value::Object(result));
    Ok(Value::Object(output))
}

fn sliced_paths(record: &Map<String, Value>, field: &str, paths_limit: usize, text_limit: usize) -> Result<Vec<String>, String> {
    let paths = match record.get(field) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut result: Vec<String> = Vec::new();
    for path in paths.iter().take(paths_limit) {
        match path {
            Value::String(text) => result.push(slice_text(text, text_limit)),
            _ => return Err(invalid()),
        }
    }
    Ok(result)
}

fn paths_truncated(record: &Map<String, Value>, field: &str, paths_limit: usize, text_limit: usize) -> Result<bool, String> {
    let paths = match record.get(field) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    if paths.len() > paths_limit {
        return Ok(true);
    }
    for path in paths {
        match path {
            Value::String(text) => {
                if text.chars().count() > text_limit {
                    return Ok(true);
                }
            }
            _ => return Err(invalid()),
        }
    }
    Ok(false)
}

fn compact_approval_op(request: &Value) -> Result<Value, String> {
    let limits = required_limits(request)?;
    let text_limit = required_limit(&limits, "text")?;
    let paths_limit = required_limit(&limits, "paths")?;
    let approval = match request.get("approval") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let text_fields = ["command", "cwd", "reason", "grantRoot"];
    let mut values: Vec<Option<String>> = Vec::new();
    let mut truncated = false;
    for field in text_fields {
        let value = optional_string(&approval, field)?;
        if let Some(text) = &value && text.chars().count() > text_limit {
            truncated = true;
        }
        values.push(value);
    }
    let mut new_permissions = Value::Null;
    match approval.get("permissions") {
        None | Some(Value::Null) => {}
        Some(Value::Object(permissions)) => {
            let file_system = match permissions.get("fileSystem") {
                Some(Value::Object(record)) => record,
                _ => return Err(invalid()),
            };
            if paths_truncated(file_system, "read", paths_limit, text_limit)?
                || paths_truncated(file_system, "write", paths_limit, text_limit)?
            {
                truncated = true;
            }
            let read = sliced_paths(file_system, "read", paths_limit, text_limit)?;
            let write = sliced_paths(file_system, "write", paths_limit, text_limit)?;
            let mut new_fs = Map::new();
            new_fs.insert(
                "read".to_string(),
                Value::Array(read.into_iter().map(Value::String).collect()),
            );
            new_fs.insert(
                "write".to_string(),
                Value::Array(write.into_iter().map(Value::String).collect()),
            );
            let mut updated = Map::new();
            updated.insert("fileSystem".to_string(), Value::Object(new_fs));
            if let Some(network) = permissions.get("network") {
                updated.insert("network".to_string(), network.clone());
            }
            new_permissions = Value::Object(updated);
        }
        Some(_) => return Err(invalid()),
    }
    let mut result = approval;
    result.insert("truncated".to_string(), Value::Bool(truncated));
    for (field, value) in text_fields.iter().zip(values.iter()) {
        let sliced = value
            .as_ref()
            .map(|text| Value::String(slice_text(text, text_limit)))
            .unwrap_or(Value::Null);
        result.insert(field.to_string(), sliced);
    }
    result.insert("permissions".to_string(), new_permissions);
    let mut output = Map::new();
    output.insert("approval".to_string(), Value::Object(result));
    Ok(Value::Object(output))
}

fn utf16_slice(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    String::from_utf16_lossy(&units).to_string()
}

fn snapshot_bytes(snapshot: &Map<String, Value>) -> usize {
    let wrapped = serde_json::json!({ "type": "runtime-snapshot", "snapshot": snapshot });
    serde_json::to_string(&wrapped).map(|text| text.len()).unwrap_or(usize::MAX)
}

fn record_array_mut<'a>(snapshot: &'a mut Map<String, Value>, field: &str) -> Option<&'a mut Vec<Value>> {
    match snapshot.get_mut(field) {
        Some(Value::Array(items)) => Some(items),
        _ => None,
    }
}

fn fit_snapshot_op(request: &Value) -> Result<Value, String> {
    let mut snapshot = match request.get("snapshot") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)? as usize,
        _ => return Err(invalid()),
    };
    let fits = |snapshot: &Map<String, Value>| snapshot_bytes(snapshot) <= limit;
    if fits(&snapshot) {
        return fit_ok(&snapshot);
    }
    for field in ["threadContextStates", "contextStates"] {
        let has_items = matches!(snapshot.get(field), Some(Value::Array(items)) if !items.is_empty());
        if has_items {
            snapshot.insert(field.to_string(), Value::Array(Vec::new()));
            if fits(&snapshot) {
                return fit_ok(&snapshot);
            }
        }
    }
    if let Some(agents) = record_array_mut(&mut snapshot, "agents") {
        for agent in agents.iter_mut() {
            if let Some(record) = agent.as_object_mut() {
                record.insert("preview".to_string(), Value::String(String::new()));
                record.insert("avatarUrl".to_string(), Value::Null);
            }
        }
    }
    if fits(&snapshot) {
        return fit_ok(&snapshot);
    }
    snapshot.insert("work".to_string(), Value::Array(Vec::new()));
    if fits(&snapshot) {
        return fit_ok(&snapshot);
    }
    if let Some(messages) = record_array_mut(&mut snapshot, "latestMessages") {
        for message in messages.iter_mut() {
            if let Some(record) = message.as_object_mut() {
                record.insert("text".to_string(), Value::String(String::new()));
            }
        }
    }
    if fits(&snapshot) {
        return fit_ok(&snapshot);
    }
    if let Some(prompts) = record_array_mut(&mut snapshot, "pendingPrompts") {
        for prompt in prompts.iter_mut() {
            let Some(prompt_record) = prompt.as_object_mut() else {
                continue;
            };
            if let Some(Value::Array(questions)) = prompt_record.get_mut("questions") {
                for question in questions.iter_mut() {
                    let Some(question_record) = question.as_object_mut() else {
                        continue;
                    };
                    let header = question_record.get("header").and_then(Value::as_str).unwrap_or("").to_string();
                    let text = question_record.get("question").and_then(Value::as_str).unwrap_or("").to_string();
                    question_record.insert("header".to_string(), Value::String(utf16_slice(&header, 40)));
                    question_record.insert("question".to_string(), Value::String(utf16_slice(&text, 80)));
                    let options = match question_record.get("options") {
                        Some(Value::Array(items)) => Value::Array(
                            items
                                .iter()
                                .map(|item| {
                                    let label = item.get("label").cloned().unwrap_or(Value::Null);
                                    serde_json::json!({ "label": label, "description": "" })
                                })
                                .collect(),
                        ),
                        _ => Value::Null,
                    };
                    question_record.insert("options".to_string(), options);
                }
            }
        }
    }
    if let Some(approvals) = record_array_mut(&mut snapshot, "pendingApprovals") {
        for approval in approvals.iter_mut() {
            let Some(record) = approval.as_object_mut() else {
                continue;
            };
            record.insert("truncated".to_string(), Value::Bool(true));
            for field in ["command", "cwd", "reason", "grantRoot"] {
                let sliced = record
                    .get(field)
                    .and_then(Value::as_str)
                    .map(|text| Value::String(utf16_slice(text, 80)))
                    .unwrap_or(Value::Null);
                record.insert(field.to_string(), sliced);
            }
            let permissions = match record.get("permissions") {
                Some(Value::Object(permissions)) => {
                    let mut next = serde_json::json!({
                        "fileSystem": { "read": [], "write": [] },
                    });
                    if let Some(network_value) = permissions.get("network") {
                        if let Some(next_record) = next.as_object_mut() {
                            next_record.insert("network".to_string(), network_value.clone());
                        }
                    }
                    Value::Object(next.as_object().cloned().unwrap_or_default())
                }
                _ => Value::Null,
            };
            record.insert("permissions".to_string(), permissions);
        }
    }
    if fits(&snapshot) {
        return fit_ok(&snapshot);
    }
    loop {
        let prompts_len = snapshot
            .get("pendingPrompts")
            .and_then(Value::as_array)
            .map(|items| items.len())
            .unwrap_or(0);
        let approvals_len = snapshot
            .get("pendingApprovals")
            .and_then(Value::as_array)
            .map(|items| items.len())
            .unwrap_or(0);
        let takeovers_len = snapshot
            .get("pendingBrowserTakeovers")
            .and_then(Value::as_array)
            .map(|items| items.len())
            .unwrap_or(0);
        if snapshot_bytes(&snapshot) <= limit || prompts_len + approvals_len + takeovers_len == 0 {
            break;
        }
        snapshot.insert("attentionComplete".to_string(), Value::Bool(false));
        if takeovers_len > 0 {
            if let Some(items) = record_array_mut(&mut snapshot, "pendingBrowserTakeovers") {
                items.pop();
            }
        } else if approvals_len > 0 {
            if let Some(items) = record_array_mut(&mut snapshot, "pendingApprovals") {
                items.pop();
            }
        } else if let Some(items) = record_array_mut(&mut snapshot, "pendingPrompts") {
            items.pop();
        }
    }
    if fits(&snapshot) {
        return fit_ok(&snapshot);
    }
    if let Some(agents) = record_array_mut(&mut snapshot, "agents") {
        for agent in agents.iter_mut() {
            let Some(record) = agent.as_object_mut() else {
                continue;
            };
            let name = record.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let id = record.get("id").cloned().unwrap_or(Value::Null);
            record.insert("name".to_string(), Value::String(utf16_slice(&name, 40)));
            record.insert("preview".to_string(), Value::String(String::new()));
            record.insert("avatarSeed".to_string(), id);
            record.insert("avatarUrl".to_string(), Value::Null);
        }
    }
    fit_ok(&snapshot)
}

fn fit_ok(snapshot: &Map<String, Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Object(snapshot.clone()).to_string()));
    Ok(Value::Object(result))
}

fn bs_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn plan_step_value(plan: Option<&Value>) -> Value {
    let Some(plan) = plan.and_then(Value::as_object) else {
        return Value::Null;
    };
    let steps = plan.get("steps").and_then(Value::as_array);
    let Some(steps) = steps else {
        return Value::Null;
    };
    let total = steps.len();
    if total < 2 {
        return Value::Null;
    }
    let active = steps
        .iter()
        .position(|step| step.get("status").and_then(Value::as_str).unwrap_or("") == "inProgress");
    let next = active.or_else(|| {
        steps
            .iter()
            .position(|step| step.get("status").and_then(Value::as_str).unwrap_or("") != "completed")
    });
    match next {
        Some(index) => serde_json::json!({ "current": index + 1, "total": total }),
        None => Value::Null,
    }
}

fn runtime_snapshot_rows(request: &Value) -> Result<Value, String> {
    let agents = request.get("agents").and_then(Value::as_array).ok_or_else(invalid)?;
    let live_map = request.get("liveByAgent").and_then(Value::as_object).cloned().unwrap_or_default();
    let persisted_map = request
        .get("persistedByAgent")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let excluded: Vec<String> = request
        .get("excludedItemTypes")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let visual_prefix = request.get("visualPrefix").and_then(Value::as_str).unwrap_or("");
    let mut rows: Vec<Value> = Vec::new();
    for agent_value in agents {
        let Some(agent) = agent_value.as_object() else {
            return Err(invalid());
        };
        let agent_id = bs_text(agent, "id");
        let live = live_map.get(&agent_id).filter(|value| !value.is_null());
        let live_messages: Vec<Value> = live
            .and_then(|snapshot| snapshot.get("messages"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let live_latest = live_messages.iter().rev().find(|message| {
            let author = message.get("author").and_then(Value::as_str).unwrap_or("");
            let sender = message.get("senderAgentId");
            let item_type = message.get("itemType").and_then(Value::as_str).unwrap_or("");
            (author == "assistant" || author == "agent")
                && sender.is_none_or(|value| value.is_null() || value.as_str() == Some(""))
                && !excluded.iter().any(|excluded_type| excluded_type == item_type)
                && !item_type.starts_with(visual_prefix)
        });
        let persisted = persisted_map.get(&agent_id);
        let persisted_active = persisted
            .and_then(|entry| entry.get("activeTurnId"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let live_active = live
            .and_then(|snapshot| snapshot.get("activeTurnId"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let active_turn_id = if live.is_some() { live_active.clone() } else { persisted_active.clone() };
        let thread_id = agent.get("threadId").cloned().unwrap_or(Value::Null);
        let plan_step = match &active_turn_id {
            Some(turn_id) if !turn_id.is_empty() && thread_id.as_str().is_some_and(|value| !value.is_empty()) => {
                let plan_message = live_messages
                    .iter()
                    .find(|message| message.get("id").and_then(Value::as_str) == Some(format!("{turn_id}:plan").as_str()));
                plan_step_value(plan_message.and_then(|message| message.get("plan")))
            }
            _ => Value::Null,
        };
        let latest_fields = |message: &Value| {
            let mut entry = Map::new();
            for key in ["id", "text", "createdAt"] {
                entry.insert(key.to_string(), message.get(key).cloned().unwrap_or(Value::Null));
            }
            Value::Object(entry)
        };
        let mut agent_object = Map::new();
        for key in ["id", "name", "notifications", "preview", "updatedAt", "avatarSeed", "avatarHue", "avatarUrl"] {
            agent_object.insert(key.to_string(), agent.get(key).cloned().unwrap_or(Value::Null));
        }
        rows.push(serde_json::json!({
            "agent": agent_object,
            "threadId": thread_id,
            "liveAvailable": live.is_some(),
            "liveActiveTurnId": live_active,
            "persistedActiveTurnId": persisted_active,
            "liveLatest": live_latest.map_or(Value::Null, |message| latest_fields(message)),
            "persistedLatest": persisted
                .and_then(|entry| entry.get("latestMessage"))
                .filter(|value| !value.is_null())
                .map_or(Value::Null, |message| latest_fields(message)),
            "planStep": plan_step,
        }));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(rows));
    Ok(Value::Object(result))
}

fn build_snapshot_op(request: &Value) -> Result<Value, String> {
    let text_limit = request.get("textLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut runtime_agents: Vec<Value> = Vec::new();
    let mut active_turns: Vec<Value> = Vec::new();
    let mut latest_messages: Vec<Value> = Vec::new();
    let mut plan_steps: Vec<Value> = Vec::new();
    for row_value in &rows {
        let Some(row) = row_value.as_object() else {
            continue;
        };
        let agent = row.get("agent").and_then(Value::as_object).cloned().unwrap_or_default();
        let agent_id = bs_text(&agent, "id");
        let mut runtime_agent = Map::new();
        for key in ["id", "name", "notifications", "updatedAt", "avatarSeed", "avatarHue", "avatarUrl"] {
            if let Some(value) = agent.get(key) {
                runtime_agent.insert(key.to_string(), value.clone());
            }
        }
        runtime_agent.insert(
            "preview".to_string(),
            Value::String(utf16_slice(&bs_text(&agent, "preview"), text_limit)),
        );
        runtime_agents.push(Value::Object(runtime_agent));
        let live_available = row.get("liveAvailable").and_then(Value::as_bool) == Some(true);
        let active_turn_id: Option<String> = if live_available {
            row.get("liveActiveTurnId").and_then(Value::as_str).map(|text| text.to_string())
        } else {
            row.get("persistedActiveTurnId").and_then(Value::as_str).map(|text| text.to_string())
        };
        let thread_id = row.get("threadId").and_then(Value::as_str).unwrap_or("").to_string();
        if let Some(turn_id) = &active_turn_id {
            if !turn_id.is_empty() && !thread_id.is_empty() {
                active_turns.push(serde_json::json!({
                    "agentId": agent_id,
                    "threadId": thread_id,
                    "turnId": turn_id,
                }));
                if let Some(step) = row.get("planStep").and_then(Value::as_object) {
                    let mut entry = Map::new();
                    entry.insert("agentId".to_string(), Value::String(agent_id.clone()));
                    entry.insert("turnId".to_string(), Value::String(turn_id.clone()));
                    for (key, value) in step {
                        entry.insert(key.clone(), value.clone());
                    }
                    plan_steps.push(Value::Object(entry));
                }
            }
        }
        let latest = row
            .get("liveLatest")
            .filter(|value| !value.is_null())
            .or_else(|| row.get("persistedLatest"))
            .and_then(Value::as_object);
        if let Some(latest) = latest {
            latest_messages.push(serde_json::json!({
                "agentId": agent_id,
                "id": bs_text(latest, "id"),
                "text": utf16_slice(&bs_text(latest, "text"), text_limit),
                "createdAt": latest.get("createdAt").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    let mut out = Map::new();
    out.insert("agents".to_string(), Value::Array(runtime_agents));
    out.insert("activeTurns".to_string(), Value::Array(active_turns));
    out.insert("work".to_string(), request.get("work").cloned().unwrap_or(Value::Null));
    out.insert("latestMessages".to_string(), Value::Array(latest_messages));
    if let Some(attention) = request.get("attention").and_then(Value::as_object) {
        for (key, value) in attention {
            out.insert(key.clone(), value.clone());
        }
    }
    out.insert("failedTurns".to_string(), request.get("failedTurns").cloned().unwrap_or(Value::Null));
    out.insert("usageLimits".to_string(), request.get("usageLimits").cloned().unwrap_or(Value::Null));
    out.insert(
        "usageLimitedModels".to_string(),
        request.get("usageLimitedModels").cloned().unwrap_or(Value::Null),
    );
    out.insert("failedModels".to_string(), request.get("failedModels").cloned().unwrap_or(Value::Null));
    out.insert("subagentTurns".to_string(), request.get("subagentTurns").cloned().unwrap_or(Value::Null));
    out.insert("backgroundWork".to_string(), request.get("backgroundWork").cloned().unwrap_or(Value::Null));
    out.insert("planSteps".to_string(), Value::Array(plan_steps));
    if request.get("hasContextStates").and_then(Value::as_bool) == Some(true) {
        out.insert("contextStates".to_string(), request.get("contextStates").cloned().unwrap_or(Value::Null));
    }
    if request.get("hasThreadContextStates").and_then(Value::as_bool) == Some(true) {
        out.insert(
            "threadContextStates".to_string(),
            request.get("threadContextStates").cloned().unwrap_or(Value::Null),
        );
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Object(out).to_string()));
    Ok(Value::Object(result))
}

fn rs_op_snapshot_bytes(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut wrapped = Map::new();
    wrapped.insert(
        "type".to_string(),
        Value::String(record.get("type").and_then(Value::as_str).unwrap_or("").to_string()),
    );
    wrapped.insert("snapshot".to_string(), record.get("snapshot").cloned().unwrap_or(Value::Null));
    let text = Value::Object(wrapped).to_string();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(text.len() as i64));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "runtimeSnapshotBytes" => rs_op_snapshot_bytes(&request),
        "compactQuestion" => compact_question_op(&request),
        "compactApproval" => compact_approval_op(&request),
                "fitSnapshot" => fit_snapshot_op(&request),
        "buildSnapshot" => build_snapshot_op(&request),
        "runtimeSnapshotRows" => runtime_snapshot_rows(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_runtime_snapshot_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_runtime_snapshot_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
