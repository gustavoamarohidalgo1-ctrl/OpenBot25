use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn int_field(parent: &Value, name: &str) -> Result<i64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn string_list_field(parent: &Value, name: &str) -> Result<Vec<String>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn first_non_empty(primary: &str, fallback: &str) -> String {
    if primary.is_empty() {
        fallback.to_string()
    } else {
        primary.to_string()
    }
}

fn tool_step(request: &Value) -> Result<Value, String> {
    let name = string_field(request, "name")?;
    let file_path = string_field(request, "filePath")?;
    let notebook_path = string_field(request, "notebookPath")?;
    let pattern = string_field(request, "pattern")?;
    let command = string_field(request, "command")?;
    let query = string_field(request, "query")?;
    let url = string_field(request, "url")?;
    let (kind, text) = match name.as_str() {
        "Read" | "NotebookRead" => ("read", first_non_empty(&file_path, &notebook_path)),
        "Grep" | "Glob" => ("search", pattern),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            ("edit", first_non_empty(&file_path, &notebook_path))
        }
        "Bash" => ("command", command),
        "WebSearch" => ("web", query),
        "WebFetch" => ("web", url),
        _ => ("tool", name.clone()),
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn push_step(request: &Value) -> Result<Value, String> {
    let ids = string_list_field(request, "ids")?;
    let step_id = string_field(request, "stepId")?;
    let text = string_field(request, "text")?;
    let limit = int_field(request, "limit")?;
    if limit < 0 {
        return Err(invalid());
    }
    let (action, index, drop_count): (&str, i64, i64) = if text.is_empty() {
        ("reject", -1, 0)
    } else if let Some(position) = ids.iter().position(|id| id == &step_id) {
        ("replace", position as i64, 0)
    } else {
        let grown = ids.len() as i64 + 1;
        let drop = (grown - limit).max(0);
        ("append", -1, drop)
    };
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    result.insert("index".to_string(), Value::from(index));
    result.insert("drop".to_string(), Value::from(drop_count));
    Ok(Value::Object(result))
}

fn report_skip(request: &Value) -> Result<Value, String> {
    let last_id = nullable_string_field(request, "lastId")?;
    let last_kind = nullable_string_field(request, "lastKind")?;
    let last_text = nullable_string_field(request, "lastText")?;
    let subagent_id = string_field(request, "subagentId")?;
    let trimmed_text = string_field(request, "trimmedText")?;
    let result_id = format!("{subagent_id}:result");
    let skip = last_kind.as_deref() == Some("text")
        && last_id.as_deref() != Some(result_id.as_str())
        && last_text.as_deref() == Some(trimmed_text.as_str());
    let mut result = Map::new();
    result.insert("skip".to_string(), Value::Bool(skip));
    Ok(Value::Object(result))
}

fn end_decision(request: &Value) -> Result<Value, String> {
    let current_status = string_field(request, "currentStatus")?;
    let error = nullable_string_field(request, "error")?;
    let apply = current_status == "running";
    let set_error = apply && error.as_deref().is_some_and(|value| !value.is_empty());
    let mut result = Map::new();
    result.insert("apply".to_string(), Value::Bool(apply));
    result.insert("setError".to_string(), Value::Bool(set_error));
    Ok(Value::Object(result))
}

fn result_join(request: &Value) -> Result<Value, String> {
    let texts = string_list_field(request, "texts")?;
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(texts.join("\n")));
    Ok(Value::Object(result))
}

fn stop_verdict(request: &Value) -> Result<Value, String> {
    let background = bool_field(request, "background")?;
    let keep_background = bool_field(request, "keepBackground")?;
    let is_kept = bool_field(request, "isKept")?;
    let apply = (keep_background || !background) && !is_kept;
    let mut result = Map::new();
    result.insert("apply".to_string(), Value::Bool(apply));
    Ok(Value::Object(result))
}

fn subagent_id(subagent: &Value) -> String {
    subagent.get("id").and_then(Value::as_str).unwrap_or("").to_string()
}

fn push_step_value(subagent: &mut Value, step: &Value, limit: usize) -> bool {
    let text = step.get("text").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if text.is_empty() {
        return false;
    }
    let step_id = step.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let Some(record) = subagent.as_object_mut() else {
        return false;
    };
    let Some(steps) = record.get_mut("steps").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut stored = step.clone();
    if let Some(stored_record) = stored.as_object_mut() {
        stored_record.insert("text".to_string(), Value::String(text));
    }
    if let Some(existing) = steps.iter_mut().find(|candidate| candidate.get("id").and_then(Value::as_str) == Some(step_id.as_str())) {
        *existing = stored;
    } else {
        steps.push(stored);
    }
    if steps.len() > limit {
        let excess = steps.len() - limit;
        steps.drain(0..excess);
    }
    true
}

fn push_report_value(subagent: &mut Value, text: &str, limit: usize) -> bool {
    let subagent_id = subagent_id(subagent);
    let trimmed = text.trim();
    let skip = {
        let steps = subagent.get("steps").and_then(Value::as_array);
        match steps.and_then(|items| items.last()) {
            Some(last) => {
                last.get("kind").and_then(Value::as_str) == Some("text")
                    && last.get("id").and_then(Value::as_str) != Some(format!("{subagent_id}:result").as_str())
                    && last.get("text").and_then(Value::as_str) == Some(trimmed)
            }
            None => false,
        }
    };
    if skip {
        return false;
    }
    push_step_value(
        subagent,
        &serde_json::json!({ "id": format!("{subagent_id}:result"), "kind": "text", "text": text }),
        limit,
    )
}

fn end_subagent_value(subagent: &mut Value, status: &str, ended_at: &str, error: Option<&str>) -> bool {
    if subagent.get("status").and_then(Value::as_str) != Some("running") {
        return false;
    }
    let Some(record) = subagent.as_object_mut() else {
        return false;
    };
    record.insert("status".to_string(), Value::String(status.to_string()));
    record.insert("endedAt".to_string(), Value::String(ended_at.to_string()));
    if let Some(message) = error {
        if !message.is_empty() {
            record.insert("error".to_string(), Value::String(message.to_string()));
        }
    }
    true
}

fn codex_subagent_status(value: Option<&Value>) -> Option<&'static str> {
    match value.and_then(Value::as_str) {
        Some("completed") => Some("completed"),
        Some("errored") | Some("failed") => Some("failed"),
        Some("shutdown") | Some("notFound") | Some("interrupted") => Some("stopped"),
        _ => None,
    }
}

fn codex_agent_name(value: Option<&Value>) -> Option<String> {
    let text = value.and_then(Value::as_str)?;
    text.split('/')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .next_back()
}

fn step_limit_of(request: &Value) -> usize {
    request.get("stepLimit").and_then(Value::as_u64).unwrap_or(40) as usize
}

fn current_subagents(request: &Value) -> Result<Vec<Value>, String> {
    request
        .get("current")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)
}

fn fold_result(values: Option<Vec<Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::String(values.map(|items| Value::Array(items).to_string()).unwrap_or_default()),
    );
    Ok(Value::Object(result))
}

