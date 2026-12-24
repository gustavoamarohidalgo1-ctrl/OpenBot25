use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_str_array(value: &Value, key: &str) -> Option<Vec<String>> {
    let items = value.get(key)?.as_array()?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        result.push(item.as_str()?.to_string());
    }
    Some(result)
}


fn task_id(task: &Value) -> String {
    task.get("id").and_then(Value::as_str).unwrap_or("").to_string()
}

fn is_terminal(task: &Value) -> bool {
    matches!(task.get("state").and_then(Value::as_str), Some("completed") | Some("cancelled"))
}

fn reserves(resource: &str) -> bool {
    resource == "browser" || resource.starts_with("workspace:")
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn cg_op_without_folders(request: &Value) -> Result<Value, String> {
    let record = request.get("channel").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    for (key, value) in record.iter() {
        if key != "folders" {
            out.insert(key.clone(), value.clone());
        }
    }
    string_result(Value::Object(out).to_string())
}

fn cg_op_handoff_author_id(request: &Value) -> Result<Value, String> {
    let prefix = field_str(request, "prefix").ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = field_str(request, "agentId").ok_or_else(|| "invalidRequest".to_string())?;
    string_result(format!("{}{}", prefix, agent_id))
}

fn cg_op_routing_request(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?.to_string();
    let limit = request.get("bytes").and_then(Value::as_i64).unwrap_or(20_000).max(0) as usize;
    let mut read = 0usize;
    for character in text.chars() {
        let width = character.len_utf8();
        if read + width > limit {
            break;
        }
        read += width;
    }
    let utf16_len: usize = text.chars().map(|character| character.len_utf16()).sum();
    if read < utf16_len {
        let mut units = 0usize;
        let mut prefix = String::new();
        for character in text.chars() {
            if units + character.len_utf16() > read {
                break;
            }
            units += character.len_utf16();
            prefix.push(character);
        }
        let mut out = prefix;
        out.push_str("\n\n[truncated]");
        string_result(out)
    } else {
        string_result(text)
    }
}

fn cg_op_routing_failure_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    if !flag("isError") || !flag("isFixed") {
        return string_result("null".to_string());
    }
    if flag("hasProfileKey") {
        let text = record.get("leadFailedText").and_then(Value::as_str).unwrap_or("");
        return string_result(text.to_string());
    }
    if flag("hasBackendKey") {
        let text = record.get("message").and_then(Value::as_str).unwrap_or("");
        return string_result(text.to_string());
    }
    string_result("null".to_string())
}

fn cg_is_key_character(character: char) -> bool {
    character.is_alphanumeric() || "_-+/~.".contains(character)
}

fn cg_op_holds_key_token(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?.to_string();
    let value = field_str(request, "value").ok_or_else(|| "invalidRequest".to_string())?.to_string();
    let min_len = request.get("minLength").and_then(Value::as_i64).unwrap_or(8);
    if (value.chars().count() as i64) < min_len {
        return bool_result(false);
    }
    let haystack: Vec<char> = text.chars().collect();
    let needle: Vec<char> = value.chars().collect();
    if needle.is_empty() || haystack.len() < needle.len() {
        return bool_result(false);
    }
    let mut at = 0usize;
    while at + needle.len() <= haystack.len() {
        if haystack[at..at + needle.len()] == needle[..] {
            let before_ok = at == 0 || !cg_is_key_character(haystack[at - 1]);
            let end = at + needle.len();
            let after_char = if end < haystack.len() && haystack[end] == '.' {
                haystack.get(end + 1).copied()
            } else {
                haystack.get(end).copied()
            };
            let after_ok = after_char.map_or(true, |character| !cg_is_key_character(character));
            if before_ok && after_ok {
                return bool_result(true);
            }
        }
        at += 1;
    }
    bool_result(false)
}

fn cg_op_settled(request: &Value) -> Result<Value, String> {
    let state = field_str(request, "state").ok_or_else(|| "invalidRequest".to_string())?;
    let is_reply = field_bool(request, "isReply").unwrap_or(false);
    bool_result(state == "completed" || (state == "failed" && is_reply))
}

fn cg_op_terminal_state(request: &Value) -> Result<Value, String> {
    let state = field_str(request, "state").ok_or_else(|| "invalidRequest".to_string())?;
    bool_result(state == "completed" || state == "cancelled")
}

