use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn required_number(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(Value::Number(number.clone()))
            } else {
                Err("invalidRequest".to_string())
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn bool_field(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match record.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("invalidRequest".to_string()),
    }
}

fn assignment_value(record: &Map<String, Value>) -> Result<Value, String> {
    let value = record
        .get("value")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let states = string_list(record, "states")?;
    let id = required_string(value, "id")?;
    let channel_id = required_string(value, "channelId")?;
    let task_id = required_string(value, "taskId")?;
    let agent_id = required_string(value, "agentId")?;
    let pending_revision = match value.get("pendingRevision") {
        Some(Value::Null) => Value::Null,
        Some(Value::Number(number)) => Value::Number(number.clone()),
        _ => return Err("invalidRequest".to_string()),
    };
    let pending_outcome = match value.get("pendingOutcome") {
        Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => return Err("invalidRequest".to_string()),
    };
    let awaited = value
        .get("awaitedTaskIds")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    for item in awaited {
        if !item.is_string() {
            return Err("invalidRequest".to_string());
        }
    }
    let state = required_string(value, "state")?;
    if !states.iter().any(|known| known == &state) {
        return Err("invalidRequest".to_string());
    }
    let request_message_id = match value.get("requestMessageId") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    let resources = match value.get("resources") {
        Some(Value::Array(items)) if items.iter().all(|item| item.is_string()) => {
            Value::Array(items.clone())
        }
        _ => Value::Array(vec![Value::String("host".to_string())]),
    };
    let mut assignment = Map::new();
    assignment.insert("id".to_string(), Value::String(id));
    assignment.insert("channelId".to_string(), Value::String(channel_id));
    assignment.insert("taskId".to_string(), Value::String(task_id));
    assignment.insert("agentId".to_string(), Value::String(agent_id));
    assignment.insert(
        "taskRevision".to_string(),
        required_number(value, "taskRevision")?,
    );
    assignment.insert("requestMessageId".to_string(), request_message_id);
    assignment.insert("resources".to_string(), resources);
    assignment.insert("awaitedTaskIds".to_string(), Value::Array(awaited.clone()));
    assignment.insert("pendingRevision".to_string(), pending_revision);
    assignment.insert("pendingOutcome".to_string(), pending_outcome);
    assignment.insert(
        "throughSequence".to_string(),
        required_number(value, "throughSequence")?,
    );
    assignment.insert(
        "summaryVersion".to_string(),
        required_number(value, "summaryVersion")?,
    );
    assignment.insert("deliveryId".to_string(), optional_string(value, "deliveryId")?);
    assignment.insert("turnId".to_string(), optional_string(value, "turnId")?);
    assignment.insert("state".to_string(), Value::String(state));
    let mut out = Map::new();
    out.insert("assignment".to_string(), Value::Object(assignment));
    Ok(Value::Object(out))
}

fn folders_value(record: &Map<String, Value>) -> Result<Value, String> {
    let folders = record
        .get("folders")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let limit = record
        .get("folderLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let path_max = record
        .get("pathMax")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if folders.len() as u64 > limit {
        return Err("invalidRequest".to_string());
    }
    for item in folders {
        let text = item.as_str().ok_or_else(|| "invalidRequest".to_string())?;
        if text.is_empty() || text.encode_utf16().count() as u64 > path_max {
            return Err("invalidRequest".to_string());
        }
    }
    let mut out = Map::new();
    out.insert("folders".to_string(), Value::Array(folders.clone()));
    Ok(Value::Object(out))
}

fn member_agent_ids_value(record: &Map<String, Value>) -> Result<Value, String> {
    let present = bool_field(record, "textPresent")?;
    let mut out = Map::new();
    if !present {
        out.insert("agentIds".to_string(), Value::Array(Vec::new()));
        return Ok(Value::Object(out));
    }
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let parsed: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => {
            out.insert("agentIds".to_string(), Value::Array(Vec::new()));
            return Ok(Value::Object(out));
        }
    };
    let mut ids = Vec::new();
    if let Some(items) = parsed.as_array() {
        for item in items {
            if let Some(object) = item.as_object()
                && let Some(Value::String(agent_id)) = object.get("agentId")
            {
                ids.push(Value::String(agent_id.clone()));
            }
        }
    }
    out.insert("agentIds".to_string(), Value::Array(ids));
    Ok(Value::Object(out))
}