fn fold_codex_item_op(request: &Value) -> Result<Value, String> {
    let mut subagents = current_subagents(request)?;
    let empty = Map::new();
    let item = request.get("item").and_then(Value::as_object).unwrap_or(&empty);
    let now = request.get("now").and_then(Value::as_str).unwrap_or("");
    let limit = step_limit_of(request);
    let receivers: Vec<String> = item
        .get("receiverThreadIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let mut changed = false;
    if item.get("tool").and_then(Value::as_str) == Some("spawnAgent") {
        let prompt = item.get("prompt").and_then(Value::as_str).map(|text| text.to_string());
        for receiver in &receivers {
            if subagents.iter().any(|subagent| &subagent_id(subagent) == receiver) {
                continue;
            }
            let title = prompt
                .as_deref()
                .map(|text| text.trim().lines().next().unwrap_or("").to_string())
                .unwrap_or_default();
            subagents.push(serde_json::json!({
                "id": receiver,
                "title": title,
                "agentType": item.get("model").and_then(Value::as_str),
                "prompt": prompt,
                "status": "running",
                "startedAt": now,
                "endedAt": Value::Null,
                "steps": [],
                "error": Value::Null,
            }));
            changed = true;
        }
        if item.get("status").and_then(Value::as_str) == Some("failed") {
            for subagent in subagents.iter_mut() {
                if receivers.iter().any(|receiver| receiver == &subagent_id(subagent)) {
                    changed = end_subagent_value(subagent, "failed", now, None) || changed;
                }
            }
        }
    }
    let empty_states = Map::new();
    let states = item.get("agentsStates").and_then(Value::as_object).unwrap_or(&empty_states);
    for subagent in subagents.iter_mut() {
        let id = subagent_id(subagent);
        let Some(state) = states.get(&id).and_then(Value::as_object) else {
            continue;
        };
        let message = state.get("message").and_then(Value::as_str).unwrap_or("");
        match codex_subagent_status(state.get("status")) {
            Some("completed") => {
                push_report_value(subagent, message, limit);
                changed = end_subagent_value(subagent, "completed", now, None) || changed;
            }
            Some(status) => {
                changed = end_subagent_value(subagent, status, now, Some(message)) || changed;
            }
            None => {}
        }
    }
    fold_result(if changed { Some(subagents) } else { None })
}

fn fold_codex_activity_op(request: &Value) -> Result<Value, String> {
    let empty = Map::new();
    let item = request.get("item").and_then(Value::as_object).unwrap_or(&empty);
    let Some(id) = item.get("agentThreadId").and_then(Value::as_str) else {
        return fold_result(None);
    };
    let id = id.to_string();
    let mut subagents = current_subagents(request)?;
    let now = request.get("now").and_then(Value::as_str).unwrap_or("");
    let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind == "started" || kind == "interacted" {
        if subagents.iter().any(|subagent| subagent_id(subagent) == id) {
            return fold_result(None);
        }
        subagents.push(serde_json::json!({
            "id": id,
            "title": codex_agent_name(item.get("agentPath")).unwrap_or_else(|| id.clone()),
            "agentType": item.get("model").and_then(Value::as_str),
            "prompt": Value::Null,
            "status": "running",
            "startedAt": now,
            "endedAt": Value::Null,
            "steps": [],
            "error": Value::Null,
        }));
        return fold_result(Some(subagents));
    }
    let status = if kind == "completed" {
        Some("completed")
    } else if kind == "interrupted" {
        Some("stopped")
    } else {
        None
    };
    let Some(status) = status else {
        return fold_result(None);
    };
    let Some(index) = subagents.iter().position(|subagent| subagent_id(subagent) == id) else {
        return fold_result(None);
    };
    if end_subagent_value(&mut subagents[index], status, now, None) {
        fold_result(Some(subagents))
    } else {
        fold_result(None)
    }
}

fn codex_child_step(item: &Map<String, Value>) -> Option<Value> {
    let id = item.get("id").and_then(Value::as_str)?.to_string();
    let field = |record: Option<&Value>, key: &str| -> String {
        record
            .and_then(Value::as_object)
            .and_then(|found| found.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let item_value = Value::Object(item.clone());
    let lines = |value: Option<&Value>| -> String {
        value
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|entry| entry.as_str())
                    .collect::<Vec<&str>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    let (kind, text) = match item.get("type").and_then(Value::as_str).unwrap_or("") {
        "commandExecution" => ("command", field(Some(&item_value), "command")),
        "fileChange" => {
            let text = item
                .get("changes")
                .and_then(Value::as_array)
                .map(|changes| {
                    changes
                        .iter()
                        .map(|change| field(Some(change), "path"))
                        .collect::<Vec<String>>()
                        .join(", ")
                })
                .unwrap_or_default();
            ("edit", text)
        }
        "webSearch" => {
            let query = field(Some(&item_value), "query");
            let url = field(item.get("action"), "url");
            ("web", if query.is_empty() { url } else { query })
        }
        "imageView" => ("read", field(Some(&item_value), "path")),
        "mcpToolCall" | "dynamicToolCall" => ("tool", field(Some(&item_value), "tool")),
        "agentMessage" => ("text", field(Some(&item_value), "text")),
        "reasoning" => {
            let summary = lines(item.get("summary"));
            let content = lines(item.get("content"));
            ("thinking", if summary.is_empty() { content } else { summary })
        }
        _ => return None,
    };
    Some(serde_json::json!({ "id": id, "kind": kind, "text": text }))
}

fn fold_codex_child_op(request: &Value) -> Result<Value, String> {
    let child_id = request.get("childThreadId").and_then(Value::as_str).unwrap_or("");
    let mut subagents = current_subagents(request)?;
    let Some(index) = subagents
        .iter()
        .position(|subagent| subagent_id(subagent) == child_id && subagent.get("status").and_then(Value::as_str) == Some("running"))
    else {
        return fold_result(None);
    };
    let empty = Map::new();
    let item = request.get("item").and_then(Value::as_object).unwrap_or(&empty);
    let Some(step) = codex_child_step(item) else {
        return fold_result(None);
    };
    let limit = step_limit_of(request);
    if push_step_value(&mut subagents[index], &step, limit) {
        fold_result(Some(subagents))
    } else {
        fold_result(None)
    }
}

fn end_codex_child_op(request: &Value) -> Result<Value, String> {
    let child_id = request.get("childThreadId").and_then(Value::as_str).unwrap_or("");
    let turn_status = request.get("turnStatus").and_then(Value::as_str);
    let now = request.get("now").and_then(Value::as_str).unwrap_or("");
    let mut subagents = current_subagents(request)?;
    let status = match turn_status {
        Some("failed") => "failed",
        Some("interrupted") => "stopped",
        _ => "completed",
    };
    let Some(index) = subagents.iter().position(|subagent| subagent_id(subagent) == child_id) else {
        return fold_result(None);
    };
    if end_subagent_value(&mut subagents[index], status, now, None) {
        fold_result(Some(subagents))
    } else {
        fold_result(None)
    }
}

#[derive(Clone)]
struct FoldState {
    turns: Vec<(String, Value)>,
    turn_of: Vec<(String, String)>,
    aliases: Vec<(String, String)>,
    streams: Vec<(String, Vec<(String, String)>)>,
}

fn parse_pairs(value: Option<&Value>) -> Vec<(String, String)> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    Some((
                        pair.first()?.as_str()?.to_string(),
                        pair.get(1)?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_fold_state(request: &Value) -> Result<FoldState, String> {
    let state = request.get("state").and_then(Value::as_object).ok_or_else(invalid)?;
    let turns: Vec<(String, Value)> = state
        .get("turns")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.clone()))
                })
                .collect()
        })
        .ok_or_else(invalid)?;
    let streams: Vec<(String, Vec<(String, String)>)> = state
        .get("streams")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    let id = pair.first()?.as_str()?.to_string();
                    let entries = parse_pairs(pair.get(1));
                    Some((id, entries))
                })
                .collect()
        })
        .ok_or_else(invalid)?;
    Ok(FoldState {
        turns,
        turn_of: parse_pairs(state.get("turnOf")),
        aliases: parse_pairs(state.get("aliases")),
        streams,
    })
}

fn fold_state_value(state: &FoldState) -> Value {
    serde_json::json!({
        "turns": state.turns.iter().map(|(id, turn)| serde_json::json!([id, turn])).collect::<Vec<Value>>(),
        "turnOf": state.turn_of.iter().map(|(id, turn)| serde_json::json!([id, turn])).collect::<Vec<Value>>(),
        "aliases": state.aliases.iter().map(|(alias, id)| serde_json::json!([alias, id])).collect::<Vec<Value>>(),
        "streams": state.streams.iter().map(|(id, entries)| {
            serde_json::json!([
                id,
                entries.iter().map(|(step_id, text)| serde_json::json!([step_id, text])).collect::<Vec<Value>>()
            ])
        }).collect::<Vec<Value>>(),
    })
}

fn fold_out(state: &FoldState, change: Option<Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("state".to_string(), Value::String(fold_state_value(state).to_string()));
    result.insert(
        "change".to_string(),
        Value::String(change.map(|value| value.to_string()).unwrap_or_else(|| "null".to_string())),
    );
    Ok(Value::Object(result))
}

fn turn_index(state: &FoldState, turn_id: &str) -> Option<usize> {
    state.turns.iter().position(|(known, _)| known == turn_id)
}

fn turn_of(state: &FoldState, id: &str) -> Option<String> {
    state
        .turn_of
        .iter()
        .find(|(known, _)| known == id)
        .map(|(_, turn_id)| turn_id.clone())
}

fn find_subagent(state: &FoldState, id: &str) -> Option<(usize, usize)> {
    let turn_id = turn_of(state, id)?;
    let turn_idx = turn_index(state, &turn_id)?;
    let subagents = state.turns[turn_idx].1.get("subagents").and_then(Value::as_array)?;
    let sub_idx = subagents.iter().position(|subagent| subagent_id(subagent) == id)?;
    Some((turn_idx, sub_idx))
}

fn subagent_change(state: &mut FoldState, turn_id: Option<&str>) -> Option<Value> {
    let turn_id = turn_id?;
    let turn_idx = turn_index(state, turn_id)?;
    let raw_subagents = state.turns[turn_idx]
        .1
        .get("subagents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let ended = state.turns[turn_idx].1.get("ended").and_then(Value::as_bool) == Some(true);
    let all_done = raw_subagents
        .iter()
        .all(|subagent| subagent.get("status").and_then(Value::as_str) != Some("running"));
    if ended && all_done {
        let ids: Vec<String> = raw_subagents.iter().map(subagent_id).collect();
        state.turns.remove(turn_idx);
        for id in &ids {
            state.turn_of.retain(|(known, _)| known != id);
            state.streams.retain(|(known, _)| known != id);
        }
        let turn_of_ids: Vec<String> = state.turn_of.iter().map(|(known, _)| known.clone()).collect();
        state.aliases.retain(|(_, target)| turn_of_ids.iter().any(|known| known == target));
    }
    Some(serde_json::json!({ "turnId": turn_id, "subagents": raw_subagents }))
}

fn start_subagent_state(state: &mut FoldState, turn_id: &str, subagent: Value) -> Option<Value> {
    let subagent_id_value = subagent_id(&subagent);
    match turn_index(state, turn_id) {
        Some(index) => {
            if let Some(record) = state.turns[index].1.as_object_mut() {
                let items = record
                    .entry("subagents".to_string())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Some(list) = items.as_array_mut() {
                    list.push(subagent);
                }
            }
        }
        None => {
            state.turns.push((
                turn_id.to_string(),
                serde_json::json!({ "subagents": [subagent], "ended": false }),
            ));
        }
    }
    state.turn_of.retain(|(known, _)| known != &subagent_id_value);
    state.turn_of.push((subagent_id_value, turn_id.to_string()));
    subagent_change(state, Some(turn_id))
}

fn drop_subagent_state(state: &mut FoldState, id: &str) -> Option<Value> {
    let turn_id = turn_of(state, id)?;
    let turn_idx = turn_index(state, &turn_id)?;
    if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
        list.retain(|subagent| subagent_id(subagent) != id);
    }
    state.turn_of.retain(|(known, _)| known != id);
    state.streams.retain(|(known, _)| known != id);
    subagent_change(state, Some(&turn_id))
}