fn cg_op_active_assignment(request: &Value) -> Result<Value, String> {
    let state = field_str(request, "state").ok_or_else(|| "invalidRequest".to_string())?;
    bool_result(state == "starting" || state == "running" || state == "queued")
}

fn cg_op_reserves(request: &Value) -> Result<Value, String> {
    let resource = field_str(request, "resource").ok_or_else(|| "invalidRequest".to_string())?;
    bool_result(reserves(resource))
}

fn cg_op_late_result_id(request: &Value) -> Result<Value, String> {
    let result_id = field_str(request, "resultId").ok_or_else(|| "invalidRequest".to_string())?;
    let turn_id = field_str(request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
    string_result(format!("{}-late-{}", result_id, turn_id))
}

fn cg_op_channel_candidate(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    bool_result(
        flag("authorAssistant")
            || flag("hasQuestionPrompt")
            || flag("hasAttachments")
            || flag("hasSignInEvent")
            || flag("hasSettingLink"),
    )
}

fn cg_op_late_result_parent(request: &Value) -> Result<Value, String> {
    let tasks = request.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
    let wanted_id = field_str(request, "taskId").ok_or_else(|| "invalidRequest".to_string())?.to_string();
    let parent_of = |id: &str| -> Option<Value> {
        let task = tasks.iter().find(|candidate| task_id(candidate) == id)?;
        let parent_id = task.get("parentTaskId").and_then(Value::as_str)?;
        tasks.iter().find(|candidate| task_id(candidate) == parent_id).cloned()
    };
    let parent = parent_of(&wanted_id);
    let mut above = parent.clone();
    while let Some(current) = above.clone() {
        let state = current.get("state").and_then(Value::as_str).unwrap_or("");
        if state == "paused" || state == "failed" || state == "cancelled" {
            return string_result("null".to_string());
        }
        let current_id = task_id(&current);
        above = parent_of(&current_id);
    }
    match parent {
        Some(record) => string_result(Value::Object(record.as_object().cloned().unwrap_or_default()).to_string()),
        None => string_result("null".to_string()),
    }
}

fn cg_op_handoff_targets(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let archived_only = record.get("archivedOnly") == Some(&Value::Bool(true));
    let archived_ids: Vec<String> = record
        .get("archivedIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let channels = record.get("channels").and_then(Value::as_array).cloned().unwrap_or_default();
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
    let mut out: Vec<Value> = Vec::new();
    for channel in &channels {
        let Some(entry) = channel.as_object() else {
            continue;
        };
        let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
        if archived_ids.iter().any(|known| known == id) != archived_only {
            continue;
        }
        let members: Vec<Value> = entry
            .get("members")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|member| member.as_str())
                    .map(|agent_id| {
                        let mut member = Map::new();
                        member.insert("agentId".to_string(), Value::String(agent_id.to_string()));
                        member.insert("name".to_string(), Value::String(name_of(agent_id)));
                        Value::Object(member)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut target = Map::new();
        target.insert("id".to_string(), entry.get("id").cloned().unwrap_or(Value::Null));
        target.insert("name".to_string(), entry.get("name").cloned().unwrap_or(Value::Null));
        target.insert("title".to_string(), entry.get("title").cloned().unwrap_or(Value::Null));
        target.insert(
            "instructions".to_string(),
            entry.get("instructions").cloned().unwrap_or(Value::Null),
        );
        target.insert(
            "leadAgentId".to_string(),
            entry.get("leadAgentId").cloned().unwrap_or(Value::Null),
        );
        target.insert("members".to_string(), Value::Array(members));
        out.push(Value::Object(target));
    }
    string_result(Value::Array(out).to_string())
}

fn cg_op_eligible_members(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let member_ids = record
        .get("memberIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let live_ids = record
        .get("liveIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let kept: Vec<Value> = member_ids
        .into_iter()
        .filter(|id| live_ids.contains(id))
        .map(Value::String)
        .collect();
    string_result(Value::Array(kept).to_string())
}

fn cg_op_new_task(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let id = text_of("id");
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id.clone()));
    out.insert("channelId".to_string(), Value::String(text_of("channelId")));
    out.insert("parentTaskId".to_string(), Value::Null);
    out.insert("rootTaskId".to_string(), Value::String(id));
    out.insert(
        "ownerAgentId".to_string(),
        record
            .get("ownerAgentId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    out.insert("requestMessageId".to_string(), Value::String(text_of("messageId")));
    out.insert("instruction".to_string(), Value::String(text_of("instruction")));
    out.insert("attachmentDraftIds".to_string(), Value::Array(Vec::new()));
    out.insert(
        "expectedResult".to_string(),
        Value::String(text_of("expectedResult")),
    );
    out.insert(
        "sourceMessageIds".to_string(),
        Value::Array(vec![Value::String(text_of("messageId"))]),
    );
    out.insert("dependencies".to_string(), Value::Array(Vec::new()));
    out.insert("resources".to_string(), Value::Array(Vec::new()));
    out.insert("state".to_string(), Value::String("queued".to_string()));
    out.insert("revision".to_string(), Value::from(0));
    out.insert("assignmentCount".to_string(), Value::from(0));
    out.insert("error".to_string(), Value::Null);
    string_result(Value::Object(out).to_string())
}

fn cg_op_routing_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let channel = record.get("channel").and_then(Value::as_object).cloned().unwrap_or_default();
    let pick = |source: &Map<String, Value>, keys: &[&str]| -> Value {
        let mut out = Map::new();
        for key in keys {
            out.insert(key.to_string(), source.get(*key).cloned().unwrap_or(Value::Null));
        }
        Value::Object(out)
    };
    let tasks: Vec<Value> = record
        .get("tasks")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_object)
                .map(|entry| pick(entry, &["id", "revision", "ownerAgentId", "state"]))
                .collect()
        })
        .unwrap_or_default();
    let assignments: Vec<Value> = record
        .get("assignments")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_object)
                .map(|entry| pick(entry, &["id", "agentId", "taskRevision", "pendingRevision", "state"]))
                .collect()
        })
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("archived".to_string(), channel.get("archived").cloned().unwrap_or(Value::Null));
    out.insert("title".to_string(), channel.get("title").cloned().unwrap_or(Value::Null));
    out.insert(
        "instructions".to_string(),
        channel.get("instructions").cloned().unwrap_or(Value::Null),
    );
    out.insert("members".to_string(), channel.get("members").cloned().unwrap_or(Value::Null));
    out.insert(
        "leadAgentId".to_string(),
        channel.get("leadAgentId").cloned().unwrap_or(Value::Null),
    );
    out.insert("tasks".to_string(), Value::Array(tasks));
    out.insert("assignments".to_string(), Value::Array(assignments));
    string_result(Value::Object(out).to_string())
}

