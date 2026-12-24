use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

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

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "suggestionMessages" => suggestion_messages(&request),
        "suggestionSaved" => suggestion_saved(&request),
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
                    outcome.insert("kind".to_string(), Value::String("stop".to_string()));
                    decided = true;
                    break;
                }
                if entry.get("isReset").and_then(Value::as_bool) == Some(true) {
                    cleared_at = Some(index);
                }
                if entry.get("hasTarget").and_then(Value::as_bool) == Some(true) {
                    if entry.get("saved").and_then(Value::as_bool) == Some(true) {
                        outcome.insert("kind".to_string(), Value::String("stop".to_string()));
                    } else {
                        outcome.insert("kind".to_string(), Value::String("found".to_string()));
                        outcome.insert("index".to_string(), Value::from(index as u64));
                    }
                    decided = true;
                    break;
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
pub unsafe extern "C" fn openbot_native_skill_suggestion_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