fn subagent_tool_step_value(name: &str, input: Option<&Value>) -> Value {
    let empty = Map::new();
    let fields = input.and_then(Value::as_object).unwrap_or(&empty);
    let field = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let (kind, text) = match name {
        "Read" | "NotebookRead" => {
            let path = field("file_path");
            ("read", if path.is_empty() { field("notebook_path") } else { path })
        }
        "Grep" | "Glob" => ("search", field("pattern")),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            let path = field("file_path");
            ("edit", if path.is_empty() { field("notebook_path") } else { path })
        }
        "Bash" => ("command", field("command")),
        "WebSearch" => ("web", field("query")),
        "WebFetch" => ("web", field("url")),
        _ => ("tool", name.to_string()),
    };
    serde_json::json!({ "kind": kind, "text": text })
}

fn fold_claude_call_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("").to_string();
    let call_name = request.get("callName").and_then(Value::as_str).unwrap_or("");
    let call_id = request.get("callId").and_then(Value::as_str).unwrap_or("").to_string();
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    if !matches!(call_name, "Agent" | "Task") || turn_of(&state, &call_id).is_some() {
        return fold_out(&state, None);
    }
    let empty = Map::new();
    let input = request.get("input").and_then(Value::as_object).unwrap_or(&empty);
    let agent_type = input.get("subagent_type").and_then(Value::as_str).map(|text| text.to_string());
    let description = input.get("description").and_then(Value::as_str).map(|text| text.to_string());
    let title = description.clone().unwrap_or_else(|| agent_type.clone().unwrap_or_default());
    let prompt = input.get("prompt").and_then(Value::as_str).map(|text| text.to_string());
    let mut subagent = serde_json::json!({
        "id": call_id,
        "title": title,
        "agentType": agent_type,
        "prompt": prompt,
        "status": "running",
        "startedAt": now,
        "endedAt": Value::Null,
        "steps": [],
        "error": Value::Null,
    });
    if input.get("run_in_background").and_then(Value::as_bool) == Some(true) {
        if let Some(record) = subagent.as_object_mut() {
            record.insert("background".to_string(), Value::Bool(true));
        }
    }
    let change = start_subagent_state(&mut state, &turn_id, subagent);
    fold_out(&state, change)
}

fn fold_claude_message_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let parent_id = request.get("parentToolUseId").and_then(Value::as_str).unwrap_or("").to_string();
    let message_id = request.get("messageId").and_then(Value::as_str).unwrap_or("").to_string();
    let limit = step_limit_of(request);
    let Some((turn_idx, sub_idx)) = find_subagent(&state, &parent_id) else {
        return fold_out(&state, None);
    };
    let Some(content) = request.get("message").and_then(|message| message.get("content")).and_then(Value::as_array).cloned() else {
        return fold_out(&state, None);
    };
    let _ = (turn_idx, sub_idx);
    let mut changed = false;
    for (index, block) in content.iter().enumerate() {
        let Some(record) = block.as_object() else {
            continue;
        };
        let base_id = format!("{message_id}:{index}");
        let step: Option<Value> = match record.get("type").and_then(Value::as_str) {
            Some("thinking") => record.get("thinking").and_then(Value::as_str).map(|text| {
                serde_json::json!({ "id": base_id, "kind": "thinking", "text": text })
            }),
            Some("text") => record.get("text").and_then(Value::as_str).map(|text| {
                serde_json::json!({ "id": base_id, "kind": "text", "text": text })
            }),
            Some("tool_use") => record.get("name").and_then(Value::as_str).map(|name| {
                let step_id = record
                    .get("id")
                    .and_then(Value::as_str)
                    .map(|text| text.to_string())
                    .unwrap_or_else(|| base_id.clone());
                let body = subagent_tool_step_value(name, record.get("input"));
                serde_json::json!({
                    "id": step_id,
                    "kind": body.get("kind").cloned().unwrap_or(Value::Null),
                    "text": body.get("text").cloned().unwrap_or(Value::Null),
                })
            }),
            _ => None,
        };
        let Some(step) = step else {
            continue;
        };
        let Some((fresh_turn, fresh_sub)) = find_subagent(&state, &parent_id) else {
            continue;
        };
        let Some(list) = state.turns[fresh_turn]
            .1
            .get_mut("subagents")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        if push_step_value(&mut list[fresh_sub], &step, limit) {
            changed = true;
        }
    }
    let turn_id = turn_of(&state, &parent_id);
    let change = if changed { subagent_change(&mut state, turn_id.as_deref()) } else { None };
    fold_out(&state, change)
}

fn claude_result_text(result: &Value) -> String {
    let Some(record) = result.as_object() else {
        return String::new();
    };
    let Some(content) = record.get("content").and_then(Value::as_array) else {
        return String::new();
    };
    content
        .iter()
        .filter_map(|part| part.as_object())
        .map(|part| part.get("text").and_then(Value::as_str).unwrap_or(""))
        .collect::<Vec<&str>>()
        .join("\n")
}

fn fold_claude_result_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let tool_use_id = request.get("toolUseId").and_then(Value::as_str).unwrap_or("").to_string();
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let limit = step_limit_of(request);
    let Some((turn_idx, sub_idx)) = find_subagent(&state, &tool_use_id) else {
        return fold_out(&state, None);
    };
    let is_error = request.get("isError").and_then(Value::as_bool) == Some(true);
    let text = request.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    let turn_id = turn_of(&state, &tool_use_id);
    if is_error {
        if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
            end_subagent_value(&mut list[sub_idx], "failed", &now, Some(&text));
        }
        let change = subagent_change(&mut state, turn_id.as_deref());
        return fold_out(&state, change);
    }
    let result = request.get("result").cloned().unwrap_or(Value::Null);
    let is_async = result
        .as_object()
        .is_some_and(|record| record.get("isAsync").and_then(Value::as_bool) == Some(true) || record.get("status").and_then(Value::as_str) == Some("async_launched"));
    if is_async {
        if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
            if let Some(record) = list[sub_idx].as_object_mut() {
                record.insert("background".to_string(), Value::Bool(true));
            }
        }
        return fold_out(&state, None);
    }
    let is_background = state.turns[turn_idx]
        .1
        .get("subagents")
        .and_then(Value::as_array)
        .and_then(|list| list.get(sub_idx))
        .and_then(|subagent| subagent.get("background"))
        .and_then(Value::as_bool)
        == Some(true);
    if is_background {
        return fold_out(&state, None);
    }
    let report = claude_result_text(&result);
    if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
        push_report_value(&mut list[sub_idx], &report, limit);
        end_subagent_value(&mut list[sub_idx], "completed", &now, None);
    }
    let change = subagent_change(&mut state, turn_id.as_deref());
    fold_out(&state, change)
}

fn end_subagent_turn_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("").to_string();
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let Some(turn_idx) = turn_index(&state, &turn_id) else {
        return fold_out(&state, None);
    };
    if let Some(record) = state.turns[turn_idx].1.as_object_mut() {
        record.insert("ended".to_string(), Value::Bool(true));
    }
    let mut changed = false;
    let count = state.turns[turn_idx]
        .1
        .get("subagents")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    for index in 0..count {
        let is_background = state.turns[turn_idx]
            .1
            .get("subagents")
            .and_then(Value::as_array)
            .and_then(|list| list.get(index))
            .and_then(|subagent| subagent.get("background"))
            .and_then(Value::as_bool)
            == Some(true);
        if is_background {
            continue;
        }
        if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
            changed = end_subagent_value(&mut list[index], "stopped", &now, None) || changed;
        }
    }
    let change = if changed {
        subagent_change(&mut state, Some(&turn_id))
    } else {
        None
    };
    fold_out(&state, change)
}

fn stop_subagents_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let only_turns: Option<Vec<String>> = request
        .get("turnIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect());
    let mut changes: Vec<Value> = Vec::new();
    let turn_ids: Vec<String> = state.turns.iter().map(|(id, _)| id.clone()).collect();
    for turn_id in turn_ids {
        if let Some(allowed) = &only_turns {
            if !allowed.iter().any(|known| known == &turn_id) {
                continue;
            }
        }
        let Some(turn_idx) = turn_index(&state, &turn_id) else {
            continue;
        };
        if let Some(record) = state.turns[turn_idx].1.as_object_mut() {
            record.insert("ended".to_string(), Value::Bool(true));
        }
        let mut changed = false;
        let count = state.turns[turn_idx]
            .1
            .get("subagents")
            .and_then(Value::as_array)
            .map(|items| items.len())
            .unwrap_or(0);
        for index in 0..count {
            if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
                changed = end_subagent_value(&mut list[index], "stopped", &now, None) || changed;
            }
        }
        if changed {
            if let Some(change) = subagent_change(&mut state, Some(&turn_id)) {
                changes.push(change);
            }
        }
    }
    let mut result = Map::new();
    result.insert("state".to_string(), Value::String(fold_state_value(&state).to_string()));
    result.insert("changes".to_string(), Value::String(Value::Array(changes).to_string()));
    Ok(Value::Object(result))
}