fn member_folder_source_value(record: &Map<String, Value>) -> Result<Value, String> {
    let archived = bool_field(record, "archived")?;
    let folders_present = bool_field(record, "foldersPresent")?;
    let agent_ids = string_list(record, "agentIds")?;
    let mut out = Map::new();
    if archived || !folders_present {
        out.insert("source".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let folders = string_list(record, "folders")?;
    if folders.is_empty() {
        out.insert("source".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let key_value = Value::Array(vec![
        Value::Array(folders.iter().cloned().map(Value::String).collect()),
        Value::Array(agent_ids.iter().cloned().map(Value::String).collect()),
    ]);
    let mut source = Map::new();
    source.insert(
        "key".to_string(),
        Value::String(serde_json::to_string(&key_value).map_err(|_| "invalidRequest".to_string())?),
    );
    source.insert(
        "folders".to_string(),
        Value::Array(folders.iter().cloned().map(Value::String).collect()),
    );
    source.insert(
        "agentIds".to_string(),
        Value::Array(agent_ids.iter().cloned().map(Value::String).collect()),
    );
    out.insert("source".to_string(), Value::Object(source));
    Ok(Value::Object(out))
}

fn verbatim_value(record: &Map<String, Value>) -> Result<Value, String> {
    let text = record
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let units: Vec<u16> = text.encode_utf16().collect();
    let allowed = |unit: u16| {
        unit == 0x20
            || unit == 0x21
            || (0x23..=0x5B).contains(&unit)
            || (0x5D..=0xD7FF).contains(&unit)
            || (0xE000..=0xFFFF).contains(&unit)
    };
    let mut best_start = 0usize;
    let mut best_len = 0usize;
    let mut start = 0usize;
    for index in 0..=units.len() {
        if index == units.len() || !allowed(units[index]) {
            let length = index - start;
            if length > best_len {
                best_len = length;
                best_start = start;
            }
            start = index + 1;
        }
    }
    let part = String::from_utf16_lossy(&units[best_start..best_start + best_len]);
    let mut out = Map::new();
    out.insert("part".to_string(), Value::String(part));
    Ok(Value::Object(out))
}

fn preview_value(record: &Map<String, Value>) -> Result<Value, String> {
    let markdown_text = record
        .get("markdownText")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let has_question = bool_field(record, "hasQuestion")?;
    let has_attachments = bool_field(record, "hasAttachments")?;
    let limit = record
        .get("limit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let limit = usize::try_from(limit).map_err(|_| "invalidRequest".to_string())?;
    let text = if markdown_text.encode_utf16().next().is_some() {
        let units: Vec<u16> = markdown_text.encode_utf16().take(limit).collect();
        let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
        decoded.map_err(|_| "invalidRequest".to_string())?
    } else if has_question {
        "Asked a question".to_string()
    } else if has_attachments {
        "Sent an attachment".to_string()
    } else {
        "Sent a message".to_string()
    };
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(out))
}

fn deleted_message_value(record: &Map<String, Value>) -> Result<Value, String> {
    let entry = record
        .get("entry")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let author = entry
        .get("author")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let author_kind = author
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if author_kind != "member" && author_kind != "agent" && author_kind != "coordinator" {
        return Err("invalidRequest".to_string());
    }
    let author_id = required_string(author, "id")?;
    let author_name = required_string(author, "name")?;
    let message = entry
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let message_author = required_string(message, "author")?;
    if message_author != "user"
        && message_author != "assistant"
        && message_author != "agent"
        && message_author != "system"
    {
        return Err("invalidRequest".to_string());
    }
    let sequence = required_number(entry, "sequence")?;
    let task_id = optional_string(entry, "taskId")?;
    let superseded = bool_field(entry, "superseded")?;
    let mut author_out = Map::new();
    author_out.insert("kind".to_string(), Value::String(author_kind.to_string()));
    author_out.insert("id".to_string(), Value::String(author_id));
    author_out.insert("name".to_string(), Value::String(author_name));
    let mut message_out = Map::new();
    message_out.insert(
        "id".to_string(),
        Value::String(required_string(message, "id")?),
    );
    message_out.insert("author".to_string(), Value::String(message_author));
    message_out.insert("text".to_string(), Value::String(String::new()));
    message_out.insert(
        "createdAt".to_string(),
        Value::String(required_string(message, "createdAt")?),
    );
    message_out.insert("status".to_string(), Value::String("completed".to_string()));
    let mut out_message = Map::new();
    out_message.insert(
        "id".to_string(),
        Value::String(required_string(entry, "id")?),
    );
    out_message.insert(
        "channelId".to_string(),
        Value::String(required_string(entry, "channelId")?),
    );
    out_message.insert("sequence".to_string(), sequence);
    out_message.insert("author".to_string(), Value::Object(author_out));
    out_message.insert("taskId".to_string(), task_id);
    out_message.insert("superseded".to_string(), Value::Bool(superseded));
    out_message.insert("deleted".to_string(), Value::Bool(true));
    out_message.insert("message".to_string(), Value::Object(message_out));
    let mut out = Map::new();
    out.insert("message".to_string(), Value::Object(out_message));
    Ok(Value::Object(out))
}

fn js_number_coerce(value: Option<&Value>) -> Result<f64, String> {
    match value {
        None | Some(Value::Null) => Ok(0.0),
        Some(Value::Bool(flag)) => Ok(if *flag { 1.0 } else { 0.0 }),
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(0.0);
            }
            trimmed.parse::<f64>().map_err(|_| "invalidRequest".to_string())
        }
        Some(Value::Array(_) | Value::Object(_)) => Err("invalidRequest".to_string()),
    }
}

fn number_field(out: &mut Map<String, Value>, out_key: &str, row_key: &str, row: &Map<String, Value>) -> Result<(), String> {
    out.insert(out_key.to_string(), required_number(row, row_key)?);
    Ok(())
}

fn channel_context_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let session_id = match row.get("session_id") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    let mut context = Map::new();
    context.insert(
        "threadId".to_string(),
        Value::String(required_string(row, "thread_id")?),
    );
    context.insert("sessionId".to_string(), session_id);
    number_field(&mut context, "throughSequence", "through_sequence", row)?;
    number_field(&mut context, "summaryVersion", "summary_version", row)?;
    let mut out = Map::new();
    out.insert("context".to_string(), Value::Object(context));
    Ok(Value::Object(out))
}

fn execution_thread_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut thread = Map::new();
    thread.insert(
        "id".to_string(),
        Value::String(required_string(row, "agent_id")?),
    );
    thread.insert(
        "threadId".to_string(),
        Value::String(required_string(row, "thread_id")?),
    );
    thread.insert(
        "channelId".to_string(),
        Value::String(required_string(row, "channel_id")?),
    );
    let mut out = Map::new();
    out.insert("thread".to_string(), Value::Object(thread));
    Ok(Value::Object(out))
}