fn cg_op_channel_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let author = record.get("author").and_then(Value::as_object).cloned().unwrap_or_default();
    let author_kind = author.get("kind").and_then(Value::as_str).unwrap_or("");
    let mut message = Map::new();
    message.insert("id".to_string(), Value::String(text_of("id")));
    message.insert("text".to_string(), Value::String(text_of("text")));
    message.insert(
        "author".to_string(),
        Value::String(if author_kind == "member" {
            "user".to_string()
        } else {
            "system".to_string()
        }),
    );
    message.insert("createdAt".to_string(), Value::String(text_of("createdAt")));
    message.insert("status".to_string(), Value::String("completed".to_string()));
    if let Some(item_type) = record.get("itemType").and_then(Value::as_str) {
        if !item_type.is_empty() {
            message.insert("itemType".to_string(), Value::String(item_type.to_string()));
        }
    }
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(text_of("id")));
    out.insert("channelId".to_string(), Value::String(text_of("channelId")));
    out.insert("taskId".to_string(), record.get("taskId").cloned().unwrap_or(Value::Null));
    out.insert("author".to_string(), Value::Object(author));
    out.insert("sequence".to_string(), Value::from(0));
    out.insert("superseded".to_string(), Value::Bool(false));
    out.insert("message".to_string(), Value::Object(message));
    string_result(Value::Object(out).to_string())
}