fn stop_running_op(request: &Value) -> Result<Value, String> {
    let mut subagents = current_subagents(request)?;
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let background_flag = request.get("background").and_then(Value::as_bool) == Some(true);
    let keep: Vec<String> = request
        .get("keepIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let mut changed = false;
    for subagent in subagents.iter_mut() {
        let is_background = subagent.get("background").and_then(Value::as_bool) == Some(true);
        let is_kept = keep.iter().any(|known| known == &subagent_id(subagent));
        if (background_flag || !is_background) && !is_kept {
            changed = end_subagent_value(subagent, "stopped", &now, None) || changed;
        }
    }
    let mut result = Map::new();
    result.insert("changed".to_string(), Value::Bool(changed));
    result.insert("subagents".to_string(), Value::Array(subagents));
    Ok(Value::Object(result))
}

fn acp_first_string(input: Option<&Map<String, Value>>, keys: &[&str]) -> Option<String> {
    let record = input?;
    for key in keys {
        if let Some(Value::String(text)) = record.get(*key) {
            if !text.trim().is_empty() {
                return Some(text.clone());
            }
        }
    }
    None
}

fn fold_acp_tool_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("").to_string();
    let call_id = request.get("callId").and_then(Value::as_str).unwrap_or("").to_string();
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let limit = step_limit_of(request);
    let title = request.get("title").and_then(Value::as_str).map(|text| text.to_string());
    let ended = request.get("ended").and_then(Value::as_bool) == Some(true);
    let existing_pos = find_subagent(&state, &call_id);
    if existing_pos.is_none() && (title.is_none() || ended) {
        return fold_out(&state, None);
    }
    let input = request.get("input").and_then(Value::as_object).cloned();
    let backgrounded = input
        .as_ref()
        .is_some_and(|record| record.get("run_in_background").and_then(Value::as_bool) == Some(true) || record.get("background").and_then(Value::as_bool) == Some(true));
    if backgrounded {
        let change = if existing_pos.is_some() {
            drop_subagent_state(&mut state, &call_id)
        } else {
            None
        };
        return fold_out(&state, change);
    }
    let description = request.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    let prompt = request.get("prompt").and_then(Value::as_str).map(|text| text.to_string());
    let agent_type = request.get("agentType").and_then(Value::as_str).map(|text| text.to_string());
    let status = request.get("status").and_then(Value::as_str).unwrap_or("").to_string();
    if existing_pos.is_none() {
        let subagent = serde_json::json!({
            "id": call_id,
            "title": description,
            "agentType": agent_type,
            "prompt": prompt,
            "status": "running",
            "startedAt": now,
            "endedAt": Value::Null,
            "steps": [],
            "error": Value::Null,
        });
        let change = start_subagent_state(&mut state, &turn_id, subagent);
        return fold_out(&state, change);
    }
    let (turn_idx, sub_idx) = existing_pos.expect("existing checked");
    let mut changed = false;
    let is_running = state.turns[turn_idx]
        .1
        .get("subagents")
        .and_then(Value::as_array)
        .and_then(|list| list.get(sub_idx))
        .and_then(|subagent| subagent.get("status"))
        .and_then(Value::as_str)
        == Some("running");
    if is_running {
        if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
            let Some(record) = list[sub_idx].as_object_mut() else {
                return fold_out(&state, None);
            };
            if !description.is_empty() && record.get("title").and_then(Value::as_str) != Some(description.as_str()) {
                record.insert("title".to_string(), Value::String(description.clone()));
                changed = true;
            }
            if let Some(prompt_text) = &prompt {
                if record.get("prompt").and_then(Value::as_str) != Some(prompt_text.as_str()) {
                    record.insert("prompt".to_string(), Value::String(prompt_text.clone()));
                    changed = true;
                }
            }
            if let Some(agent_text) = &agent_type {
                if record.get("agentType").and_then(Value::as_str) != Some(agent_text.as_str()) {
                    record.insert("agentType".to_string(), Value::String(agent_text.clone()));
                    changed = true;
                }
            }
        }
    }
    let result_text = request.get("resultText").and_then(Value::as_str).unwrap_or("").to_string();
    if status == "completed" {
        if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
            push_report_value(&mut list[sub_idx], &result_text, limit);
            changed = end_subagent_value(&mut list[sub_idx], "completed", &now, None) || changed;
        }
    } else if status == "failed" {
        if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
            let error = if result_text.is_empty() { None } else { Some(result_text.as_str()) };
            changed = end_subagent_value(&mut list[sub_idx], "failed", &now, error) || changed;
        }
    }
    let change = if changed {
        let owner_turn = turn_of(&state, &call_id);
        subagent_change(&mut state, owner_turn.as_deref())
    } else {
        None
    };
    fold_out(&state, change)
}

