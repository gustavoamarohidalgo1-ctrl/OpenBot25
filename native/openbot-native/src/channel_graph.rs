use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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
    task.get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn is_terminal(task: &Value) -> bool {
    matches!(
        task.get("state").and_then(Value::as_str),
        Some("completed") | Some("cancelled")
    )
}

pub(super) fn reserves(resource: &str) -> bool {
    resource == "browser" || resource.starts_with("workspace:")
}

pub(super) fn conflicting_resource<'a>(
    left: &'a [String],
    right: &[String],
    sep: &str,
) -> Option<&'a str> {
    let nested = |path: &str, parent: &str| {
        path.strip_prefix(parent).is_some_and(|tail| tail.starts_with(sep))
    };
    left.iter().find(|resource| {
        reserves(resource)
            && right.iter().any(|other| {
                *resource == other
                    || (resource.starts_with("workspace:")
                        && other.starts_with("workspace:")
                        && (nested(resource, other) || nested(other, resource)))
            })
    }).map(String::as_str)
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

fn without_folders(request: &Value) -> Result<Value, String> {
    let record = request
        .get("channel")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    for (key, value) in record {
        if key != "folders" {
            out.insert(key, value);
        }
    }
    string_result(Value::Object(out).to_string())
}

fn handoff_author_id(request: &Value) -> Result<Value, String> {
    let prefix = field_str(request, "prefix").ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = field_str(request, "agentId").ok_or_else(|| "invalidRequest".to_string())?;
    string_result(format!("{prefix}{agent_id}"))
}

fn routing_request(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text")
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    let limit = request
        .get("bytes")
        .and_then(Value::as_i64)
        .unwrap_or(20_000)
        .max(0) as usize;
    let mut read = 0usize;
    for character in text.chars() {
        let width = character.len_utf8();
        if read + width > limit {
            break;
        }
        read += width;
    }
    let utf16_len: usize = text.chars().map(char::len_utf16).sum();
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
        prefix.push_str("\n\n[truncated]");
        string_result(prefix)
    } else {
        string_result(text)
    }
}

fn routing_failure_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    if !flag("isError") || !flag("isFixed") {
        return string_result("null".to_string());
    }
    if flag("hasProfileKey") {
        let text = record
            .get("leadFailedText")
            .and_then(Value::as_str)
            .unwrap_or("");
        return string_result(text.to_string());
    }
    if flag("hasBackendKey") {
        let text = record.get("message").and_then(Value::as_str).unwrap_or("");
        return string_result(text.to_string());
    }
    string_result("null".to_string())
}

fn is_key_character(character: char) -> bool {
    character.is_alphanumeric() || "_-+/~.".contains(character)
}

fn holds_key_token(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?;
    let value = field_str(request, "value").ok_or_else(|| "invalidRequest".to_string())?;
    let min_len = request
        .get("minLength")
        .and_then(Value::as_i64)
        .unwrap_or(8);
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
            let before_ok = at == 0 || !is_key_character(haystack[at - 1]);
            let end = at + needle.len();
            let after_char = if end < haystack.len() && haystack[end] == '.' {
                haystack.get(end + 1).copied()
            } else {
                haystack.get(end).copied()
            };
            let after_ok = after_char.is_none_or(|character| !is_key_character(character));
            if before_ok && after_ok {
                return bool_result(true);
            }
        }
        at += 1;
    }
    bool_result(false)
}

fn settled(request: &Value) -> Result<Value, String> {
    let state = field_str(request, "state").ok_or_else(|| "invalidRequest".to_string())?;
    let is_reply = field_bool(request, "isReply").unwrap_or(false);
    bool_result(state == "completed" || (state == "failed" && is_reply))
}

fn terminal_state(request: &Value) -> Result<Value, String> {
    let state = field_str(request, "state").ok_or_else(|| "invalidRequest".to_string())?;
    bool_result(state == "completed" || state == "cancelled")
}

fn active_assignment(request: &Value) -> Result<Value, String> {
    let state = field_str(request, "state").ok_or_else(|| "invalidRequest".to_string())?;
    bool_result(state == "starting" || state == "running" || state == "queued")
}

fn reserves_op(request: &Value) -> Result<Value, String> {
    let resource = field_str(request, "resource").ok_or_else(|| "invalidRequest".to_string())?;
    bool_result(reserves(resource))
}

