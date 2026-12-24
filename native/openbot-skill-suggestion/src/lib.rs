use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn optional_string(record: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_array(request: &Value, field: &str) -> Result<Vec<bool>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Bool(flag) => values.push(*flag),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn string_array(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn indices_result(indices: &[usize]) -> Value {
    let mut result = Map::new();
    result.insert(
        "indices".to_string(),
        Value::Array(indices.iter().map(|index| Value::Number((*index).into())).collect()),
    );
    Value::Object(result)
}

fn suggestion_messages(request: &Value) -> Result<Value, String> {
    let flags = bool_array(request, "flags")?;
    let indices: Vec<usize> = flags
        .iter()
        .enumerate()
        .filter(|(_, flag)| **flag)
        .map(|(index, _)| index)
        .collect();
    Ok(indices_result(&indices))
}

fn suggestion_saved(request: &Value) -> Result<Value, String> {
    let target_action = optional_string(request.as_object().ok_or_else(invalid)?, "targetAction")?;
    let target_skill_id = optional_string(request.as_object().ok_or_else(invalid)?, "targetSkillId")?;
    let suggestion_name = optional_string(request.as_object().ok_or_else(invalid)?, "suggestionName")?;
    let Some(action) = target_action.as_deref() else {
        let mut result = Map::new();
        result.insert("saved".to_string(), Value::Bool(false));
        return Ok(Value::Object(result));
    };
    let raw_later = match request.get("later") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut answers: usize = 0;
    let mut saved = false;
    for item in raw_later {
        let Value::Object(record) = item else { return Err(invalid()) };
        let author = optional_string(record, "author")?.unwrap_or_default();
        if author == "user" {
            answers += 1;
        }
        let event_action = optional_string(record, "eventAction")?;
        let Some(event_action) = event_action else { continue };
        let event_skill_id = optional_string(record, "eventSkillId")?;
        let event_skill_name = optional_string(record, "eventSkillName")?;
        let matched = if action == "update" {
            event_skill_id.is_some() && event_skill_id == target_skill_id
        } else {
            event_action == "created"
                && (answers == 1
                    || matches!((event_skill_name.as_deref(), suggestion_name.as_deref()), (Some(event_name), Some(expected)) if event_name.trim().to_lowercase() == expected.trim().to_lowercase()))
        };
        if matched {
            saved = true;
            break;
        }
    }
    let mut result = Map::new();
    result.insert("saved".to_string(), Value::Bool(saved));
    Ok(Value::Object(result))
}

fn slice_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn work_steps(request: &Value) -> Result<Value, String> {
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let characters = match request.get("characters") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let characters = usize::try_from(characters).map_err(|_| invalid())?;
    let raw_steps = match request.get("steps") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut rendered: Vec<Map<String, Value>> = Vec::new();
    for item in raw_steps {
        let Value::Object(record) = item else { return Err(invalid()) };
        let kind = optional_string(record, "kind")?.unwrap_or_default();
        let command = optional_string(record, "command")?;
        let text = optional_string(record, "text")?;
        let chosen = command.or(text).unwrap_or_default();
        let trimmed = chosen.trim();
        if kind != "tool" || trimmed.is_empty() {
            continue;
        }
        let mut step = Map::new();
        step.insert(
            "step".to_string(),
            Value::String(slice_chars(trimmed, characters)),
        );
        let failed = match record.get("failed") {
            Some(Value::Bool(flag)) => *flag,
            _ => return Err(invalid()),
        };
        if failed {
            step.insert("failed".to_string(), Value::Bool(true));
        }
        if let Some(error) = optional_string(record, "error")?
            && !error.is_empty()
        {
            step.insert(
                "error".to_string(),
                Value::String(slice_chars(&error, characters)),
            );
        }
        rendered.push(step);
    }
    let kept_steps: Vec<Map<String, Value>> = if limit < 0 || (rendered.len() as i64) <= limit {
        rendered
    } else {
        let limit_usize = limit as usize;
        let mut kept: Vec<bool> = vec![false; rendered.len()];
        let mut kept_count: usize = 0;
        for index in 0..rendered.len() {
            let is_failed = rendered[index].get("failed") == Some(&Value::Bool(true));
            if !is_failed || kept_count >= limit_usize {
                continue;
            }
            kept[index] = true;
            kept_count += 1;
            if index + 1 < rendered.len() && kept_count < limit_usize {
                kept[index + 1] = true;
                kept_count += 1;
            }
        }
        for index in (0..rendered.len()).rev() {
            if kept_count >= limit_usize {
                break;
            }
            if !kept[index] {
                kept[index] = true;
                kept_count += 1;
            }
        }
        rendered
            .into_iter()
            .enumerate()
            .filter(|(index, _)| kept[*index])
            .map(|(_, step)| step)
            .collect()
    };
    let mut result = Map::new();
    result.insert(
        "steps".to_string(),
        Value::Array(kept_steps.into_iter().map(Value::Object).collect()),
    );
    Ok(Value::Object(result))
}

fn clear_before(authors: &[String], resets: &[bool], suggestion: i64) -> Option<usize> {
    let mut index = suggestion - 1;
    while index >= 0 {
        let position = usize::try_from(index).ok()?;
        let Some(author) = authors.get(position) else {
            index -= 1;
            continue;
        };
        if resets.get(position).copied().unwrap_or(false) {
            return Option::Some(position);
        }
        if author != "system" {
            return None;
        }
        index -= 1;
    }
    None
}

fn cleared_chat(resets: &[bool], cleared_at: Option<usize>) -> Option<Vec<usize>> {
    let cleared_at = cleared_at?;
    let mut end = cleared_at;
    while end > 0 && resets.get(end - 1).copied().unwrap_or(false) {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && !resets.get(start - 1).copied().unwrap_or(false) {
        start -= 1;
    }
    if start >= end {
        return None;
    }
    Option::Some((start..end).collect())
}

fn reviewed_chat(request: &Value) -> Result<Value, String> {
    let index_raw = match request.get("index") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let authors = string_array(request, "authors")?;
    let resets = bool_array(request, "resets")?;
    let turn_ids: Vec<Option<String>> = match request.get("turnIds") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::Null => values.push(None),
                    Value::String(text) => values.push(Option::Some(text.clone())),
                    _ => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    if let Option::Some(indices) = cleared_chat(&resets, clear_before(&authors, &resets, index_raw)) {
        return Ok(indices_result(&indices));
    }
    let length = authors.len() as i64;
    let target: Option<String> = if index_raw >= 0 {
        turn_ids.get(index_raw as usize).cloned().flatten()
    } else {
        None
    };
    let mut start = index_raw;
    while start > 0 {
        let previous = (start - 1) as usize;
        if previous < resets.len() && resets[previous] {
            break;
        }
        start -= 1;
    }
    let mut indices: Vec<usize> = Vec::new();
    let mut position = start.max(0);
    while position < index_raw && position < length {
        let position_usize = position as usize;
        let keep = match &target {
            None => true,
            Some(target_id) => turn_ids.get(position_usize).cloned().flatten().as_deref() != Option::Some(target_id.as_str()),
        };
        if keep {
            indices.push(position_usize);
        }
        position += 1;
    }
    Ok(indices_result(&indices))
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{FEFF}')
}

fn is_identifier(value: &str) -> bool {
    let length = value.encode_utf16().count();
    length > 0 && length <= 128
}

fn is_local_library_skill(skill_id: &str) -> bool {
    match skill_id.strip_prefix("local-skill-") {
        Some(rest) => {
            rest.len() == 36
                && rest
                    .chars()
                    .all(|ch| ch.is_ascii_digit() || matches!(ch, 'a'..='f') || ch == '-')
        }
        None => false,
    }
}

fn skill_suggestion_target(message: &Value) -> Option<(&'static str, Option<String>)> {
    let record = message.as_object()?;
    if record.get("author").and_then(Value::as_str) != Some("system")
        || record.get("source").and_then(Value::as_str) != Some("system")
    {
        return None;
    }
    let item_type = record.get("itemType").and_then(Value::as_str)?;
    let rest = item_type.strip_prefix("skill-suggestion:")?;
    if rest == "create" {
        return Some(("create", None));
    }
    let skill_id = rest.strip_prefix("update:")?;
    if !skill_id.is_empty() && is_identifier(skill_id) && is_local_library_skill(skill_id) {
        Some(("update", Some(skill_id.to_string())))
    } else {
        None
    }
}

fn skill_conversation_event(message: &Value) -> Option<(String, String, String)> {
    let record = message.as_object()?;
    if record.get("author").and_then(Value::as_str) != Some("system")
        || record.get("source").and_then(Value::as_str) != Some("system")
        || record.get("status").and_then(Value::as_str) != Some("completed")
    {
        return None;
    }
    let item_type = record.get("itemType").and_then(Value::as_str)?;
    let rest = item_type.strip_prefix("skill-event:")?;
    let parts: Vec<&str> = rest.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let action = parts[0];
    let skill_id = parts[1];
    let version = parts[2];
    if !matches!(action, "created" | "revised" | "installed") || !is_identifier(skill_id) {
        return None;
    }
    let revision = version.parse::<u64>().ok()?;
    if !(1..=9_007_199_254_740_991).contains(&revision) || revision.to_string() != version {
        return None;
    }
    let text = record.get("text").and_then(Value::as_str)?;
    let skill_name = js_trim(text);
    if skill_name.is_empty() || skill_name.encode_utf16().count() > 1_000 {
        return None;
    }
    Some((action.to_string(), skill_id.to_string(), skill_name.to_string()))
}

fn suggestion_messages_from_messages(request: &Value) -> Result<Value, String> {
    let messages = match request.get("messages") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let indices: Vec<Value> = messages
        .iter()
        .enumerate()
        .filter_map(|(index, message)| {
            skill_suggestion_target(message).map(|_| Value::from(index as u64))
        })
        .collect();
    let mut result = Map::new();
    result.insert("indices".to_string(), Value::Array(indices));
    Ok(Value::Object(result))
}

fn suggestion_saved_from_messages(request: &Value) -> Result<Value, String> {
    let messages = match request.get("messages") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let raw_index = request
        .get("index")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite());
    let suggestion = raw_index.and_then(|value| {
        if value.fract() == 0.0 && value >= 0.0 && value < messages.len() as f64 {
            messages.get(value as usize)
        } else {
            None
        }
    });
    let target = suggestion.and_then(skill_suggestion_target);
    let suggestion_name = suggestion
        .and_then(|message| message.get("skillSuggestion"))
        .and_then(Value::as_object)
        .and_then(|suggestion| suggestion.get("name"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let slice_start = match raw_index {
        Some(value) => {
            let raw = value + 1.0;
            let truncated = raw.trunc();
            if truncated < 0.0 {
                (messages.len() as f64 + truncated).max(0.0) as usize
            } else {
                truncated.min(messages.len() as f64) as usize
            }
        }
        None => 0,
    };
    let mut later = Vec::with_capacity(messages.len().saturating_sub(slice_start));
    for message in &messages[slice_start.min(messages.len())..] {
        let record = message.as_object().ok_or_else(invalid)?;
        let event = skill_conversation_event(message);
        let mut entry = Map::new();
        entry.insert(
            "author".to_string(),
            record.get("author").cloned().unwrap_or(Value::Null),
        );
        entry.insert(
            "eventAction".to_string(),
            event
                .as_ref()
                .map_or(Value::Null, |(action, _, _)| Value::String(action.clone())),
        );
        entry.insert(
            "eventSkillId".to_string(),
            event
                .as_ref()
                .map_or(Value::Null, |(_, skill_id, _)| Value::String(skill_id.clone())),
        );
        entry.insert(
            "eventSkillName".to_string(),
            event
                .as_ref()
                .map_or(Value::Null, |(_, _, skill_name)| Value::String(skill_name.clone())),
        );
        later.push(Value::Object(entry));
    }
    let mut payload = Map::new();
    payload.insert(
        "targetAction".to_string(),
        target
            .as_ref()
            .map_or(Value::Null, |(action, _)| Value::String((*action).to_string())),
    );
    payload.insert(
        "targetSkillId".to_string(),
        target
            .as_ref()
            .and_then(|(_, skill_id)| skill_id.clone())
            .map_or(Value::Null, Value::String),
    );
    payload.insert("suggestionName".to_string(), suggestion_name);
    payload.insert("later".to_string(), Value::Array(later));
    suggestion_saved(&Value::Object(payload))
}

fn work_steps_from_messages(request: &Value) -> Result<Value, String> {
    let messages = match request.get("messages") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut steps: Vec<Value> = Vec::new();
    for message in messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        let Some(trace) = record.get("trace").and_then(Value::as_object) else {
            continue;
        };
        let raw_steps = match trace.get("steps") {
            None | Some(Value::Null) => continue,
            Some(Value::Array(items)) => items,
            Some(_) => return Err(invalid()),
        };
        for step in raw_steps {
            let step_record = step.as_object().ok_or_else(invalid)?;
            let field = |key: &str| match step_record.get(key) {
                None | Some(Value::Null) => Value::Null,
                Some(value) => value.clone(),
            };
            let mut item = Map::new();
            item.insert("kind".to_string(), field("kind"));
            item.insert("command".to_string(), field("command"));
            item.insert("text".to_string(), field("text"));
            item.insert(
                "failed".to_string(),
                Value::Bool(step_record.get("failed") == Some(&Value::Bool(true))),
            );
            item.insert("error".to_string(), field("error"));
            steps.push(Value::Object(item));
        }
    }
    let mut payload = Map::new();
    payload.insert("steps".to_string(), Value::Array(steps));
    payload.insert("limit".to_string(), Value::from(80));
    payload.insert("characters".to_string(), Value::from(300));
    work_steps(&Value::Object(payload))
}

fn skill_detail_from_input(request: &Value) -> Result<Value, String> {
    let skill = request
        .get("skill")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut payload = skill.clone();
    payload.insert(
        "hasExamplePrompt".to_string(),
        Value::Bool(skill.contains_key("examplePrompt")),
    );
    payload.insert(
        "examplePrompt".to_string(),
        skill.get("examplePrompt").cloned().unwrap_or(Value::Null),
    );
    payload.insert("op".to_string(), Value::String("skillDetail".to_string()));
    run(Value::Object(payload))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "suggestionMessages" => suggestion_messages(&request),
        "suggestionMessagesFromMessages" => suggestion_messages_from_messages(&request),
        "suggestionSaved" => suggestion_saved(&request),
        "suggestionSavedFromMessages" => suggestion_saved_from_messages(&request),
        "workStepsFromMessages" => work_steps_from_messages(&request),
        "skillDetailFromInput" => skill_detail_from_input(&request),
        "workSteps" => work_steps(&request),
        "reviewedChat" => reviewed_chat(&request),
        "skillSummary" | "skillDetail" => {
            let mut skill = Map::new();
            for field in ["id", "slug", "name", "description"] {
                let value = request
                    .get(field)
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                skill.insert(field.to_string(), Value::String(value.to_string()));
            }
            skill.insert(
                "version".to_string(),
                request.get("version").cloned().ok_or_else(invalid)?,
            );
            let updated_at = request
                .get("updatedAt")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            skill.insert("updatedAt".to_string(), Value::String(updated_at.to_string()));
            if op == "skillDetail" {
                let files = request
                    .get("files")
                    .and_then(Value::as_array)
                    .ok_or_else(invalid)?;
                skill.insert(
                    "files".to_string(),
                    Value::Array(
                        files
                            .iter()
                            .map(|item| {
                                item.as_str()
                                    .map(|text| Value::String(text.to_string()))
                                    .ok_or_else(invalid)
                            })
                            .collect::<Result<Vec<_>, String>>()?,
                    ),
                );
                let instructions = request
                    .get("instructions")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                skill.insert("instructions".to_string(), Value::String(instructions.to_string()));
                if request.get("hasExamplePrompt").and_then(Value::as_bool) == Some(true) {
                    let example = request
                        .get("examplePrompt")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?;
                    skill.insert("examplePrompt".to_string(), Value::String(example.to_string()));
                }
            }
            let mut result = Map::new();
            result.insert("skill".to_string(), Value::Object(skill));
            Ok(Value::Object(result))
        }
        "pendingSuggestionScan" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let delivery_id = request.get("deliveryId").and_then(Value::as_str).ok_or_else(invalid)?;
            let mut cleared_at: Option<usize> = None;
            let mut outcome = Map::new();
            let mut decided = false;
            for (index, entry) in entries.iter().enumerate().rev() {
                let present = entry.get("present").and_then(Value::as_bool).unwrap_or(false);
                if !present {
                    continue;
                }
                let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
                if id == delivery_id {
                    continue;
                }
                if entry.get("authorUser").and_then(Value::as_bool) == Some(true) {
                    if !decided {
                        outcome.insert("kind".to_string(), Value::String("stop".to_string()));
                        decided = true;
                    }
                    break;
                }
                if entry.get("isReset").and_then(Value::as_bool) == Some(true) && cleared_at.is_none() {
                    cleared_at = Some(index);
                    if decided {
                        break;
                    }
                }
                if entry.get("hasTarget").and_then(Value::as_bool) == Some(true) && !decided {
                    if entry.get("saved").and_then(Value::as_bool) == Some(true) {
                        outcome.insert("kind".to_string(), Value::String("stop".to_string()));
                    } else {
                        outcome.insert("kind".to_string(), Value::String("found".to_string()));
                        outcome.insert("index".to_string(), Value::from(index as u64));
                    }
                    decided = true;
                    if cleared_at.is_some() {
                        break;
                    }
                }
            }
            if !decided {
                outcome.insert("kind".to_string(), Value::String("none".to_string()));
            }
            outcome.insert(
                "clearedAt".to_string(),
                cleared_at.map_or(Value::Null, |value| Value::from(value as u64)),
            );
            let mut result = Map::new();
            result.insert("scan".to_string(), Value::Object(outcome));
            Ok(Value::Object(result))
        }
        "clearBeforeIndex" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let suggestion = request.get("suggestion").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let mut found: Option<usize> = None;
            let mut index = suggestion;
            while index > 0 {
                index -= 1;
                let Some(entry) = entries.get(index) else {
                    continue;
                };
                if entry.get("present").and_then(Value::as_bool) != Some(true) {
                    continue;
                }
                if entry.get("isReset").and_then(Value::as_bool) == Some(true) {
                    found = Some(index);
                    break;
                }
                if entry.get("authorSystem").and_then(Value::as_bool) != Some(true) {
                    break;
                }
            }
            let mut result = Map::new();
            result.insert(
                "index".to_string(),
                found.map_or(Value::Null, |value| Value::from(value as u64)),
            );
            Ok(Value::Object(result))
        }
        "clearedChatBounds" => {
            let resets = request
                .get("resets")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let cleared_at = request.get("clearedAt").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let is_reset = |index: usize| resets.get(index).and_then(Value::as_bool) == Some(true);
            let mut end = cleared_at;
            while end > 0 && is_reset(end - 1) {
                end -= 1;
            }
            let mut start = end;
            while start > 0 && !is_reset(start - 1) {
                start -= 1;
            }
            let mut result = Map::new();
            result.insert("start".to_string(), Value::from(start as u64));
            result.insert("end".to_string(), Value::from(end as u64));
            Ok(Value::Object(result))
        }
        "clearedChatBlocks" => {
            let transcript = request.get("transcript").and_then(Value::as_str).ok_or_else(invalid)?;
            if transcript.is_empty() {
                let mut result = Map::new();
                result.insert("blocks".to_string(), Value::Array(Vec::new()));
                return Ok(Value::Object(result));
            }
            let mut blocks: Vec<Value> = vec![
                Value::String(
                    "The user started a new chat after it, so you no longer have the chat that the review read. Here it is:"
                        .to_string(),
                ),
                Value::String("<reviewed_chat>".to_string()),
                Value::String(transcript.to_string()),
                Value::String("</reviewed_chat>".to_string()),
            ];
            if request.get("hasSteps").and_then(Value::as_bool) == Some(true) {
                let steps_json = request.get("stepsJson").and_then(Value::as_str).ok_or_else(invalid)?;
                blocks.push(Value::String("<reviewed_work_steps>".to_string()));
                blocks.push(Value::String(steps_json.to_string()));
                blocks.push(Value::String("</reviewed_work_steps>".to_string()));
            }
            let mut result = Map::new();
            result.insert("blocks".to_string(), Value::Array(blocks));
            Ok(Value::Object(result))
        }
        "skillSuggestionNoteText" => {
            let action = request.get("action").and_then(Value::as_str).ok_or_else(invalid)?;
            let question = request.get("question").and_then(Value::as_str).ok_or_else(invalid)?;
            let chat = request.get("chat").and_then(Value::as_array).ok_or_else(invalid)?;
            let save = if action == "create" {
                "make the skill with create_skill.".to_string()
            } else {
                let skill_id = request.get("skillId").and_then(Value::as_str).ok_or_else(invalid)?;
                format!("read skill {skill_id} with read_local_skill, change it with revise_skill. revise_skill installs the new revision for you.")
            };
            let mut lines: Vec<String> = vec![
                "After your last answer, a review of this chat asked the user this question in your name:".to_string(),
                "--- suggestion ---".to_string(),
                question.to_string(),
                "--- end suggestion ---".to_string(),
            ];
            for block in chat {
                lines.push(block.as_str().ok_or_else(invalid)?.to_string());
            }
            lines.push(format!("If the user's message below agrees, {save} Write it from this chat and follow openbot-skill-creator:"));
            lines.push("- Write the procedure first: the steps in their order, with the commands, tools and decision points that worked. Attach each pitfall to its step, as a rule with one clause of why.".to_string());
            lines.push("- Keep the rules general: no dates, PR or issue numbers, or quotes of the user, and no failed attempts as a method.".to_string());
            lines.push("- Do not repeat what the workspace instructions or the tool descriptions already say.".to_string());
            lines.push("- When the skill says something wrong, change that sentence; state each lesson once.".to_string());
            lines.push("If the user declines, or writes about something else, do not save it and do not ask again.".to_string());
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(lines.join("\n")));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_skill_suggestion_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_skill_suggestion_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