fn fold_opencode_child_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let mut launches: Vec<(String, Value)> = request
        .get("launches")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.clone()))
                })
                .collect()
        })
        .unwrap_or_default();
    let out = |state: &FoldState, launches: &Vec<(String, Value)>, change: Option<Value>| -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("state".to_string(), Value::String(fold_state_value(state).to_string()));
        result.insert(
            "launches".to_string(),
            Value::String(
                Value::Array(
                    launches
                        .iter()
                        .map(|(id, launch)| serde_json::json!([id, launch]))
                        .collect::<Vec<Value>>(),
                )
                .to_string(),
            ),
        );
        result.insert(
            "change".to_string(),
            Value::String(change.map(|value| value.to_string()).unwrap_or_else(|| "null".to_string())),
        );
        Ok(Value::Object(result))
    };
    let empty_params = Map::new();
    let params = request.get("params").and_then(Value::as_object).unwrap_or(&empty_params);
    let Some(child_id) = params.get("childSessionId").and_then(Value::as_str) else {
        return out(&state, &launches, None);
    };
    let child_id = child_id.to_string();
    let depth = params.get("depth").and_then(Value::as_f64).unwrap_or(0.0);
    let nested = params.get("depth").is_some_and(Value::is_number) && depth > 1.0;
    if nested {
        if let Some(parent_id) = params.get("parentSessionId").and_then(Value::as_str) {
            if !state.aliases.iter().any(|(known, _)| known == &child_id) {
                let top = state
                    .aliases
                    .iter()
                    .find(|(known, _)| known == parent_id)
                    .map(|(_, target)| target.clone())
                    .unwrap_or_else(|| parent_id.to_string());
                if state.turn_of.iter().any(|(known, _)| known == &top) {
                    state.aliases.push((child_id.clone(), top));
                }
            }
        }
    }
    let id = state
        .aliases
        .iter()
        .find(|(known, _)| known == &child_id)
        .map(|(_, target)| target.clone())
        .unwrap_or_else(|| child_id.clone());
    let child_title = params.get("title").and_then(Value::as_str).unwrap_or("").to_string();
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let limit = step_limit_of(request);
    let stream_limit = request.get("streamLimit").and_then(Value::as_u64).unwrap_or(2000) as usize;
    let params_type = params.get("type").and_then(Value::as_str).unwrap_or("").to_string();
    if params_type == "status" {
        if nested {
            return out(&state, &launches, None);
        }
        let status = params.get("status").and_then(Value::as_str).unwrap_or("");
        if status == "created" || status == "running" {
            if let Some((turn_idx, sub_idx)) = find_subagent(&state, &id) {
                let current_status = state.turns[turn_idx]
                    .1
                    .get("subagents")
                    .and_then(Value::as_array)
                    .and_then(|list| list.get(sub_idx))
                    .and_then(|subagent| subagent.get("status"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string();
                if current_status == "running" {
                    return out(&state, &launches, None);
                }
                if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
                    if let Some(record) = list[sub_idx].as_object_mut() {
                        record.insert("status".to_string(), Value::String("running".to_string()));
                        record.insert("endedAt".to_string(), Value::Null);
                        record.insert("error".to_string(), Value::Null);
                    }
                }
                let turn_id = turn_of(&state, &id);
                let change = subagent_change(&mut state, turn_id.as_deref());
                return out(&state, &launches, change);
            }
            let turn_id = request.get("turnId").and_then(Value::as_str);
            let Some(turn_id) = turn_id else {
                return out(&state, &launches, None);
            };
            let launch_pos = launches.iter().position(|(_, launch)| {
                launch.get("title").and_then(Value::as_str) == Some(child_title.as_str())
            });
            let launch = launch_pos.map(|pos| launches.remove(pos).1);
            let mut subagent = serde_json::json!({
                "id": id,
                "title": child_title,
                "agentType": launch.as_ref().and_then(|value| value.get("agentType")).cloned().unwrap_or(Value::Null),
                "prompt": launch.as_ref().and_then(|value| value.get("prompt")).cloned().unwrap_or(Value::Null),
                "status": "running",
                "startedAt": now,
                "endedAt": Value::Null,
                "steps": [],
                "error": Value::Null,
            });
            if launch.as_ref().and_then(|value| value.get("background")).and_then(Value::as_bool) == Some(true) {
                if let Some(record) = subagent.as_object_mut() {
                    record.insert("background".to_string(), Value::Bool(true));
                }
            }
            let change = start_subagent_state(&mut state, turn_id, subagent);
            return out(&state, &launches, change);
        }
        let Some((turn_idx, sub_idx)) = find_subagent(&state, &id) else {
            return out(&state, &launches, None);
        };
        state.streams.retain(|(known, _)| known != &id);
        let error_message = params
            .get("error")
            .and_then(Value::as_object)
            .and_then(|record| record.get("message"))
            .and_then(Value::as_str)
            .map(|text| text.to_string());
        let ended_status = match status {
            "completed" => Some("completed"),
            "failed" => Some("failed"),
            "interrupted" => Some("stopped"),
            _ => None,
        };
        let Some(ended_status) = ended_status else {
            return out(&state, &launches, None);
        };
        let mut ended = false;
        if let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) {
            ended = end_subagent_value(
                &mut list[sub_idx],
                ended_status,
                &now,
                error_message.as_deref(),
            );
        }
        let turn_id = turn_of(&state, &id);
        let change = if ended {
            subagent_change(&mut state, turn_id.as_deref())
        } else {
            None
        };
        return out(&state, &launches, change);
    }
    if params_type != "update" {
        return out(&state, &launches, None);
    }
    let Some((turn_idx, sub_idx)) = find_subagent(&state, &id) else {
        return out(&state, &launches, None);
    };
    let sub_status = state.turns[turn_idx]
        .1
        .get("subagents")
        .and_then(Value::as_array)
        .and_then(|list| list.get(sub_idx))
        .and_then(|subagent| subagent.get("status"))
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    if sub_status != "running" {
        return out(&state, &launches, None);
    }
    let Some(update) = params.get("update").and_then(Value::as_object).cloned() else {
        return out(&state, &launches, None);
    };
    let update_kind = update.get("sessionUpdate").and_then(Value::as_str).unwrap_or("").to_string();
    if update_kind == "tool_call" || update_kind == "tool_call_update" {
        let Some(tool_call_id) = update.get("toolCallId").and_then(Value::as_str).map(|text| text.to_string()) else {
            return out(&state, &launches, None);
        };
        let previous_step = state.turns[turn_idx]
            .1
            .get("subagents")
            .and_then(Value::as_array)
            .and_then(|list| list.get(sub_idx))
            .and_then(|subagent| subagent.get("steps"))
            .and_then(Value::as_array)
            .and_then(|steps| steps.iter().find(|step| step.get("id").and_then(Value::as_str) == Some(tool_call_id.as_str())))
            .cloned();
        let input = update.get("rawInput").and_then(Value::as_object).cloned();
        let title_text = update.get("title").and_then(Value::as_str).unwrap_or("").to_string();
        let first = acp_first_string(
            input.as_ref(),
            &["command", "cmd", "filePath", "path", "pattern", "query", "url"],
        );
        let target = match first {
            Some(text) => text,
            None => {
                let prefix = format!("{child_title}: ");
                if !child_title.is_empty() && title_text.starts_with(&prefix) {
                    title_text[prefix.len()..].to_string()
                } else {
                    title_text.clone()
                }
            }
        };
        let kind = match update.get("kind") {
            None => previous_step
                .as_ref()
                .and_then(|step| step.get("kind"))
                .and_then(Value::as_str)
                .map(|text| text.to_string())
                .unwrap_or_else(|| request.get("acpKind").and_then(Value::as_str).unwrap_or("tool").to_string()),
            Some(_) => request.get("acpKind").and_then(Value::as_str).unwrap_or("tool").to_string(),
        };
        let previous_text = previous_step
            .as_ref()
            .and_then(|step| step.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let text = if !target.is_empty() { target } else { previous_text };
        if let Some(previous) = &previous_step {
            let previous_kind = previous.get("kind").and_then(Value::as_str).unwrap_or("");
            let previous_text_value = previous.get("text").and_then(Value::as_str).unwrap_or("");
            if previous_kind == kind && previous_text_value == text.trim() {
                return out(&state, &launches, None);
            }
        }
        state.streams.retain(|(known, _)| known != &id);
        // Note: TS clears only this subagent's stream entry via streams.get(id)?.clear()
        // (keeps the empty map entry); removal here is equivalent for lookups.
        let step = serde_json::json!({ "id": tool_call_id, "kind": kind, "text": text });
        let pushed = {
            let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) else {
                return out(&state, &launches, None);
            };
            push_step_value(&mut list[sub_idx], &step, limit)
        };
        let turn_id = turn_of(&state, &id);
        let change = if pushed {
            subagent_change(&mut state, turn_id.as_deref())
        } else {
            None
        };
        return out(&state, &launches, change);
    }
    let chunk_kind = match update_kind.as_str() {
        "agent_message_chunk" => Some("text"),
        "agent_thought_chunk" => Some("thinking"),
        _ => None,
    };
    let Some(chunk_kind) = chunk_kind else {
        return out(&state, &launches, None);
    };
    let chunk = update
        .get("content")
        .and_then(Value::as_object)
        .and_then(|record| record.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if chunk.is_empty() {
        return out(&state, &launches, None);
    }
    let prefix = format!("{id}:{chunk_kind}:");
    let stream_entry: Vec<(String, String)> = {
        let entry = state
            .streams
            .iter()
            .find(|(known, _)| known == &id)
            .map(|(_, entries)| entries.clone())
            .unwrap_or_default();
        entry
    };
    let step_id = match update.get("messageId").and_then(Value::as_str) {
        Some(message_id) => format!("{prefix}{message_id}"),
        None => stream_entry
            .iter()
            .find(|(known, _)| known.starts_with(&prefix))
            .map(|(known, _)| known.clone())
            .unwrap_or_else(|| format!("{prefix}{now}")),
    };
    let previous = stream_entry
        .iter()
        .find(|(known, _)| known == &step_id)
        .map(|(_, text)| text.clone())
        .unwrap_or_default();
    if previous.encode_utf16().count() >= stream_limit {
        return out(&state, &launches, None);
    }
    let combined = format!("{previous}{chunk}");
    if let Some((_, entries)) = state.streams.iter_mut().find(|(known, _)| known == &id) {
        if let Some(existing) = entries.iter_mut().find(|(known, _)| known == &step_id) {
            existing.1 = combined.clone();
        } else {
            entries.push((step_id.clone(), combined.clone()));
        }
    } else {
        state.streams.push((id.clone(), vec![(step_id.clone(), combined.clone())]));
    }
    let started = !state.turns[turn_idx]
        .1
        .get("subagents")
        .and_then(Value::as_array)
        .and_then(|list| list.get(sub_idx))
        .and_then(|subagent| subagent.get("steps"))
        .and_then(Value::as_array)
        .is_some_and(|steps| steps.iter().any(|step| step.get("id").and_then(Value::as_str) == Some(step_id.as_str())));
    let step = serde_json::json!({ "id": step_id, "kind": chunk_kind, "text": combined });
    let pushed = {
        let Some(list) = state.turns[turn_idx].1.get_mut("subagents").and_then(Value::as_array_mut) else {
            return out(&state, &launches, None);
        };
        push_step_value(&mut list[sub_idx], &step, limit)
    };
    let turn_id = turn_of(&state, &id);
    let change = if pushed && started {
        subagent_change(&mut state, turn_id.as_deref())
    } else {
        None
    };
    out(&state, &launches, change)
}

fn mark_opencode_background_op(request: &Value) -> Result<Value, String> {
    let mut state = parse_fold_state(request)?;
    let status = request.get("metadataStatus").and_then(Value::as_str).unwrap_or("");
    let Some(session_id) = request.get("sessionId").and_then(Value::as_str) else {
        return fold_out(&state, None);
    };
    if status != "running" {
        return fold_out(&state, None);
    }
    let Some((turn_idx, sub_idx)) = find_subagent(&state, session_id) else {
        return fold_out(&state, None);
    };
    let already = state.turns[turn_idx]
        .1
        .get("subagents")
        .and_then(Value::as_array)
        .and_then(|list| list.get(sub_idx))
        .is_some_and(|subagent| {
            subagent.get("background").and_then(Value::as_bool) == Some(true)
                || subagent.get("status").and_then(Value::as_str) != Some("running")
        });
    if already {
        return fold_out(&state, None);
    }
    let subagent_id_value = {
        let list = state.turns[turn_idx]
            .1
            .get_mut("subagents")
            .and_then(Value::as_array_mut)
            .expect("subagents list");
        if let Some(record) = list[sub_idx].as_object_mut() {
            record.insert("background".to_string(), Value::Bool(true));
        }
        subagent_id(&list[sub_idx])
    };
    let turn_id = turn_of(&state, &subagent_id_value);
    let change = subagent_change(&mut state, turn_id.as_deref());
    fold_out(&state, change)
}

fn fc_pairs(value: Option<&Value>) -> Vec<(String, Value)> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.clone()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn fc_get<'a>(pairs: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    pairs.iter().find(|(known, _)| known == key).map(|(_, value)| value)
}