fn history_summary_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut summary = Map::new();
    number_field(&mut summary, "version", "version", row)?;
    number_field(&mut summary, "throughSequence", "through_sequence", row)?;
    summary.insert(
        "text".to_string(),
        Value::String(required_string(row, "text")?),
    );
    let mut out = Map::new();
    out.insert("summary".to_string(), Value::Object(summary));
    Ok(Value::Object(out))
}

fn older_extent_value(record: &Map<String, Value>) -> Result<Value, String> {
    let present = bool_field(record, "rowPresent")?;
    let mut out = Map::new();
    if !present {
        out.insert("olderCount".to_string(), Value::Number(0.into()));
        out.insert("oldestAt".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    out.insert("olderCount".to_string(), required_number(row, "older_count")?);
    out.insert("oldestAt".to_string(), optional_string(row, "oldest_at")?);
    Ok(Value::Object(out))
}

fn task_counts_value(record: &Map<String, Value>) -> Result<Value, String> {
    let present = bool_field(record, "rowPresent")?;
    let (running, open) = if !present {
        (0.0, 0.0)
    } else {
        let row = record
            .get("row")
            .and_then(Value::as_object)
            .ok_or_else(|| "invalidRequest".to_string())?;
        (
            js_number_coerce(row.get("running"))?,
            js_number_coerce(row.get("open"))?,
        )
    };
    let number = |value: f64| {
        serde_json::Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| "invalidRequest".to_string())
    };
    let mut out = Map::new();
    out.insert("running".to_string(), number(running)?);
    out.insert("open".to_string(), number(open)?);
    Ok(Value::Object(out))
}

fn thread_ref_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut reference = Map::new();
    reference.insert(
        "channelId".to_string(),
        Value::String(required_string(row, "channel_id")?),
    );
    reference.insert(
        "agentId".to_string(),
        Value::String(required_string(row, "agent_id")?),
    );
    reference.insert(
        "threadId".to_string(),
        Value::String(required_string(row, "thread_id")?),
    );
    let mut out = Map::new();
    out.insert("reference".to_string(), Value::Object(reference));
    Ok(Value::Object(out))
}