fn cg_op_without_own_name_label(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    let own = record
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let streaming = record.get("streaming") == Some(&Value::Bool(true));
    let own_words: Vec<String> = record
        .get("ownLabelWords")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|value| value.to_string()).collect())
        .unwrap_or_default();
    let chars: Vec<char> = text.chars().collect();
    let skip_ws = |mut pos: usize| -> usize {
        while pos < chars.len() && chars[pos].is_whitespace() {
            pos += 1;
        }
        pos
    };
    let skip_marker = |mut pos: usize| -> usize {
        if chars.get(pos) == Some(&'*') && chars.get(pos + 1) == Some(&'*') {
            pos += 2;
        } else if chars.get(pos) == Some(&'_') && chars.get(pos + 1) == Some(&'_') {
            pos += 2;
        }
        pos
    };
    let start = skip_marker(skip_ws(0));
    if own.is_empty() {
        return string_result(text);
    }
    let mut found: Option<(String, usize)> = None;
    let mut length = 1usize;
    while length <= 80 {
        let capture_end = start + length;
        if capture_end > chars.len() {
            break;
        }
        let capture: String = chars[start..capture_end].iter().collect();
        if capture.chars().any(|character| character == '\n' || character == ':' || character == '*' || character == '_') {
            break;
        }
        let mut pos = skip_ws(capture_end);
        pos = skip_marker(pos);
        pos = skip_ws(pos);
        if chars.get(pos) == Some(&':') {
            pos += 1;
            pos = skip_ws(pos);
            pos = skip_marker(pos);
            pos = skip_ws(pos);
            found = Some((capture, pos));
            break;
        }
        length += 1;
    }
    let Some((capture, match_end)) = found else {
        return string_result(text);
    };
    let label: String = capture.trim().to_lowercase();
    let word: Option<String> = match label.strip_prefix(&format!("{} ", own)) {
        Some(rest) => Some(rest.trim().to_string()),
        None => None,
    };
    let label_ok = label == own
        || word
            .as_ref()
            .map_or(false, |value| own_words.iter().any(|known| known == value));
    if !label_ok {
        return string_result(text);
    }
    let rest: String = chars[match_end..].iter().collect();
    if !rest.trim().is_empty() {
        return string_result(rest);
    }
    string_result(if streaming { String::new() } else { text })
}

fn cg_op_typed_address(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let eligible: Vec<String> = record
        .get("eligible")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let mut members: Vec<(String, String)> = Vec::new();
    if let Some(agents) = record.get("agents").and_then(Value::as_array) {
        for agent in agents {
            let id = agent.get("id").and_then(Value::as_str).unwrap_or("");
            if !eligible.iter().any(|known| known == id) {
                continue;
            }
            let name = agent.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if !name.is_empty() {
                members.push((id.to_string(), name));
            }
        }
    }
    let mut typed: Vec<char> = text_of("text").trim_start().chars().collect();
    let mut found: Vec<Value> = Vec::new();
    while typed.first() == Some(&'@') {
        let rest: Vec<char> = typed[1..].to_vec();
        let matches: Vec<(String, String)> = members
            .iter()
            .filter(|(_id, name)| {
                let name_chars: Vec<char> = name.chars().collect();
                if rest.len() < name_chars.len() {
                    return false;
                }
                let head: String = rest[..name_chars.len()].iter().collect();
                if head.to_lowercase() != name.to_lowercase() {
                    return false;
                }
                match rest.get(name_chars.len()) {
                    None => true,
                    Some(character) => {
                        !(character.is_alphanumeric() || *character == '_' || *character == '\'' || *character == '\u{2019}' || *character == '-')
                    }
                }
            })
            .cloned()
            .collect();
        let longest = matches.iter().map(|(_id, name)| name.chars().count()).max().unwrap_or(0);
        let named: Vec<(String, String)> = matches
            .into_iter()
            .filter(|(_id, name)| name.chars().count() == longest)
            .collect();
        if named.len() != 1 {
            break;
        }
        found.push(Value::String(named[0].0.clone()));
        let mut remaining: Vec<char> = rest[longest..].to_vec();
        loop {
            match remaining.first() {
                Some(character) if character.is_whitespace() || *character == ',' || *character == '&' => {
                    remaining.remove(0);
                }
                Some(_) => {
                    let head: String = remaining.iter().take(3).collect::<String>().to_lowercase();
                    let boundary_ok = match remaining.get(3) {
                        None => true,
                        Some(character) => !(character.is_ascii_alphanumeric() || *character == '_'),
                    };
                    if head == "and" && boundary_ok {
                        remaining.drain(..3);
                    } else {
                        break;
                    }
                }
                None => break,
            }
        }
        typed = remaining;
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(found));
    Ok(Value::Object(result))
}