fn fc_set(pairs: &mut Vec<(String, Value)>, key: &str, value: Value) {
    if let Some(entry) = pairs.iter_mut().find(|(known, _)| known == key) {
        entry.1 = value;
    } else {
        pairs.push((key.to_string(), value));
    }
}

fn fc_delete(pairs: &mut Vec<(String, Value)>, key: &str) {
    pairs.retain(|(known, _)| known != key);
}

fn fold_claude_task(request: &Value) -> Result<Value, String> {
    let serialized = request
        .get("serialized")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let now = request.get("now").and_then(Value::as_str).unwrap_or("").to_string();
    let step_limit = request.get("stepLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let mut turns: Vec<(String, Value)> = fc_pairs(serialized.get("turns"));
    let mut turn_of: Vec<(String, Value)> = fc_pairs(serialized.get("turnOf"));
    let mut aliases: Vec<(String, Value)> = fc_pairs(serialized.get("aliases"));
    let mut streams: Vec<(String, Value)> = fc_pairs(serialized.get("streams"));
    let text_of = |record: &Map<String, Value>, key: &str| -> String {
        record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    };
    let finish = |turns: &Vec<(String, Value)>,
                  turn_of: &Vec<(String, Value)>,
                  aliases: &Vec<(String, Value)>,
                  streams: &Vec<(String, Value)>,
                  change: Option<Value>|
     -> Result<Value, String> {
        let pairs_json = |pairs: &Vec<(String, Value)>| -> Value {
            Value::Array(
                pairs
                    .iter()
                    .map(|(key, value)| Value::Array(vec![Value::String(key.clone()), value.clone()]))
                    .collect(),
            )
        };
        let state = serde_json::json!({
            "turns": pairs_json(turns),
            "turnOf": pairs_json(turn_of),
            "aliases": pairs_json(aliases),
            "streams": pairs_json(streams),
        });
        let mut out = Map::new();
        out.insert("state".to_string(), Value::String(state.to_string()));
        out.insert(
            "change".to_string(),
            Value::String(change.map_or("null".to_string(), |value| value.to_string())),
        );
        Ok(Value::Object(out))
    };
    let Some(message_record) = message.as_object().cloned() else {
        return finish(&turns, &turn_of, &aliases, &streams, None);
    };
    if text_of(&message_record, "type") != "system" {
        return finish(&turns, &turn_of, &aliases, &streams, None);
    }
    let subtype = text_of(&message_record, "subtype");
    let task_id = message_record.get("task_id").and_then(Value::as_str).map(|text| text.to_string());
    let tool_use_raw = message_record.get("tool_use_id").cloned();
    if subtype == "task_started" {
        if let (Some(task), Some(tool_use)) = (
            task_id.clone(),
            tool_use_raw.as_ref().and_then(Value::as_str).map(|text| text.to_string()),
        ) {
            if fc_get(&turn_of, &tool_use).is_some() {
                fc_set(&mut aliases, &task, Value::String(tool_use));
            }
        }
    }
    let tool_use_id: Option<Value> = match &tool_use_raw {
        None | Some(Value::Null) => task_id
            .as_ref()
            .and_then(|task| fc_get(&aliases, task))
            .cloned(),
        Some(value) => Some(value.clone()),
    };
    let Some(tool_use_text) = tool_use_id.as_ref().and_then(Value::as_str).map(|text| text.to_string()) else {
        return finish(&turns, &turn_of, &aliases, &streams, None);
    };
    let Some(turn_id) = fc_get(&turn_of, &tool_use_text)
        .and_then(Value::as_str)
        .map(|text| text.to_string())
    else {
        return finish(&turns, &turn_of, &aliases, &streams, None);
    };
    let subagent_index = {
        let Some(turn_value) = fc_get(&turns, &turn_id) else {
            return finish(&turns, &turn_of, &aliases, &streams, None);
        };
        let Some(turn_record) = turn_value.as_object() else {
            return finish(&turns, &turn_of, &aliases, &streams, None);
        };
        let Some(subagents) = turn_record.get("subagents").and_then(Value::as_array) else {
            return finish(&turns, &turn_of, &aliases, &streams, None);
        };
        subagents.iter().position(|entry| {
            entry.as_object().is_some_and(|record| text_of(record, "id") == tool_use_text)
        })
    };
    let Some(subagent_index) = subagent_index else {
        return finish(&turns, &turn_of, &aliases, &streams, None);
    };
    let subagent_change = |turns: &mut Vec<(String, Value)>,
                           turn_of: &mut Vec<(String, Value)>,
                           aliases: &mut Vec<(String, Value)>,
                           streams: &mut Vec<(String, Value)>,
                           turn_id: &str|
     -> Option<Value> {
        let turn_value = fc_get(turns, turn_id)?.clone();
        let turn_record = turn_value.as_object()?.clone();
        let subagents = turn_record.get("subagents").and_then(Value::as_array)?.clone();
        let ended = turn_record.get("ended").and_then(Value::as_bool) == Some(true);
        let change = serde_json::json!({ "turnId": turn_id, "subagents": subagents.clone() });
        let all_done = subagents.iter().all(|entry| {
            entry.as_object().and_then(|record| record.get("status")).and_then(Value::as_str) != Some("running")
        });
        if ended && all_done {
            fc_delete(turns, turn_id);
            for subagent in &subagents {
                if let Some(record) = subagent.as_object() {
                    let id = text_of(record, "id");
                    fc_delete(turn_of, &id);
                    fc_delete(streams, &id);
                }
            }
            let known: Vec<String> = turn_of
                .iter()
                .map(|(key, _)| key.clone())
                .collect();
            aliases.retain(|(_, value)| value.as_str().is_some_and(|id| known.contains(&id.to_string())));
        }
        Some(change)
    };
    if subtype == "task_started" || subtype == "task_updated" {
        let backgrounded = message_record.get("is_backgrounded").and_then(Value::as_bool) == Some(true)
            || message_record
                .get("patch")
                .and_then(Value::as_object)
                .and_then(|patch| patch.get("is_backgrounded"))
                .and_then(Value::as_bool)
                == Some(true);
        let already_background = {
            let turn_value = fc_get(&turns, &turn_id).cloned().unwrap_or(Value::Null);
            turn_value
                .as_object()
                .and_then(|record| record.get("subagents"))
                .and_then(Value::as_array)
                .and_then(|list| list.get(subagent_index))
                .and_then(Value::as_object)
                .and_then(|record| record.get("background"))
                .and_then(Value::as_bool)
                == Some(true)
        };
        if !backgrounded || already_background {
            return finish(&turns, &turn_of, &aliases, &streams, None);
        }
        if let Some(turn_value) = fc_get(&turns, &turn_id).cloned() {
            if let Some(turn_record) = turn_value.as_object() {
                if let Some(subagents) = turn_record.get("subagents").and_then(Value::as_array) {
                    let mut updated = subagents.clone();
                    if let Some(entry) = updated.get_mut(subagent_index) {
                        if let Some(record) = entry.as_object_mut() {
                            record.insert("background".to_string(), Value::Bool(true));
                        }
                    }
                    let mut new_turn = turn_record.clone();
                    new_turn.insert("subagents".to_string(), Value::Array(updated));
                    fc_set(&mut turns, &turn_id, Value::Object(new_turn));
                }
            }
        }
        let change = subagent_change(&mut turns, &mut turn_of, &mut aliases, &mut streams, &turn_id);
        return finish(&turns, &turn_of, &aliases, &streams, change);
    }
    if subtype != "task_notification" {
        return finish(&turns, &turn_of, &aliases, &streams, None);
    }
    let summary = message_record
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status_text = text_of(&message_record, "status");
    {
        let Some(turn_value) = fc_get(&turns, &turn_id).cloned() else {
            return finish(&turns, &turn_of, &aliases, &streams, None);
        };
        let Some(turn_record) = turn_value.as_object().cloned() else {
            return finish(&turns, &turn_of, &aliases, &streams, None);
        };
        let mut subagents = turn_record
            .get("subagents")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if status_text == "completed" {
            let subagent_id = subagents
                .get(subagent_index)
                .and_then(Value::as_object)
                .map(|record| text_of(record, "id"))
                .unwrap_or_default();
            let trimmed = summary.trim().to_string();
            let skip = subagents.get(subagent_index).and_then(Value::as_object).is_some_and(|record| {
                let steps = record.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
                match steps.last().and_then(Value::as_object) {
                    Some(last) => {
                        text_of(last, "kind") == "text"
                            && text_of(last, "id") != format!("{subagent_id}:result")
                            && text_of(last, "text") == trimmed
                    }
                    None => false,
                }
            });
            if !skip && !trimmed.is_empty() {
                if let Some(entry) = subagents.get_mut(subagent_index) {
                    if let Some(record) = entry.as_object_mut() {
                        let mut steps = record.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
                        let step = serde_json::json!({
                            "id": format!("{subagent_id}:result"),
                            "kind": "text",
                            "text": trimmed,
                        });
                        if let Some(existing) = steps.iter_mut().find(|candidate| {
                            candidate.as_object().is_some_and(|step_record| {
                                text_of(step_record, "id") == format!("{subagent_id}:result")
                            })
                        }) {
                            *existing = step;
                        } else {
                            steps.push(step);
                        }
                        if steps.len() > step_limit {
                            let excess = steps.len() - step_limit;
                            steps.drain(0..excess);
                        }
                        record.insert("steps".to_string(), Value::Array(steps));
                    }
                }
            }
        }
        let end_status = if status_text == "completed" {
            "completed"
        } else if status_text == "failed" {
            "failed"
        } else {
            "stopped"
        };
        if let Some(entry) = subagents.get_mut(subagent_index) {
            if let Some(record) = entry.as_object_mut() {
                if text_of(record, "status") == "running" {
                    record.insert("status".to_string(), Value::String(end_status.to_string()));
                    record.insert("endedAt".to_string(), Value::String(now.clone()));
                    if status_text != "completed" && !summary.is_empty() {
                        record.insert("error".to_string(), Value::String(summary.clone()));
                    }
                }
            }
        }
        let mut new_turn = turn_record.clone();
        new_turn.insert("subagents".to_string(), Value::Array(subagents));
        fc_set(&mut turns, &turn_id, Value::Object(new_turn));
    }
    let change = subagent_change(&mut turns, &mut turn_of, &mut aliases, &mut streams, &turn_id);
    finish(&turns, &turn_of, &aliases, &streams, change)
}

fn su_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn su_state_result(state: &Value, change: &Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("state".to_string(), Value::String(state.to_string()));
    result.insert("change".to_string(), Value::String(change.to_string()));
    Ok(Value::Object(result))
}

fn su_clamp_text(value: &str, limit: i64, one_line: bool) -> String {
    let collapsed = if one_line {
        value.split_whitespace().collect::<Vec<&str>>().join(" ")
    } else {
        value.to_string()
    };
    let trimmed = collapsed.trim();
    trimmed.chars().take(limit.max(0) as usize).collect()
}

fn su_nullable_text(value: Option<&Value>, limit: i64, one_line: bool) -> Value {
    match value {
        Some(Value::String(text)) => {
            let clamped = su_clamp_text(text, limit, one_line);
            if clamped.is_empty() {
                Value::Null
            } else {
                Value::String(clamped)
            }
        }
        _ => Value::Null,
    }
}

fn su_is_identifier(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str).map_or(false, |text| {
        !text.is_empty() && (text.chars().count() as i64) <= 128
    })
}