fn cs2_op_parsed_json_column(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let decision = if record.get("isString") == Some(&Value::Bool(true)) && record.get("parseOk") == Some(&Value::Bool(true)) {
        "value"
    } else {
        "fallback"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(decision.to_string()));
    Ok(Value::Object(result))
}

fn cs_op_is_deleted_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = record.get("isRecord") == Some(&Value::Bool(true))
        && record.get("deletedTrue") == Some(&Value::Bool(true));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn cs_op_seen_dependencies(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut started: Vec<(String, i64)> = Vec::new();
    let mut read_at: Vec<(String, Vec<(String, i64)>)> = Vec::new();
    if let Some(assignments) = record.get("assignments").and_then(Value::as_array) {
        for (order, assignment) in assignments.iter().enumerate() {
            let task_id = assignment.get("taskId").and_then(Value::as_str).unwrap_or("").to_string();
            started.retain(|known| known.0 != task_id);
            started.push((task_id.clone(), order as i64));
            let mut reads: Vec<(String, i64)> = read_at
                .iter()
                .find(|entry| entry.0 == task_id)
                .map(|entry| entry.1.clone())
                .unwrap_or_default();
            if let Some(awaited) = assignment.get("awaitedTaskIds").and_then(Value::as_array) {
                for dep in awaited {
                    if let Some(dep_id) = dep.as_str() {
                        reads.retain(|known| known.0 != dep_id);
                        reads.push((dep_id.to_string(), order as i64));
                    }
                }
            }
            read_at.retain(|entry| entry.0 != task_id);
            read_at.push((task_id, reads));
        }
    }
    let mut out: Vec<Value> = Vec::new();
    if let Some(tasks) = record.get("tasks").and_then(Value::as_array) {
        for task in tasks {
            let Some(mut entry) = task.as_object().cloned() else {
                out.push(task.clone());
                continue;
            };
            if entry.get("state").and_then(Value::as_str) != Some("waiting") {
                out.push(Value::Object(entry));
                continue;
            }
            let task_id = entry.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let mut seen: Vec<Value> = Vec::new();
            if let Some(deps) = entry.get("dependencies").and_then(Value::as_array) {
                for dep in deps {
                    let Some(dep_id) = dep.as_str() else {
                        continue;
                    };
                    let at = read_at
                        .iter()
                        .find(|holder| holder.0 == task_id)
                        .and_then(|holder| holder.1.iter().find(|known| known.0 == dep_id).map(|known| known.1));
                    let dep_started = started
                        .iter()
                        .find(|known| known.0 == dep_id)
                        .map(|known| known.1)
                        .unwrap_or(-1);
                    if let Some(at_value) = at {
                        if dep_started < at_value {
                            seen.push(Value::String(dep_id.to_string()));
                        }
                    }
                }
            }
            if !seen.is_empty() {
                entry.insert("seenDependencies".to_string(), Value::Array(seen));
            }
            out.push(Value::Object(entry));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn cs2_op_unread_count_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let kept_value = record.get("keptValue").and_then(Value::as_f64);
    let db_count = record.get("dbCount").and_then(Value::as_f64).unwrap_or(0.0);
    let code = if kept_value.is_some() {
        "cached"
    } else {
        "computed"
    };
    let count = kept_value.unwrap_or(db_count);
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert("count".to_string(), Value::from(count));
    out.insert("cacheStore".to_string(), Value::Bool(flag("keep")));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cs2_op_list_summaries(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut summaries: Vec<Value> = Vec::new();
    if let Some(rows) = record.get("rows").and_then(Value::as_array) {
        for row in rows {
            let mut summary = row
                .get("channel")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            summary.insert(
                "unreadCount".to_string(),
                Value::from(row.get("unreadCount").and_then(Value::as_f64).unwrap_or(0.0)),
            );
            summary.insert(
                "activeTasks".to_string(),
                Value::from(row.get("activeTasks").and_then(Value::as_f64).unwrap_or(0.0)),
            );
            summary.insert(
                "openTasks".to_string(),
                Value::from(row.get("openTasks").and_then(Value::as_f64).unwrap_or(0.0)),
            );
            let last_message = match row.get("latest") {
                Some(latest) if !latest.is_null() => {
                    let mut entry = Map::new();
                    entry.insert(
                        "authorName".to_string(),
                        latest
                            .get("authorName")
                            .and_then(Value::as_str)
                            .map(|text| Value::String(text.to_string()))
                            .unwrap_or(Value::Null),
                    );
                    let mut author = Map::new();
                    author.insert(
                        "kind".to_string(),
                        latest
                            .get("authorKind")
                            .and_then(Value::as_str)
                            .map(|text| Value::String(text.to_string()))
                            .unwrap_or(Value::Null),
                    );
                    author.insert(
                        "id".to_string(),
                        latest
                            .get("authorId")
                            .and_then(Value::as_str)
                            .map(|text| Value::String(text.to_string()))
                            .unwrap_or(Value::Null),
                    );
                    entry.insert("author".to_string(), Value::Object(author));
                    entry.insert(
                        "status".to_string(),
                        latest
                            .get("status")
                            .and_then(Value::as_str)
                            .map(|text| Value::String(text.to_string()))
                            .unwrap_or(Value::Null),
                    );
                    entry.insert(
                        "text".to_string(),
                        latest
                            .get("text")
                            .and_then(Value::as_str)
                            .map(|text| Value::String(text.to_string()))
                            .unwrap_or(Value::Null),
                    );
                    entry.insert(
                        "at".to_string(),
                        latest
                            .get("at")
                            .and_then(Value::as_str)
                            .map(|text| Value::String(text.to_string()))
                            .unwrap_or(Value::Null),
                    );
                    Value::Object(entry)
                }
                _ => Value::Null,
            };
            summary.insert("lastMessage".to_string(), last_message);
            let member_ids: std::collections::HashSet<String> = row
                .get("memberAgentIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|text| text.to_string())
                        .collect()
                })
                .unwrap_or_default();
            let filtered_threads: Vec<Value> = row
                .get("threads")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter(|thread| {
                            thread
                                .get("agentId")
                                .and_then(Value::as_str)
                                .is_some_and(|agent| member_ids.contains(agent))
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            summary.insert("threads".to_string(), Value::Array(filtered_threads));
            summaries.push(Value::Object(summary));
        }
    }
    let mut out = Map::new();
    out.insert("summaries".to_string(), Value::Array(summaries));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("unreadCountDecision") => cs2_op_unread_count_decision(&request),
        Some("listSummaries") => cs2_op_list_summaries(&request),
        Some("isDeletedChannelMessage") => cs_op_is_deleted_message(&request),
        Some("withSeenDependencies") => cs_op_seen_dependencies(&request),
        Some("parsedJsonColumn") => cs2_op_parsed_json_column(&request),
        Some("assignment") => assignment_value(record),
        Some("folders") => folders_value(record),
        Some("memberAgentIds") => member_agent_ids_value(record),
        Some("memberFolderSource") => member_folder_source_value(record),
        Some("verbatim") => verbatim_value(record),
        Some("preview") => preview_value(record),
        Some("deletedMessage") => deleted_message_value(record),
        Some("channelContext") => channel_context_value(record),
        Some("executionThread") => execution_thread_value(record),
        Some("historySummary") => history_summary_value(record),
        Some("olderExtent") => older_extent_value(record),
        Some("taskCounts") => task_counts_value(record),
        Some("threadRef") => thread_ref_value(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