fn cg_op_dispatch_order(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let items = record.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let flag = |entry: &Value, key: &str| entry.get(key) == Some(&Value::Bool(true));
    let any_running_answer = items.iter().any(|item| flag(item, "running") && flag(item, "answersPerson"));
    let mut order: Vec<Value> = Vec::new();
    if any_running_answer {
        for index in 0..items.len() {
            order.push(Value::from(index as i64));
        }
    } else {
        for wanted in [true, false] {
            for (index, item) in items.iter().enumerate() {
                let first = flag(item, "queued") && flag(item, "answersPerson");
                if first == wanted {
                    order.push(Value::from(index as i64));
                }
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(order));
    Ok(Value::Object(result))
}

fn cg_op_skipped_tasks(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let assigned: Vec<String> = record
        .get("assignedIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if let Some(tasks) = record.get("tasks").and_then(Value::as_array) {
        for task in tasks {
            let Some(mut entry) = task.as_object().cloned() else {
                continue;
            };
            let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
            let own = id == text_of("taskId");
            let sibling = entry.get("requestMessageId").and_then(Value::as_str) == Some(text_of("requestMessageId").as_str())
                && matches!(entry.get("state").and_then(Value::as_str), Some("queued") | Some("waiting"))
                && !assigned.iter().any(|gone| gone == id);
            if own || sibling {
                entry.insert("state".to_string(), Value::String("cancelled".to_string()));
                let revision = entry.get("revision").and_then(Value::as_i64).unwrap_or(0);
                entry.insert("revision".to_string(), Value::from(revision + 1));
                entry.insert("error".to_string(), Value::Null);
                out.push(Value::Object(entry));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn cg_op_task_waits(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag_of = |entry: &Value, key: &str| entry.get(key) == Some(&Value::Bool(true));
    let list_of = |entry: &Value, key: &str| -> Vec<String> {
        entry
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
            .unwrap_or_default()
    };
    let channel_id = record.get("channelId").and_then(Value::as_str).unwrap_or("").to_string();
    let channel_name = record.get("channelName").and_then(Value::as_str).unwrap_or("").to_string();
    let parallel_limit = record.get("parallelLimit").and_then(Value::as_i64).unwrap_or(0);
    let tasks = record.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
    let assignments = record.get("assignments").and_then(Value::as_array).cloned().unwrap_or_default();
    let settled_lookup = |list: &Vec<Value>, id: &str| -> Option<bool> {
        list.iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
            .map(|entry| entry.get("settled") == Some(&Value::Bool(true)))
    };
    let settled_tasks = record.get("settledTasks").and_then(Value::as_array).cloned().unwrap_or_default();
    let settled_stored = record.get("settledStored").and_then(Value::as_array).cloned().unwrap_or_default();
    let root_states = record.get("rootStates").and_then(Value::as_array).cloned().unwrap_or_default();
    let usage_limited = record.get("usageLimited").and_then(Value::as_array).cloned().unwrap_or_default();
    let agent_work = record.get("agentWork").and_then(Value::as_array).cloned().unwrap_or_default();
    let reserves_flags = record.get("reservesFlags").and_then(Value::as_array).cloned().unwrap_or_default();
    let resource_waits = record.get("resourceWaits").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    let wait_entry = |task_id: &str, agent_id: &str, reason: &str, chan_id: &str, chan_name: &str| {
        let mut entry = Map::new();
        entry.insert("taskId".to_string(), Value::String(task_id.to_string()));
        entry.insert("agentId".to_string(), Value::String(agent_id.to_string()));
        entry.insert("reason".to_string(), Value::String(reason.to_string()));
        entry.insert("channelId".to_string(), Value::String(chan_id.to_string()));
        entry.insert("channelName".to_string(), Value::String(chan_name.to_string()));
        Value::Object(entry)
    };
    for (index, task) in tasks.iter().enumerate() {
        let task_id = text_of(task, "id");
        let Some(agent_id) = task.get("ownerAgentId").and_then(Value::as_str) else {
            continue;
        };
        if task.get("state").and_then(Value::as_str) != Some("queued") {
            continue;
        }
        let limited = usage_limited
            .iter()
            .find(|entry| entry.get("agentId").and_then(Value::as_str) == Some(agent_id))
            .map_or(false, |entry| entry.get("limited") == Some(&Value::Bool(true)));
        if limited {
            continue;
        }
        let root_state = root_states
            .get(index)
            .and_then(|entry| entry.get("state").and_then(Value::as_str).map(|text| text.to_string()));
        if matches!(root_state.as_deref(), Some("paused") | Some("failed") | Some("cancelled")) {
            continue;
        }
        if assignments.iter().any(|entry| entry.get("taskId").and_then(Value::as_str) == Some(task_id.as_str())) {
            continue;
        }
        let deps = list_of(task, "dependencies");
        let unsettled = deps.iter().any(|dep| {
            let settled = settled_lookup(&settled_tasks, dep)
                .or_else(|| settled_lookup(&settled_stored, dep))
                .unwrap_or(false);
            !settled
        });
        if unsettled {
            continue;
        }
        if assignments.iter().any(|entry| entry.get("agentId").and_then(Value::as_str) == Some(agent_id)) {
            out.push(wait_entry(&task_id, agent_id, "agent-busy", &channel_id, &channel_name));
            continue;
        }
        let work = agent_work
            .iter()
            .find(|entry| entry.get("agentId").and_then(Value::as_str) == Some(agent_id));
        if let Some(work_entry) = work {
            let distinct = work_entry.get("distinctCount").and_then(Value::as_i64).unwrap_or(0);
            let limit = work_entry.get("limit").and_then(Value::as_i64).unwrap_or(0);
            if let Some(first_id) = work_entry.get("firstChannelId").and_then(Value::as_str) {
                if distinct >= limit {
                    out.push(wait_entry(
                        &task_id,
                        agent_id,
                        "agent-busy",
                        first_id,
                        work_entry.get("firstChannelName").and_then(Value::as_str).unwrap_or(""),
                    ));
                    continue;
                }
            }
        }
        if assignments.len() as i64 >= parallel_limit {
            let mut entry = wait_entry(&task_id, agent_id, "channel-full", &channel_id, &channel_name);
            let mut working: Vec<Value> = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for assignment in &assignments {
                let working_id = assignment.get("agentId").and_then(Value::as_str).unwrap_or("");
                if !seen.iter().any(|known| known == working_id) {
                    seen.push(working_id.to_string());
                    working.push(Value::String(working_id.to_string()));
                }
            }
            if let Value::Object(ref mut map) = entry {
                map.insert("workingAgentIds".to_string(), Value::Array(working));
            }
            out.push(entry);
            continue;
        }
        if !reserves_flags.get(index).map_or(false, |entry| entry == &Value::Bool(true)) {
            continue;
        }
        if let Some(held) = resource_waits.get(index).filter(|entry| !entry.is_null()) {
            let mut entry = wait_entry(&task_id, agent_id, "resource", &channel_id, &channel_name);
            if let (Value::Object(map), Some(held_info)) = (&mut entry, held.as_object()) {
                map.insert(
                    "resource".to_string(),
                    held_info.get("resource").cloned().unwrap_or(Value::Null),
                );
                if let Some(folder_name) = held_info.get("folderName") {
                    map.insert("folderName".to_string(), folder_name.clone());
                }
                if let Some(holder) = held_info.get("holderAgentId") {
                    map.insert("holderAgentId".to_string(), holder.clone());
                }
            }
            out.push(entry);
        }
        let _ = flag_of(task, "unused");
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "taskWaits" => cg_op_task_waits(&request),
        "skippedTasks" => cg_op_skipped_tasks(&request),
        "dispatchOrder" => cg_op_dispatch_order(&request),
        "typedAddress" => cg_op_typed_address(&request),
        "withoutOwnNameLabel" => cg_op_without_own_name_label(&request),
        "handoffTargets" => cg_op_handoff_targets(&request),
        "eligibleMembers" => cg_op_eligible_members(&request),
        "newTask" => cg_op_new_task(&request),
        "routingState" => cg_op_routing_state(&request),
        "channelMessage" => cg_op_channel_message(&request),
        "withoutFolders" => cg_op_without_folders(&request),
        "handoffAuthorId" => cg_op_handoff_author_id(&request),
        "routingRequest" => cg_op_routing_request(&request),
        "routingFailureText" => cg_op_routing_failure_text(&request),
        "holdsKeyToken" => cg_op_holds_key_token(&request),
        "settled" => cg_op_settled(&request),
        "terminalState" => cg_op_terminal_state(&request),
        "activeAssignment" => cg_op_active_assignment(&request),
        "reserves" => cg_op_reserves(&request),
        "lateResultId" => cg_op_late_result_id(&request),
        "channelCandidate" => cg_op_channel_candidate(&request),
        "lateResultParent" => cg_op_late_result_parent(&request),
        "descendants" => {
            let tasks = request.get("tasks").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let root = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?.to_string();
            let mut selected: Vec<String> = vec![root];
            let mut changed = true;
            while changed {
                changed = false;
                for task in &tasks {
                    let parent = task.get("parentTaskId").and_then(Value::as_str);
                    let id = task_id(task);
                    if let Some(parent) = parent {
                        if selected.iter().any(|known| known == parent) && !selected.iter().any(|known| known == &id) {
                            selected.push(id);
                            changed = true;
                        }
                    }
                }
            }
            let kept: Vec<Value> = tasks
                .iter()
                .filter(|task| selected.iter().any(|known| known == &task_id(task)) && !is_terminal(task))
                .cloned()
                .collect();
            string_result(Value::Array(kept).to_string())
        }
        "dependsOn" => {
            let tasks = request.get("tasks").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let id = field_str(&request, "id").ok_or_else(|| "invalidRequest".to_string())?.to_string();
            let target = field_str(&request, "target").ok_or_else(|| "invalidRequest".to_string())?.to_string();
            fn visit(tasks: &[Value], id: &str, target: &str, seen: &mut Vec<String>) -> bool {
                if id == target {
                    return true;
                }
                if seen.iter().any(|known| known == id) {
                    return false;
                }
                seen.push(id.to_string());
                let Some(task) = tasks.iter().find(|candidate| task_id(candidate) == id) else {
                    return false;
                };
                let dependencies = task
                    .get("dependencies")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect::<Vec<String>>())
                    .unwrap_or_default();
                dependencies.iter().any(|dependency| visit(tasks, dependency, target, seen))
            }
            bool_result(visit(&tasks, &id, &target, &mut Vec::new()))
        }
        "conflictingResource" => {
            let left = field_str_array(&request, "left").ok_or_else(|| "invalidRequest".to_string())?;
            let right = field_str_array(&request, "right").ok_or_else(|| "invalidRequest".to_string())?;
            let sep = field_str(&request, "sep").ok_or_else(|| "invalidRequest".to_string())?;
            let found = left.iter().find(|resource| {
                reserves(resource)
                    && right.iter().any(|other| {
                        **resource == *other
                            || (resource.starts_with("workspace:")
                                && other.starts_with("workspace:")
                                && (resource.starts_with(&format!("{other}{sep}")) || other.starts_with(&format!("{resource}{sep}"))))
                    })
            });
            string_result(found.cloned().unwrap_or_default())
        }
        "releasedParent" => {
            let parent = request.get("parent").and_then(Value::as_object).cloned();
            let ready = field_bool(&request, "parentWaiting").ok_or_else(|| "invalidRequest".to_string())?
                && field_bool(&request, "depsSettled").ok_or_else(|| "invalidRequest".to_string())?;
            if !ready {
                string_result("[]".to_string())
            } else if let Some(mut parent_record) = parent {
                parent_record.insert("state".to_string(), Value::String("queued".to_string()));
                let revision = parent_record.get("revision").and_then(Value::as_f64).unwrap_or(0.0);
                parent_record.insert("revision".to_string(), Value::from(revision + 1.0));
                string_result(Value::Array(vec![Value::Object(parent_record)]).to_string())
            } else {
                string_result("[]".to_string())
            }
        }

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_graph_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_graph_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