fn su_clamp_subagents(subagents: &[Value]) -> Option<Vec<Value>> {
    let mut result: Vec<Value> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    for subagent in subagents {
        if result.len() >= 24 {
            break;
        }
        let Some(record) = subagent.as_object() else {
            continue;
        };
        if !su_is_identifier(record.get("id")) {
            continue;
        }
        let id = record.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if ids.contains(&id) {
            continue;
        }
        ids.push(id.clone());
        let mut steps: Vec<Value> = Vec::new();
        if let Some(Value::Array(step_items)) = record.get("steps") {
            for step in step_items {
                let Some(step_record) = step.as_object() else {
                    continue;
                };
                let text_raw = step_record.get("text").and_then(Value::as_str).unwrap_or("");
                let text = su_clamp_text(text_raw, 500, true);
                if !text.is_empty() && su_is_identifier(step_record.get("id")) {
                    let mut entry = Map::new();
                    entry.insert("id".to_string(), step_record.get("id").cloned().unwrap_or(Value::Null));
                    entry.insert("kind".to_string(), step_record.get("kind").cloned().unwrap_or(Value::Null));
                    entry.insert("text".to_string(), Value::String(text));
                    steps.push(Value::Object(entry));
                }
            }
        }
        let kept_steps: Vec<Value> = steps.iter().rev().take(40).rev().cloned().collect();
        let started_at = record
            .get("startedAt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(160)
            .collect::<String>();
        let ended_at = match record.get("endedAt") {
            Some(Value::String(text)) => Value::String(text.chars().take(160).collect()),
            _ => Value::Null,
        };
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(id));
        out.insert(
            "title".to_string(),
            Value::String(su_clamp_text(record.get("title").and_then(Value::as_str).unwrap_or(""), 300, true)),
        );
        out.insert("agentType".to_string(), su_nullable_text(record.get("agentType"), 80, true));
        out.insert("prompt".to_string(), su_nullable_text(record.get("prompt"), 2_000, false));
        out.insert("status".to_string(), record.get("status").cloned().unwrap_or(Value::Null));
        out.insert("startedAt".to_string(), Value::String(started_at));
        out.insert("endedAt".to_string(), ended_at);
        out.insert("steps".to_string(), Value::Array(kept_steps));
        out.insert("error".to_string(), su_nullable_text(record.get("error"), 500, true));
        if record.get("background") == Some(&Value::Bool(true)) {
            out.insert("background".to_string(), Value::Bool(true));
        }
        result.push(Value::Object(out));
    }
    if result.is_empty() {
        None
    } else {
        Some(result)
    }
}

fn su_pairs(value: &Value) -> Vec<(String, Value)> {
    match value.as_array() {
        Some(items) => items
            .iter()
            .filter_map(|item| {
                let pair = item.as_array()?;
                let key = pair.first()?.as_str()?.to_string();
                Some((key, pair.get(1).cloned().unwrap_or(Value::Null)))
            })
            .collect(),
        None => Vec::new(),
    }
}

fn su_pairs_value(pairs: &[(String, Value)]) -> Value {
    Value::Array(
        pairs
            .iter()
            .map(|(key, value)| Value::Array(vec![Value::String(key.clone()), value.clone()]))
            .collect(),
    )
}

fn su_find<'a>(pairs: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    pairs.iter().find(|(known, _)| known == key).map(|(_, value)| value)
}

fn su_subagent_change(state: &Map<String, Value>, turn_id: &str) -> (Map<String, Value>, Option<Value>) {
    let mut turns = su_pairs(state.get("turns").unwrap_or(&Value::Null));
    let mut turn_of = su_pairs(state.get("turnOf").unwrap_or(&Value::Null));
    let mut aliases = su_pairs(state.get("aliases").unwrap_or(&Value::Null));
    let mut streams = su_pairs(state.get("streams").unwrap_or(&Value::Null));
    let turn = su_find(&turns, turn_id).and_then(Value::as_object).cloned();
    let Some(turn) = turn else {
        let mut out = state.clone();
        return (out, None);
    };
    let subagents_raw = turn.get("subagents").and_then(Value::as_array).cloned().unwrap_or_default();
    let subagents = su_clamp_subagents(&subagents_raw).unwrap_or_default();
    if turn.get("ended") == Some(&Value::Bool(true))
        && subagents_raw.iter().all(|entry| {
            entry.as_object().and_then(|record| record.get("status")).and_then(Value::as_str) != Some("running")
        })
    {
        turns.retain(|(id, _)| id != turn_id);
        for subagent in &subagents_raw {
            if let Some(record) = subagent.as_object() {
                let sid = record.get("id").and_then(Value::as_str).unwrap_or("");
                turn_of.retain(|(key, _)| key != sid);
                streams.retain(|(key, _)| key != sid);
            }
        }
        let live_ids: Vec<String> = turn_of.iter().map(|(key, _)| key.clone()).collect();
        aliases.retain(|(_, target)| live_ids.contains(&target.as_str().unwrap_or("").to_string()));
    }
    let mut change = Map::new();
    change.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    change.insert("subagents".to_string(), Value::Array(subagents));
    let mut out = state.clone();
    out.insert("turns".to_string(), su_pairs_value(&turns));
    out.insert("turnOf".to_string(), su_pairs_value(&turn_of));
    out.insert("aliases".to_string(), su_pairs_value(&aliases));
    out.insert("streams".to_string(), su_pairs_value(&streams));
    (out, Some(Value::Object(change)))
}

fn su_op_subagent_change(request: &Value) -> Result<Value, String> {
    let state = request.get("state").and_then(Value::as_object).cloned().unwrap_or_default();
    let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("");
    if turn_id.is_empty() || su_find(&su_pairs(state.get("turns").unwrap_or(&Value::Null)), turn_id).is_none() {
        let mut result = Map::new();
        result.insert("state".to_string(), Value::String(Value::Object(state).to_string()));
        result.insert("change".to_string(), Value::String("null".to_string()));
        return Ok(Value::Object(result));
    }
    let (next_state, change) = su_subagent_change(&state, turn_id);
    su_state_result(
        &Value::Object(next_state),
        &change.unwrap_or(Value::Null),
    )
}

fn su_op_subagent_for(request: &Value) -> Result<Value, String> {
    let state = request.get("state").and_then(Value::as_object).cloned().unwrap_or_default();
    let id = request.get("id").and_then(Value::as_str).unwrap_or("");
    if id.is_empty() {
        return su_string_result("null".to_string());
    }
    let turn_of = su_pairs(state.get("turnOf").unwrap_or(&Value::Null));
    let Some(turn_id) = su_find(&turn_of, id).and_then(Value::as_str).map(|text| text.to_string()) else {
        return su_string_result("null".to_string());
    };
    let turns = su_pairs(state.get("turns").unwrap_or(&Value::Null));
    let found = su_find(&turns, &turn_id)
        .and_then(Value::as_object)
        .and_then(|turn| turn.get("subagents"))
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .find(|entry| entry.as_object().and_then(|record| record.get("id")).and_then(Value::as_str) == Some(id))
                .cloned()
        });
    match found {
        Some(subagent) => su_string_result(subagent.to_string()),
        None => su_string_result("null".to_string()),
    }
}