fn late_result_id(request: &Value) -> Result<Value, String> {
    let result_id = field_str(request, "resultId").ok_or_else(|| "invalidRequest".to_string())?;
    let turn_id = field_str(request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
    string_result(format!("{result_id}-late-{turn_id}"))
}

fn channel_candidate(request: &Value) -> Result<Value, String> {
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

fn late_result_parent(request: &Value) -> Result<Value, String> {
    let tasks = request
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let wanted_id = field_str(request, "taskId")
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    let parent_of = |id: &str| -> Option<Value> {
        let task = tasks.iter().find(|candidate| task_id(candidate) == id)?;
        let parent_id = task.get("parentTaskId").and_then(Value::as_str)?;
        tasks
            .iter()
            .find(|candidate| task_id(candidate) == parent_id)
            .cloned()
    };
    let parent = parent_of(&wanted_id);
    let mut above = parent.clone();
    while let Some(current) = above {
        let state = current.get("state").and_then(Value::as_str).unwrap_or("");
        if state == "paused" || state == "failed" || state == "cancelled" {
            return string_result("null".to_string());
        }
        let current_id = task_id(&current);
        above = parent_of(&current_id);
    }
    match parent {
        Some(record) => string_result(
            Value::Object(record.as_object().cloned().unwrap_or_default()).to_string(),
        ),
        None => string_result("null".to_string()),
    }
}

fn handoff_targets(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let archived_only = record.get("archivedOnly") == Some(&Value::Bool(true));
    let archived_ids: Vec<String> = record
        .get("archivedIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let channels = record
        .get("channels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let agent_names = record
        .get("agentNames")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let name_of = |id: &str| -> String {
        for pair in &agent_names {
            if let Some(items) = pair.as_array()
                && items.len() == 2
                && items[0].as_str() == Some(id)
                && let Some(name) = items[1].as_str()
            {
                return name.to_string();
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
                    .filter_map(Value::as_str)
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
        target.insert(
            "name".to_string(),
            entry.get("name").cloned().unwrap_or(Value::Null),
        );
        target.insert(
            "title".to_string(),
            entry.get("title").cloned().unwrap_or(Value::Null),
        );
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

fn eligible_members(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let member_ids: Vec<String> = record
        .get("memberIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let live_ids: Vec<String> = record
        .get("liveIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let kept: Vec<Value> = member_ids
        .into_iter()
        .filter(|id| live_ids.contains(id))
        .map(Value::String)
        .collect();
    string_result(Value::Array(kept).to_string())
}

fn new_task(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let id = text_of("id");
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id.clone()));
    out.insert("channelId".to_string(), Value::String(text_of("channelId")));
    out.insert("parentTaskId".to_string(), Value::Null);
    out.insert("rootTaskId".to_string(), Value::String(id));
    out.insert(
        "ownerAgentId".to_string(),
        record.get("ownerAgentId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "requestMessageId".to_string(),
        Value::String(text_of("messageId")),
    );
    out.insert(
        "instruction".to_string(),
        Value::String(text_of("instruction")),
    );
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

fn routing_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let channel = record
        .get("channel")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let pick = |source: &Map<String, Value>, keys: &[&str]| -> Value {
        let mut out = Map::new();
        for key in keys {
            out.insert(
                key.to_string(),
                source.get(*key).cloned().unwrap_or(Value::Null),
            );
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
                .map(|entry| {
                    pick(
                        entry,
                        &["id", "agentId", "taskRevision", "pendingRevision", "state"],
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "archived".to_string(),
        channel.get("archived").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "title".to_string(),
        channel.get("title").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "instructions".to_string(),
        channel.get("instructions").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "members".to_string(),
        channel.get("members").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "leadAgentId".to_string(),
        channel.get("leadAgentId").cloned().unwrap_or(Value::Null),
    );
    out.insert("tasks".to_string(), Value::Array(tasks));
    out.insert("assignments".to_string(), Value::Array(assignments));
    string_result(Value::Object(out).to_string())
}

fn channel_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let author = record
        .get("author")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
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
    if let Some(item_type) = record.get("itemType").and_then(Value::as_str)
        && !item_type.is_empty()
    {
        message.insert("itemType".to_string(), Value::String(item_type.to_string()));
    }
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(text_of("id")));
    out.insert("channelId".to_string(), Value::String(text_of("channelId")));
    out.insert(
        "taskId".to_string(),
        record.get("taskId").cloned().unwrap_or(Value::Null),
    );
    out.insert("author".to_string(), Value::Object(author));
    out.insert("sequence".to_string(), Value::from(0));
    out.insert("superseded".to_string(), Value::Bool(false));
    out.insert("message".to_string(), Value::Object(message));
    string_result(Value::Object(out).to_string())
}

fn without_own_name_label(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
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
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let chars: Vec<char> = text.chars().collect();
    let skip_ws = |mut pos: usize| -> usize {
        while pos < chars.len() && chars[pos].is_whitespace() {
            pos += 1;
        }
        pos
    };
    let skip_marker = |mut pos: usize| -> usize {
        if (chars.get(pos) == Some(&'*') && chars.get(pos + 1) == Some(&'*'))
            || (chars.get(pos) == Some(&'_') && chars.get(pos + 1) == Some(&'_'))
        {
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
        if capture
            .chars()
            .any(|character| matches!(character, '\n' | ':' | '*' | '_'))
        {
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
    let label = capture.trim().to_lowercase();
    let word = label
        .strip_prefix(&format!("{own} "))
        .map(|rest| rest.trim().to_string());
    let label_ok = label == own
        || word
            .as_ref()
            .is_some_and(|value| own_words.iter().any(|known| known == value));
    if !label_ok {
        return string_result(text);
    }
    let rest: String = chars[match_end..].iter().collect();
    if !rest.trim().is_empty() {
        return string_result(rest);
    }
    string_result(if streaming { String::new() } else { text })
}

fn typed_address(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let eligible: Vec<String> = record
        .get("eligible")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut members: Vec<(String, String)> = Vec::new();
    if let Some(agents) = record.get("agents").and_then(Value::as_array) {
        for agent in agents {
            let id = agent.get("id").and_then(Value::as_str).unwrap_or("");
            if !eligible.iter().any(|known| known == id) {
                continue;
            }
            let name = agent
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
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
                        !(character.is_alphanumeric()
                            || matches!(*character, '_' | '\'' | '\u{2019}' | '-'))
                    }
                }
            })
            .cloned()
            .collect();
        let longest = matches
            .iter()
            .map(|(_id, name)| name.chars().count())
            .max()
            .unwrap_or(0);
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
                Some(character)
                    if character.is_whitespace() || matches!(*character, ',' | '&') =>
                {
                    remaining.remove(0);
                }
                Some(_) => {
                    let head: String = remaining.iter().take(3).collect::<String>().to_lowercase();
                    let boundary_ok = match remaining.get(3) {
                        None => true,
                        Some(character) => {
                            !(character.is_ascii_alphanumeric() || *character == '_')
                        }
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

fn dispatch_order(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let items = record
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let flag = |entry: &Value, key: &str| entry.get(key) == Some(&Value::Bool(true));
    let any_running_answer = items
        .iter()
        .any(|item| flag(item, "running") && flag(item, "answersPerson"));
    let mut order: Vec<Value> = Vec::with_capacity(items.len());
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

fn skipped_tasks(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let task_id_target = record.get("taskId").and_then(Value::as_str).unwrap_or("");
    let req_msg_id = record
        .get("requestMessageId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let assigned: Vec<String> = record
        .get("assignedIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if let Some(tasks) = record.get("tasks").and_then(Value::as_array) {
        for task in tasks {
            let Some(mut entry) = task.as_object().cloned() else {
                continue;
            };
            let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
            let own = id == task_id_target;
            let sibling = entry.get("requestMessageId").and_then(Value::as_str) == Some(req_msg_id)
                && matches!(
                    entry.get("state").and_then(Value::as_str),
                    Some("queued") | Some("waiting")
                )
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

fn task_waits(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |entry: &Value, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let list_of = |entry: &Value, key: &str| -> Vec<String> {
        entry
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let channel_id = record
        .get("channelId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let channel_name = record
        .get("channelName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let parallel_limit = record
        .get("parallelLimit")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let tasks = record
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let assignments = record
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let settled_lookup = |list: &[Value], id: &str| -> Option<bool> {
        list.iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id))
            .map(|entry| entry.get("settled") == Some(&Value::Bool(true)))
    };
    let settled_tasks = record
        .get("settledTasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let settled_stored = record
        .get("settledStored")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let root_states = record
        .get("rootStates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let usage_limited = record
        .get("usageLimited")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let agent_work = record
        .get("agentWork")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let reserves_flags = record
        .get("reservesFlags")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let resource_waits = record
        .get("resourceWaits")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    let wait_entry = |task_id: &str, agent_id: &str, reason: &str, chan_id: &str, chan_name: &str| {
        let mut entry = Map::new();
        entry.insert("taskId".to_string(), Value::String(task_id.to_string()));
        entry.insert("agentId".to_string(), Value::String(agent_id.to_string()));
        entry.insert("reason".to_string(), Value::String(reason.to_string()));
        entry.insert("channelId".to_string(), Value::String(chan_id.to_string()));
        entry.insert(
            "channelName".to_string(),
            Value::String(chan_name.to_string()),
        );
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
            .is_some_and(|entry| entry.get("limited") == Some(&Value::Bool(true)));
        if limited {
            continue;
        }
        let root_state = root_states
            .get(index)
            .and_then(|entry| entry.get("state").and_then(Value::as_str));
        if matches!(root_state, Some("paused") | Some("failed") | Some("cancelled")) {
            continue;
        }
        if assignments
            .iter()
            .any(|entry| entry.get("taskId").and_then(Value::as_str) == Some(task_id.as_str()))
        {
            continue;
        }
        let deps = list_of(task, "dependencies");
        let unsettled = deps.iter().any(|dep| {
            !settled_lookup(&settled_tasks, dep)
                .or_else(|| settled_lookup(&settled_stored, dep))
                .unwrap_or(false)
        });
        if unsettled {
            continue;
        }
        if assignments
            .iter()
            .any(|entry| entry.get("agentId").and_then(Value::as_str) == Some(agent_id))
        {
            out.push(wait_entry(
                &task_id,
                agent_id,
                "agent-busy",
                &channel_id,
                &channel_name,
            ));
            continue;
        }
        if let Some(work_entry) = agent_work
            .iter()
            .find(|entry| entry.get("agentId").and_then(Value::as_str) == Some(agent_id))
        {
            let distinct = work_entry
                .get("distinctCount")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let limit = work_entry.get("limit").and_then(Value::as_i64).unwrap_or(0);
            if let Some(first_id) = work_entry.get("firstChannelId").and_then(Value::as_str)
                && distinct >= limit
            {
                out.push(wait_entry(
                    &task_id,
                    agent_id,
                    "agent-busy",
                    first_id,
                    work_entry
                        .get("firstChannelName")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ));
                continue;
            }
        }
        if assignments.len() as i64 >= parallel_limit {
            let mut entry = wait_entry(
                &task_id,
                agent_id,
                "channel-full",
                &channel_id,
                &channel_name,
            );
            let mut working: Vec<Value> = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for assignment in &assignments {
                let working_id = assignment
                    .get("agentId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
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
        if !reserves_flags
            .get(index)
            .is_some_and(|entry| entry == &Value::Bool(true))
        {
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
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run_request(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "taskWaits" => task_waits(&request),
        "skippedTasks" => skipped_tasks(&request),
        "dispatchOrder" => dispatch_order(&request),
        "typedAddress" => typed_address(&request),
        "withoutOwnNameLabel" => without_own_name_label(&request),
        "handoffTargets" => handoff_targets(&request),
        "eligibleMembers" => eligible_members(&request),
        "newTask" => new_task(&request),
        "routingState" => routing_state(&request),
        "channelMessage" => channel_message(&request),
        "withoutFolders" => without_folders(&request),
        "handoffAuthorId" => handoff_author_id(&request),
        "routingRequest" => routing_request(&request),
        "routingFailureText" => routing_failure_text(&request),
        "holdsKeyToken" => holds_key_token(&request),
        "settled" => settled(&request),
        "terminalState" => terminal_state(&request),
        "activeAssignment" => active_assignment(&request),
        "reserves" => reserves_op(&request),
        "lateResultId" => late_result_id(&request),
        "channelCandidate" => channel_candidate(&request),
        "lateResultParent" => late_result_parent(&request),
        "descendants" => {
            let tasks = request
                .get("tasks")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let root = field_str(&request, "id")
                .ok_or_else(|| "invalidRequest".to_string())?
                .to_string();
            let mut selected: Vec<String> = vec![root];
            let mut changed = true;
            while changed {
                changed = false;
                for task in &tasks {
                    let parent = task.get("parentTaskId").and_then(Value::as_str);
                    let id = task_id(task);
                    if let Some(parent) = parent
                        && selected.iter().any(|known| known == parent)
                        && !selected.iter().any(|known| known == &id)
                    {
                        selected.push(id);
                        changed = true;
                    }
                }
            }
            let kept: Vec<Value> = tasks
                .iter()
                .filter(|task| {
                    selected.iter().any(|known| known == &task_id(task)) && !is_terminal(task)
                })
                .cloned()
                .collect();
            string_result(Value::Array(kept).to_string())
        }
        "dependsOn" => {
            let tasks = request
                .get("tasks")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let id = field_str(&request, "id")
                .ok_or_else(|| "invalidRequest".to_string())?
                .to_string();
            let target = field_str(&request, "target")
                .ok_or_else(|| "invalidRequest".to_string())?
                .to_string();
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
                let dependencies: Vec<String> = task
                    .get("dependencies")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                dependencies
                    .iter()
                    .any(|dependency| visit(tasks, dependency, target, seen))
            }
            bool_result(visit(&tasks, &id, &target, &mut Vec::new()))
        }
        "conflictingResource" => {
            let left =
                field_str_array(&request, "left").ok_or_else(|| "invalidRequest".to_string())?;
            let right =
                field_str_array(&request, "right").ok_or_else(|| "invalidRequest".to_string())?;
            let sep = field_str(&request, "sep").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(conflicting_resource(&left, &right, sep).unwrap_or_default().to_owned())
        }
        "releasedParent" => {
            let parent = request.get("parent").and_then(Value::as_object).cloned();
            let ready =
                field_bool(&request, "parentWaiting").ok_or_else(|| "invalidRequest".to_string())?
                    && field_bool(&request, "depsSettled")
                        .ok_or_else(|| "invalidRequest".to_string())?;
            if !ready {
                string_result("[]".to_string())
            } else if let Some(mut parent_record) = parent {
                parent_record.insert("state".to_string(), Value::String("queued".to_string()));
                let revision = parent_record
                    .get("revision")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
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
pub unsafe extern "C" fn openbot_native_channel_graph_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run_request(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run_request;
    use serde_json::json;

    #[test]
    fn handles_typed_address_own_name_label_and_dispatch_order() {
        let addressed = run_request(json!({
            "op": "typedAddress",
            "eligible": ["a1", "a2"],
            "agents": [
                { "id": "a1", "name": "Sofía" },
                { "id": "a2", "name": "Mateo" }
            ],
            "text": "@Sofía and @Mateo revisen esto"
        }))
        .expect("typedAddress");
        assert_eq!(addressed["value"], json!(["a1", "a2"]));

        let stripped = run_request(json!({
            "op": "withoutOwnNameLabel",
            "text": "**Sofía**: Hola equipo 🚀",
            "name": "Sofía",
            "streaming": false,
            "ownLabelWords": ["answer"]
        }))
        .expect("withoutOwnNameLabel");
        assert_eq!(stripped["value"], "Hola equipo 🚀");

        let order = run_request(json!({
            "op": "dispatchOrder",
            "items": [
                { "running": false, "answersPerson": false, "queued": true },
                { "running": false, "answersPerson": true, "queued": true }
            ]
        }))
        .expect("dispatchOrder");
        assert_eq!(order["value"], json!([1, 0]));
    }

    #[test]
    fn handles_descendants_depends_on_and_resource_conflicts() {
        let tasks = json!([
            { "id": "t1", "parentTaskId": null, "state": "running", "dependencies": [] },
            { "id": "t2", "parentTaskId": "t1", "state": "queued", "dependencies": ["t1"] },
            { "id": "t3", "parentTaskId": "t2", "state": "completed", "dependencies": ["t2"] }
        ]);
        let desc = run_request(json!({
            "op": "descendants",
            "tasks": tasks,
            "id": "t1"
        }))
        .expect("descendants");
        assert!(desc["value"].as_str().expect("json").contains("t2"));
        assert!(!desc["value"].as_str().expect("json").contains("t3"));

        let dep = run_request(json!({
            "op": "dependsOn",
            "tasks": tasks,
            "id": "t3",
            "target": "t1"
        }))
        .expect("dependsOn");
        assert_eq!(dep["value"], true);

        let conflict = run_request(json!({
            "op": "conflictingResource",
            "left": ["workspace:/repo/sub"],
            "right": ["workspace:/repo"],
            "sep": "/"
        }))
        .expect("conflictingResource");
        assert_eq!(conflict["value"], "workspace:/repo/sub");
    }
}