fn su_op_start_subagent(request: &Value) -> Result<Value, String> {
    let mut state = request.get("state").and_then(Value::as_object).cloned().unwrap_or_default();
    let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("").to_string();
    let subagent = request.get("subagent").cloned().unwrap_or(Value::Null);
    let mut turns = su_pairs(state.get("turns").unwrap_or(&Value::Null));
    if let Some(existing) = su_find(&turns, &turn_id).and_then(Value::as_object).cloned() {
        let mut next = existing.clone();
        let mut items = next.get("subagents").and_then(Value::as_array).cloned().unwrap_or_default();
        items.push(subagent.clone());
        next.insert("subagents".to_string(), Value::Array(items));
        if let Some(pos) = turns.iter().position(|(id, _)| id == &turn_id) {
            turns[pos].1 = Value::Object(next);
        } else {
            turns.push((turn_id.clone(), Value::Object(next)));
        }
    } else {
        let mut turn = Map::new();
        turn.insert("subagents".to_string(), Value::Array(vec![subagent.clone()]));
        turn.insert("ended".to_string(), Value::Bool(false));
        turns.push((turn_id.clone(), Value::Object(turn)));
    }
    let subagent_id = subagent
        .as_object()
        .and_then(|record| record.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut turn_of = su_pairs(state.get("turnOf").unwrap_or(&Value::Null));
    turn_of.retain(|(key, _)| key != &subagent_id);
    turn_of.push((subagent_id, Value::String(turn_id.clone())));
    state.insert("turns".to_string(), su_pairs_value(&turns));
    state.insert("turnOf".to_string(), su_pairs_value(&turn_of));
    let (next_state, change) = su_subagent_change(&state, &turn_id);
    su_state_result(&Value::Object(next_state), &change.unwrap_or(Value::Null))
}

fn su_op_drop_subagent(request: &Value) -> Result<Value, String> {
    let mut state = request.get("state").and_then(Value::as_object).cloned().unwrap_or_default();
    let id = request.get("id").and_then(Value::as_str).unwrap_or("");
    let turn_of = su_pairs(state.get("turnOf").unwrap_or(&Value::Null));
    let Some(turn_id) = su_find(&turn_of, id).and_then(Value::as_str).map(|text| text.to_string()) else {
        let mut result = Map::new();
        result.insert("state".to_string(), Value::String(Value::Object(state).to_string()));
        result.insert("change".to_string(), Value::String("null".to_string()));
        return Ok(Value::Object(result));
    };
    let mut turns = su_pairs(state.get("turns").unwrap_or(&Value::Null));
    if let Some(existing) = su_find(&turns, &turn_id).and_then(Value::as_object).cloned() {
        let mut next = existing.clone();
        let items = next
            .get("subagents")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| entry.as_object().and_then(|record| record.get("id")).and_then(Value::as_str) != Some(id))
            .collect();
        next.insert("subagents".to_string(), Value::Array(items));
        if let Some(pos) = turns.iter().position(|(id, _)| id == &turn_id) {
            turns[pos].1 = Value::Object(next);
        }
        state.insert("turns".to_string(), su_pairs_value(&turns));
    }
    let mut turn_of_next = su_pairs(state.get("turnOf").unwrap_or(&Value::Null));
    turn_of_next.retain(|(key, _)| key != id);
    state.insert("turnOf".to_string(), su_pairs_value(&turn_of_next));
    let mut streams = su_pairs(state.get("streams").unwrap_or(&Value::Null));
    streams.retain(|(key, _)| key != id);
    state.insert("streams".to_string(), su_pairs_value(&streams));
    let (next_state, change) = su_subagent_change(&state, &turn_id);
    su_state_result(&Value::Object(next_state), &change.unwrap_or(Value::Null))
}

fn su_op_codex_agent_name(request: &Value) -> Result<Value, String> {
    let Some(path) = request.get("agentPath").and_then(Value::as_str) else {
        return su_string_result("null".to_string());
    };
    let found = path
        .split('/')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .last();
    match found {
        Some(text) => su_string_result(text.to_string()),
        None => su_string_result("null".to_string()),
    }
}

fn su_op_codex_subagent_status(request: &Value) -> Result<Value, String> {
    let status = request.get("status").and_then(Value::as_str).unwrap_or("");
    let mapped = match status {
        "completed" => Some("completed"),
        "errored" | "failed" => Some("failed"),
        "shutdown" | "notFound" | "interrupted" => Some("stopped"),
        _ => None,
    };
    match mapped {
        Some(text) => su_string_result(text.to_string()),
        None => su_string_result("null".to_string()),
    }
}

fn su_field_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn su_lines_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<&str>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn su_op_codex_child_step(request: &Value) -> Result<Value, String> {
    let item = request.get("item").and_then(Value::as_object).cloned().unwrap_or_default();
    let Some(id) = item.get("id").and_then(Value::as_str).map(|text| text.to_string()) else {
        return su_string_result("null".to_string());
    };
    let make = |kind: &str, text: String| -> Result<Value, String> {
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(id.clone()));
        out.insert("kind".to_string(), Value::String(kind.to_string()));
        out.insert("text".to_string(), Value::String(text));
        su_string_result(Value::Object(out).to_string())
    };
    match item.get("type").and_then(Value::as_str).unwrap_or("") {
        "commandExecution" => make("command", su_field_text(&item, "command")),
        "fileChange" => {
            let text = match item.get("changes") {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|entry| entry.as_object().map_or_else(String::new, |record| su_field_text(record, "path")))
                    .collect::<Vec<String>>()
                    .join(", "),
                _ => String::new(),
            };
            make("edit", text)
        }
        "webSearch" => {
            let query = su_field_text(&item, "query");
            let url = item
                .get("action")
                .and_then(Value::as_object)
                .map_or_else(String::new, |action| su_field_text(action, "url"));
            make("web", if query.is_empty() { url } else { query })
        }
        "imageView" => make("read", su_field_text(&item, "path")),
        "mcpToolCall" | "dynamicToolCall" => make("tool", su_field_text(&item, "tool")),
        "agentMessage" => make("text", su_field_text(&item, "text")),
        "reasoning" => {
            let summary = su_lines_text(item.get("summary"));
            let text = if summary.is_empty() {
                su_lines_text(item.get("content"))
            } else {
                summary
            };
            make("thinking", text)
        }
        _ => su_string_result("null".to_string()),
    }
}

fn su_op_serialize_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let field = |key: &str| record.get(key).cloned().unwrap_or(Value::Array(Vec::new()));
    let turns_raw = field("turns");
    let turns: Vec<Value> = turns_raw
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| entry.as_array().cloned())
                .filter(|pair| pair.len() == 2)
                .map(|pair| {
                    let turn = pair[1].as_object().cloned().unwrap_or_default();
                    let mut cleaned = Map::new();
                    cleaned.insert(
                        "subagents".to_string(),
                        turn.get("subagents").cloned().unwrap_or(Value::Array(Vec::new())),
                    );
                    cleaned.insert(
                        "ended".to_string(),
                        turn.get("ended").cloned().unwrap_or(Value::Bool(false)),
                    );
                    Value::Array(vec![pair[0].clone(), Value::Object(cleaned)])
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("turns".to_string(), Value::Array(turns));
    out.insert("turnOf".to_string(), field("turnOf"));
    out.insert("aliases".to_string(), field("aliases"));
    out.insert("streams".to_string(), field("streams"));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "serializeSubagentState" => su_op_serialize_state(&request),
        "foldClaudeTask" => fold_claude_task(&request),
        "subagentChange" => su_op_subagent_change(&request),
        "subagentFor" => su_op_subagent_for(&request),
        "startSubagent" => su_op_start_subagent(&request),
        "dropSubagent" => su_op_drop_subagent(&request),
        "codexAgentName" => su_op_codex_agent_name(&request),
        "codexSubagentStatus" => su_op_codex_subagent_status(&request),
        "codexChildStep" => su_op_codex_child_step(&request),
        "toolStep" => tool_step(&request),
        "pushStep" => push_step(&request),
        "reportSkip" => report_skip(&request),
        "endDecision" => end_decision(&request),
        "resultJoin" => result_join(&request),
        "stopVerdict" => stop_verdict(&request),
        "foldCodexItem" => fold_codex_item_op(&request),
        "foldCodexActivity" => fold_codex_activity_op(&request),
        "foldCodexChild" => fold_codex_child_op(&request),
        "endCodexChild" => end_codex_child_op(&request),
        "foldClaudeCall" => fold_claude_call_op(&request),
        "foldClaudeMessage" => fold_claude_message_op(&request),
        "foldClaudeResult" => fold_claude_result_op(&request),
        "endSubagentTurn" => end_subagent_turn_op(&request),
        "stopSubagents" => stop_subagents_op(&request),
        "stopRunning" => stop_running_op(&request),
        "foldAcpTool" => fold_acp_tool_op(&request),
        "foldOpenCodeChild" => fold_opencode_child_op(&request),
        "markOpenCodeBackground" => mark_opencode_background_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_subagent_updates_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_subagent_updates_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
