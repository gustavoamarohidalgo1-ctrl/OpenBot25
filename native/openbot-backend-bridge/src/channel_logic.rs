use indexmap::IndexSet;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn strings_of(value: &Value, key: &str) -> Vec<String> {
    value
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
}

fn string_list(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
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
}

fn set_field(record: &mut Map<String, Value>, key: &str, value: Value) {
    record.insert(key.to_string(), value);
}

fn value_text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn finite_numbers(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.as_f64().is_some_and(f64::is_finite),
        Value::Array(items) => items.iter().all(finite_numbers),
        Value::Object(record) => record.values().all(finite_numbers),
        _ => true,
    }
}

fn flow_call(op: &str, fields: Value) -> Result<Value, String> {
    let mut map = match fields {
        Value::Object(map) => map,
        _ => return Err(invalid()),
    };
    map.insert("op".to_string(), Value::String(format!("channelFlow.{op}")));
    let response = crate::channel_flow::run(Value::Object(map))?;
    response.get("value").cloned().ok_or_else(invalid)
}

fn capture_flow(op: &str, input: &Map<String, Value>) -> Result<Value, String> {
    flow_call(&format!("capture.{op}"), Value::Object(input.clone()))
}

fn service_flow(op: &str, input: Value) -> Result<Value, String> {
    flow_call(&format!("service.{op}"), input)
}

fn scheduling_flow(op: &str, input: Value) -> Result<Value, String> {
    flow_call(&format!("serviceScheduling.{op}"), input)
}

fn is_terminal_state(state: &str) -> bool {
    state == "completed" || state == "cancelled"
}

fn is_terminal_task(task: &Value) -> bool {
    task.get("state")
        .and_then(Value::as_str)
        .is_some_and(is_terminal_state)
}

fn is_reply_task(task: &Value) -> bool {
    let parent = task.get("parentTaskId").and_then(Value::as_str);
    let request = task.get("requestMessageId").and_then(Value::as_str);
    let first_source = task
        .get("sourceMessageIds")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_str);
    parent.is_some()
        && request.is_some_and(|text| text.starts_with("channel-reply-"))
        && first_source == request
}

fn settled_state(task: &Value, state: &str) -> bool {
    state == "completed" || (state == "failed" && is_reply_task(task))
}

fn settled_task(task: &Value) -> bool {
    let state = task.get("state").and_then(Value::as_str).unwrap_or("");
    settled_state(task, state)
}

fn active_assignment(assignment: &Value) -> bool {
    matches!(
        assignment.get("state").and_then(Value::as_str),
        Some("starting") | Some("running") | Some("queued")
    )
}

fn task_id(task: &Value) -> String {
    value_text(task, "id")
}

fn descendants_nonterminal(tasks: &[Value], root: &str) -> Vec<Value> {
    let mut selected: Vec<String> = vec![root.to_string()];
    let mut changed = true;
    while changed {
        changed = false;
        for task in tasks {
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
    tasks
        .iter()
        .filter(|task| {
            selected.iter().any(|known| known == &task_id(task)) && !is_terminal_task(task)
        })
        .cloned()
        .collect()
}

fn without_own_name_label_text(text: &str, name: &str, streaming: bool) -> String {
    let own_words = [
        "answer", "check", "here", "item", "note", "reply", "report", "result", "summary", "update",
    ];
    let own = name.trim().to_lowercase();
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
        return text.to_string();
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
        return text.to_string();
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
        return text.to_string();
    }
    let rest: String = chars[match_end..].iter().collect();
    if !rest.trim().is_empty() {
        return rest;
    }
    if streaming {
        String::new()
    } else {
        text.to_string()
    }
}

fn holds_key_token(text: &str, value: &str, min_length: usize) -> bool {
    if value.chars().count() < min_length {
        return false;
    }
    let haystack: Vec<char> = text.chars().collect();
    let needle: Vec<char> = value.chars().collect();
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let is_key_character =
        |character: char| character.is_alphanumeric() || "_-+/~.".contains(character);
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
                return true;
            }
        }
        at += 1;
    }
    false
}

fn channel_result_id_for(assignment: &Value) -> String {
    let id = assignment.get("id").and_then(Value::as_str).unwrap_or("");
    let revision = assignment
        .get("taskRevision")
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as i64;
    format!("channel-result-{id}-revision-{revision}")
}

fn late_result_id_for(assignment: &Value, turn_id: &str) -> String {
    format!("{}-late-{turn_id}", channel_result_id_for(assignment))
}

fn is_narration_id(id: &str, provider: Option<&str>) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if id.ends_with(":assistant") {
        return true;
    }
    if id
        .rfind(":narration:")
        .is_some_and(|at| digits(&id[at + 11..]))
    {
        return true;
    }
    if id.rfind(":text:").is_some_and(|at| digits(&id[at + 6..])) {
        return true;
    }
    if id
        .rfind(":assistant:")
        .is_some_and(|at| digits(&id[at + 11..]))
    {
        return true;
    }
    provider == Some("codex")
        && id.strip_prefix("msg_").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn is_work_note(item_type: &str) -> bool {
    item_type == "commentary" || item_type == "plan" || item_type == "subagents"
}

fn message_text_answer(message: &Value) -> bool {
    let item_type = message
        .get("itemType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let attachments_length = message
        .get("attachments")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    !is_work_note(item_type)
        && item_type != "question_prompt"
        && attachments_length == 0
        && !js_truthy(message.get("imageGeneration"))
        && !js_truthy(message.get("videoGeneration"))
}

fn is_no_update_answer(text: &str) -> bool {
    let answer = js_trim(text);
    answer == "[[no-update]]" || answer.to_lowercase() == "[silent]"
}

fn may_become_no_update_answer(text: &str) -> bool {
    let answer = js_trim(text);
    "[[no-update]]".starts_with(answer) || "[silent]".starts_with(&answer.to_lowercase())
}

fn is_no_update_marker_text(message: &Value) -> bool {
    let author = message.get("author").and_then(Value::as_str).unwrap_or("");
    if author != "assistant" || !message_text_answer(message) {
        return false;
    }
    let text = message.get("text").and_then(Value::as_str).unwrap_or("");
    let trimmed = js_trim(text);
    if message.get("status").and_then(Value::as_str) == Some("streaming") {
        !trimmed.is_empty() && may_become_no_update_answer(trimmed)
    } else {
        is_no_update_answer(trimmed)
    }
}

fn js_stringify_message(value: Option<&Value>) -> Option<String> {
    let message = value
        .and_then(Value::as_object)
        .and_then(|record| record.get("message"));
    message.and_then(|item| serde_json::to_string(item).ok())
}

fn find_assignment_by_id<'a>(
    assignments: &'a [Value],
    extra: &'a [Value],
    id: &str,
) -> Option<&'a Value> {
    assignments
        .iter()
        .find(|assignment| assignment.get("id").and_then(Value::as_str) == Some(id))
        .or_else(|| {
            extra
                .iter()
                .find(|assignment| assignment.get("id").and_then(Value::as_str) == Some(id))
        })
}

fn opt_same(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

fn channel_candidate_message(message: &Value) -> bool {
    let author = message.get("author").and_then(Value::as_str);
    let has_attachments = message
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty())
        && author != Some("user");
    let has_question = js_truthy(message.get("questionPrompt"));
    let sign_in = message_sign_in_event(message);
    let setting = message_setting_link_event(message);
    author == Some("assistant") || has_question || has_attachments || sign_in || setting
}

fn message_sign_in_event(message: &Value) -> bool {
    if message.get("author").and_then(Value::as_str) != Some("system")
        || message.get("source").and_then(Value::as_str) != Some("system")
        || message.get("status").and_then(Value::as_str) != Some("completed")
    {
        return false;
    }
    let Some(item_type) = message.get("itemType").and_then(Value::as_str) else {
        return false;
    };
    let Some(rest) = item_type.strip_prefix("mcp-sign-in:") else {
        return false;
    };
    !rest.is_empty()
        && rest.len() <= 116
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn message_setting_link_event(message: &Value) -> bool {
    if message.get("author").and_then(Value::as_str) != Some("system")
        || message.get("source").and_then(Value::as_str) != Some("system")
        || message.get("status").and_then(Value::as_str) != Some("completed")
    {
        return false;
    }
    let Some(item_type) = message.get("itemType").and_then(Value::as_str) else {
        return false;
    };
    let Some(rest) = item_type.strip_prefix("setting-link:") else {
        return false;
    };
    matches!(
        rest,
        "general.send-shortcut"
            | "general.sort-chats"
            | "general.agent-steps"
            | "general.compact-message-actions"
            | "general.external-links"
            | "appearance.theme"
            | "appearance.language"
            | "appearance.interface-size"
            | "appearance.interface-font"
            | "appearance.code-font"
            | "appearance.chat-color"
            | "appearance.bubble-style"
            | "appearance.chat-background"
            | "appearance.logo-color"
            | "notifications.desktop"
            | "notifications.preview"
            | "notifications.task-sound"
            | "notifications.action-sounds"
            | "voice.dictation"
            | "voice.dictation-language"
            | "voice.read-replies"
            | "voice.speech-voice"
            | "voice.speech-speed"
            | "voice.talk-key"
            | "voice.codex-live"
            | "voice.server"
            | "phones.devices"
            | "app.launch-at-login"
            | "app.restore-workspace"
            | "app.fast-server-connection"
            | "app.keep-awake"
            | "app.keep-awake-on-battery"
            | "island.show"
            | "dock.show"
            | "dock.agents"
            | "computer-use.permissions"
            | "updates.track"
            | "updates.auto-install"
            | "credits.explainer"
            | "agent.model"
            | "agent.backup-models"
            | "agent.chat-color"
            | "agent.instructions"
            | "agent.memories"
            | "agent.skills"
            | "agent.routines"
            | "agent.notification-level"
            | "agent.access"
            | "agent.computer-use"
            | "agent.local-scripts"
            | "agent.folders"
            | "agent.busy-message"
            | "agent.browser-profile"
            | "agent.new-chat"
            | "agent.starts-new-chats"
            | "agent.plan-card"
            | "agent.builtin-memory"
    )
}

fn op_store_sql() -> Result<Value, String> {
    let shown = r#"(instr(message_json, '"deleted"') = 0 OR json_extract(message_json, '$.deleted') IS NOT 1)"#;
    let shown_m = shown.replace("message_json", "m.message_json");
    let channel_summary = format!(
        "SELECT c.channel_json AS channel_json,\n  (SELECT m.message_json FROM projection_channel_messages AS m\n    WHERE m.channel_id = c.channel_id\n      AND {shown_m}\n      AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'plan'\n      AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'subagents'\n      AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'commentary'\n    ORDER BY m.sequence DESC, m.message_id DESC LIMIT 1) AS latest_json\n  FROM projection_channels AS c ORDER BY c.rowid"
    );
    let task_counts = "SELECT\n    COALESCE(SUM(json_extract(task_json, '$.state') = 'running'), 0) AS running,\n    COALESCE(SUM(json_extract(task_json, '$.state') IN ('queued', 'waiting', 'running')), 0) AS open\n  FROM projection_channel_tasks WHERE channel_id = ?";
    let channel_threads = "SELECT channel_id, agent_id, thread_id FROM projection_channel_contexts ORDER BY channel_id, agent_id";
    let unread_count = format!(
        "SELECT COUNT(*) AS unread FROM projection_channel_messages AS m\n  WHERE m.channel_id = ?\n    AND m.sequence > COALESCE(\n      (SELECT r.through_sequence FROM projection_channel_reads AS r\n        WHERE r.channel_id = ? AND r.member_id = ?), 0)\n    AND {shown_m}\n    AND json_extract(m.message_json, '$.author.id') IS NOT ?\n    AND json_extract(m.message_json, '$.author.id') IS NOT ?\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'plan'\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'subagents'\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'channel-change'\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'context-reset'\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') != 'commentary'\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') NOT LIKE ?\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') NOT LIKE ?\n    AND COALESCE(json_extract(m.message_json, '$.message.itemType'), '') NOT LIKE ?"
    );
    let messages_after_read = format!(
        "SELECT COUNT(*) AS messages FROM (\n  SELECT 1 FROM projection_channel_messages\n  WHERE channel_id = ?\n    AND sequence > COALESCE(\n      (SELECT through_sequence FROM projection_channel_reads WHERE channel_id = ? AND member_id = ?), 0)\n    AND {shown}\n  LIMIT ?)"
    );
    let member_folder_columns = "json_extract(channel_json, '$.folders') AS folders, json_extract(channel_json, '$.members') AS members, json_extract(channel_json, '$.archived') AS archived";
    Ok(json!({
        "shownMessageSql": shown,
        "channelSummaryRowsSql": channel_summary,
        "taskCountsSql": task_counts,
        "channelThreadsSql": channel_threads,
        "unreadCountSql": unread_count,
        "messagesAfterReadSql": messages_after_read,
        "memberFolderColumns": member_folder_columns,
    }))
}

fn op_state_sql(input: &Map<String, Value>) -> Result<Value, String> {
    let states = array_field(input, "states")?;
    let placeholders = vec!["?"; states.len()].join(", ");
    let ranking = (0..states.len())
        .map(|index| format!("WHEN ? THEN {index}"))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(json!({ "placeholders": placeholders, "ranking": ranking }))
}

fn op_store_plans() -> Result<Value, String> {
    Ok(json!({
        "deleteProjectionTables": [
            "projection_channel_contexts",
            "projection_channel_summaries",
            "projection_channel_reads",
            "projection_channel_assignments",
            "projection_channel_tasks",
            "projection_channel_messages",
            "projection_channel_routine_runs",
            "projection_channel_routines",
            "projection_channel_memories",
        ],
        "rebuildTables": ["assignments", "tasks", "messages", "summaries", "reads", "contexts", "memories"],
    }))
}

fn parse_member_agent_ids(members: Option<&Value>) -> Vec<String> {
    let Some(Value::String(text)) = members else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(items) = parsed.as_array() else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for item in items {
        if let Some(Value::String(agent_id)) =
            item.as_object().and_then(|record| record.get("agentId"))
        {
            ids.push(agent_id.clone());
        }
    }
    ids
}

fn parse_folder_paths(folders: Option<&Value>) -> Option<Vec<String>> {
    let Value::String(text) = folders? else {
        return None;
    };
    let parsed = serde_json::from_str::<Value>(text).ok()?;
    let items = parsed.as_array()?;
    if items.len() > 8 {
        return None;
    }
    let mut paths = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(path) = item else {
            return None;
        };
        if path.is_empty() || path.encode_utf16().count() > 4096 {
            return None;
        }
        paths.push(path.clone());
    }
    Some(paths)
}

fn member_folder_source_value(
    folders: Option<Vec<String>>,
    agent_ids: Vec<String>,
    archived: bool,
) -> Value {
    let Some(folders) = folders else {
        return Value::Null;
    };
    if archived || folders.is_empty() {
        return Value::Null;
    }
    let key_value = json!([folders, agent_ids]);
    let Ok(key) = serde_json::to_string(&key_value) else {
        return Value::Null;
    };
    json!({
        "key": key,
        "folders": folders,
        "agentIds": agent_ids,
    })
}

fn op_stored_member_folder_source(input: &Map<String, Value>) -> Result<Value, String> {
    let row = input
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let agent_ids = parse_member_agent_ids(row.get("members"));
    let folders = parse_folder_paths(row.get("folders"));
    let archived = row.get("archived") == Some(&Value::Bool(true))
        || row
            .get("archived")
            .and_then(Value::as_f64)
            .is_some_and(|value| value == 1.0);
    Ok(member_folder_source_value(folders, agent_ids, archived))
}

fn op_member_folder_source(input: &Map<String, Value>) -> Result<Value, String> {
    let archived = bool_field(input, "archived")?;
    let folders_present = flag(input, "foldersPresent");
    let agent_ids = string_list(input, "agentIds");
    if !folders_present {
        return Ok(Value::Null);
    }
    let folders = string_list(input, "folders");
    Ok(member_folder_source_value(
        Some(folders),
        agent_ids,
        archived,
    ))
}

fn op_parsed_json_column(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(Value::String(text)) = input.get("text") else {
        return Ok(json!({ "kind": "fallback" }));
    };
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return Ok(json!({ "kind": "fallback" }));
    };
    Ok(json!({ "kind": "value", "value": parsed }))
}

fn op_older_extent(input: &Map<String, Value>) -> Result<Value, String> {
    let row_value = input.get("row").unwrap_or(&Value::Null);
    if row_value.is_null() {
        return Ok(json!({ "olderCount": 0 }));
    }
    if !finite_numbers(row_value) {
        return Err(invalid());
    }
    let row = row_value.as_object().ok_or_else(invalid)?;
    let older_count = match row.get("older_count") {
        Some(Value::Number(number)) if number.as_f64().is_some_and(f64::is_finite) => {
            Value::Number(number.clone())
        }
        _ => return Err(invalid()),
    };
    let mut out = Map::new();
    out.insert("olderCount".to_string(), older_count);
    match row.get("oldest_at") {
        Some(Value::String(text)) => {
            out.insert("oldestAt".to_string(), Value::String(text.clone()));
        }
        Some(Value::Null) => {}
        _ => return Err(invalid()),
    }
    Ok(Value::Object(out))
}

fn op_summary_output(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = array_field(input, "inputs")?;
    let mut summaries = Vec::with_capacity(rows.len());
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let mut summary = record
            .get("channel")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for key in ["unreadCount", "activeTasks", "openTasks"] {
            summary.insert(
                key.to_string(),
                record.get(key).cloned().unwrap_or_else(|| Value::from(0)),
            );
        }
        let last_message = match record.get("latest") {
            Some(latest) if !latest.is_null() => {
                let author = json!({
                    "kind": latest.get("authorKind").cloned().unwrap_or(Value::Null),
                    "id": latest.get("authorId").cloned().unwrap_or(Value::Null),
                });
                json!({
                    "authorName": latest.get("authorName").cloned().unwrap_or(Value::Null),
                    "author": author,
                    "status": latest.get("status").cloned().unwrap_or(Value::Null),
                    "text": latest.get("text").cloned().unwrap_or(Value::Null),
                    "at": latest.get("at").cloned().unwrap_or(Value::Null),
                })
            }
            _ => Value::Null,
        };
        summary.insert("lastMessage".to_string(), last_message);
        let member_ids = strings_of(row, "memberAgentIds");
        let threads = row
            .get("threads")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|thread| {
                        thread
                            .get("agentId")
                            .and_then(Value::as_str)
                            .is_some_and(|agent| member_ids.iter().any(|known| known == agent))
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        summary.insert("threads".to_string(), Value::Array(threads));
        summaries.push(Value::Object(summary));
    }
    Ok(Value::Array(summaries))
}

fn op_rebuild_event(input: &Map<String, Value>) -> Result<Value, String> {
    let event_type = text_field(input, "eventType")?;
    let parsed = input.get("payload").cloned().unwrap_or(Value::Null);
    let Some(record) = parsed.as_object() else {
        return Ok(json!({ "error": "Invalid channel event." }));
    };
    let error = |text: &str| -> Result<Value, String> { Ok(json!({ "error": text })) };
    match event_type {
        "channel.changed" => {
            let Some(messages) = record.get("messages").and_then(Value::as_array) else {
                return error("Invalid channel change event.");
            };
            let Some(tasks) = record.get("tasks").and_then(Value::as_array) else {
                return error("Invalid channel change event.");
            };
            let Some(assignments) = record.get("assignments").and_then(Value::as_array) else {
                return error("Invalid channel change event.");
            };
            Ok(json!({
                "kind": "changed",
                "channel": record.get("channel").cloned().unwrap_or(Value::Null),
                "messages": messages,
                "tasks": tasks,
                "assignments": assignments,
            }))
        }
        "channel.context-created" => {
            let (Some(agent_id), Some(thread_id)) = (
                record.get("agentId").and_then(Value::as_str),
                record.get("threadId").and_then(Value::as_str),
            ) else {
                return error("Invalid channel context event.");
            };
            Ok(json!({
                "kind": "context-created",
                "agentId": agent_id,
                "threadId": thread_id,
            }))
        }
        "channel.context-accepted" => {
            let (Some(agent_id), Some(session_id), Some(through), Some(version)) = (
                record.get("agentId").and_then(Value::as_str),
                record.get("sessionId").and_then(Value::as_str),
                record
                    .get("throughSequence")
                    .filter(|value| value.is_number()),
                record
                    .get("summaryVersion")
                    .filter(|value| value.is_number()),
            ) else {
                return error("Invalid context acceptance event.");
            };
            Ok(json!({
                "kind": "context-accepted",
                "agentId": agent_id,
                "sessionId": session_id,
                "throughSequence": through,
                "summaryVersion": version,
            }))
        }
        "channel.summarized" => {
            let (Some(text), Some(version), Some(through)) = (
                record.get("text").and_then(Value::as_str),
                record.get("version").filter(|value| value.is_number()),
                record
                    .get("throughSequence")
                    .filter(|value| value.is_number()),
            ) else {
                return error("Invalid channel summary event.");
            };
            Ok(json!({
                "kind": "summarized",
                "text": text,
                "version": version,
                "throughSequence": through,
            }))
        }
        "channel.read" => {
            let (Some(member_id), Some(through)) = (
                record.get("memberId").and_then(Value::as_str),
                record
                    .get("throughSequence")
                    .filter(|value| value.is_number()),
            ) else {
                return error("Invalid channel read event.");
            };
            Ok(json!({
                "kind": "read",
                "memberId": member_id,
                "throughSequence": through,
            }))
        }
        _ => error("Unknown channel event."),
    }
}

fn op_without_folders(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input
        .get("channel")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    for (key, value) in channel {
        if key != "folders" {
            out.insert(key, value);
        }
    }
    Ok(Value::Object(out))
}

fn op_handoff_author_id(input: &Map<String, Value>) -> Result<Value, String> {
    let prefix = text_field(input, "prefix")?;
    let agent_id = text_field(input, "agentId")?;
    Ok(Value::String(format!("{prefix}{agent_id}")))
}

fn op_handoff_sender_agent_id(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = opt_text(input, "kind").unwrap_or("");
    let id = opt_text(input, "id").unwrap_or("");
    let prefix = "agent:";
    let value = if kind == "member" && id.starts_with(prefix) {
        let rest = &id[prefix.len()..];
        if rest.is_empty() {
            None
        } else {
            Some(rest.to_string())
        }
    } else {
        None
    };
    Ok(value.map_or(Value::Null, Value::String))
}

fn op_handoff_sender_task_id(input: &Map<String, Value>) -> Result<Value, String> {
    let present = flag(input, "present");
    let value = opt_text(input, "value").unwrap_or("");
    if present && !value.is_empty() {
        Ok(Value::String(value.to_string()))
    } else {
        Ok(Value::Null)
    }
}

fn op_capture_message_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = capture_flow("channelCaptureMessageAll", input)?;
    let record = raw.as_object();
    let action = record
        .and_then(|item| item.get("action"))
        .and_then(Value::as_str);
    if action == Some("skip") {
        return Ok(json!({ "action": "skip" }));
    }
    if action == Some("push") {
        let entry_id = record
            .and_then(|item| item.get("entryId"))
            .and_then(Value::as_str);
        let message_id = record
            .and_then(|item| item.get("messageId"))
            .and_then(Value::as_str);
        if let (Some(entry_id), Some(message_id)) = (entry_id, message_id) {
            return Ok(json!({
                "action": "push",
                "entryId": entry_id,
                "messageId": message_id,
                "value": record.and_then(|item| item.get("value")).cloned().unwrap_or(Value::Null),
            }));
        }
    }
    Ok(json!({ "action": "skip" }))
}

fn op_capture_decision_value(name: &str, input: &Map<String, Value>) -> Result<Value, String> {
    capture_flow(name, input)
}

fn op_unanswered_reason_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = capture_flow("channelUnansweredReasonAll", input)?;
    let kind = raw
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    Ok(Value::String(kind.to_string()))
}

fn op_channel_remember_validation_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = capture_flow("channelRememberValidationAll", input)?;
    Ok(raw.get("action").cloned().unwrap_or(Value::Null))
}

fn op_channel_complete_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    set_field(&mut fields, "hasAssignment", Value::Bool(true));
    set_field(&mut fields, "assignmentActive", Value::Bool(true));
    set_field(&mut fields, "pendingRevision", Value::Null);
    for (key, value) in input {
        fields.insert(key.clone(), value.clone());
    }
    let raw = capture_flow("channelCompleteAll", &fields)?;
    let action = raw.get("action").and_then(Value::as_str);
    if action == Some("apply") {
        let Some(state) = raw.get("state").and_then(Value::as_str) else {
            return Err(invalid());
        };
        let Some(updated) = raw.get("updatedTasks").and_then(Value::as_array) else {
            return Err(invalid());
        };
        let normalized = if state == "interrupted" {
            "interrupted"
        } else if state == "failed" {
            "failed"
        } else {
            "completed"
        };
        return Ok(json!({
            "action": "apply",
            "state": normalized,
            "updatedTasks": updated,
        }));
    }
    if action == Some("none") {
        return Ok(json!({ "action": "none" }));
    }
    Err(invalid())
}

fn op_routing_error_match(input: &Map<String, Value>) -> Result<Value, String> {
    let is_error = flag(input, "isError");
    let message = opt_text(input, "message").unwrap_or("");
    let timeout_text = opt_text(input, "timeoutText").unwrap_or("\u{0}");
    let tool_text = opt_text(input, "toolUseText").unwrap_or("\u{1}");
    Ok(json!({
        "timedOut": is_error && message == timeout_text,
        "usedTool": is_error && message == tool_text,
    }))
}

fn op_lead_failure_key(input: &Map<String, Value>) -> Result<Value, String> {
    let code = opt_text(input, "causeCode").unwrap_or("");
    let key: Option<&str> = match code {
        "provider_unavailable" | "rate_limit" => Some("error.backend.channelLeadBusy"),
        "network" => Some("error.backend.channelLeadOffline"),
        "authentication" => Some("error.backend.channelLeadSignIn"),
        "model_not_found" => Some("error.backend.channelLeadModelGone"),
        "invalid_request" => Some("error.backend.channelLeadRefused"),
        "permission" => Some("error.backend.channelLeadNotPermitted"),
        "billing" => Some("error.backend.channelLeadBilling"),
        "usage_limit" => Some("error.backend.channelLeadUsageLimit"),
        "content_blocked" => Some("error.backend.channelLeadBlocked"),
        "context_too_long" => Some("error.backend.channelRoutingTooLong"),
        "timeout" => Some("error.backend.channelLeadTimedOut"),
        "empty_answer" => Some("error.backend.channelLeadNoAnswer"),
        "provider_internal_error" => Some("error.backend.channelLeadProviderError"),
        "provider_exited" => Some("error.backend.channelLeadStopped"),
        _ => None,
    };
    Ok(key.map_or(Value::Null, |value| Value::String(value.to_string())))
}

fn op_routing_failure_text(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "isError") || !flag(input, "isFixed") {
        return Ok(Value::Null);
    }
    if flag(input, "hasProfileKey") {
        let text = opt_text(input, "leadFailedText").unwrap_or("");
        return Ok(Value::String(text.to_string()));
    }
    if flag(input, "hasBackendKey") {
        let text = opt_text(input, "message").unwrap_or("");
        return Ok(Value::String(text.to_string()));
    }
    Ok(Value::Null)
}

fn op_channel_note_eligible(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(message) = input.get("message") else {
        return Ok(Value::Bool(false));
    };
    let provider = opt_text(input, "provider");
    let has_turn = message.get("turnId").is_some();
    let author_assistant = message.get("author").and_then(Value::as_str) == Some("assistant");
    let item_commentary = message.get("itemType").and_then(Value::as_str) == Some("commentary");
    let id = message.get("id").and_then(Value::as_str).unwrap_or("");
    Ok(Value::Bool(
        has_turn && author_assistant && item_commentary && is_narration_id(id, provider),
    ))
}

fn op_without_own_name_label(input: &Map<String, Value>) -> Result<Value, String> {
    let text = opt_text(input, "text").unwrap_or("");
    let name = opt_text(input, "name").unwrap_or("");
    let streaming = flag(input, "streaming");
    Ok(Value::String(without_own_name_label_text(
        text, name, streaming,
    )))
}

fn op_holds_key_token(input: &Map<String, Value>) -> Result<Value, String> {
    let text = text_field(input, "text")?;
    let value = text_field(input, "value")?;
    let min_length = input.get("minLength").and_then(Value::as_i64).unwrap_or(8);
    let min_length = usize::try_from(min_length).unwrap_or(0);
    Ok(Value::Bool(holds_key_token(text, value, min_length)))
}

fn op_channel_result_id(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let revision = input
        .get("revision")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    Ok(Value::String(format!(
        "channel-result-{id}-revision-{}",
        revision as i64
    )))
}

fn op_settled(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    let state = match input.get("state") {
        Some(Value::String(text)) => text.as_str(),
        _ => task.get("state").and_then(Value::as_str).unwrap_or(""),
    };
    Ok(Value::Bool(settled_state(task, state)))
}

fn op_late_result_id(input: &Map<String, Value>) -> Result<Value, String> {
    let result_id = text_field(input, "resultId")?;
    let turn_id = text_field(input, "turnId")?;
    Ok(Value::String(format!("{result_id}-late-{turn_id}")))
}

fn op_late_result_parent(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let wanted_id = text_field(input, "taskId")?.to_string();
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
            return Ok(Value::Null);
        }
        let current_id = task_id(&current);
        above = parent_of(&current_id);
    }
    Ok(parent.unwrap_or(Value::Null))
}

fn op_terminal(input: &Map<String, Value>) -> Result<Value, String> {
    let state = text_field(input, "state")?;
    Ok(Value::Bool(is_terminal_state(state)))
}

fn op_active_assignment(input: &Map<String, Value>) -> Result<Value, String> {
    let state = text_field(input, "state")?;
    Ok(Value::Bool(matches!(
        state,
        "starting" | "running" | "queued"
    )))
}

fn op_descendants(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let id = text_field(input, "id")?;
    Ok(Value::Array(descendants_nonterminal(tasks, id)))
}

fn op_channel_candidate(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").ok_or_else(invalid)?;
    Ok(Value::Bool(channel_candidate_message(message)))
}

fn op_routing_state(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input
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
    let tasks: Vec<Value> = input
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
    let assignments: Vec<Value> = input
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
    let encoded = serde_json::to_string(&Value::Object(out)).map_err(|_| invalid())?;
    Ok(Value::String(encoded))
}

fn op_channel_message(input: &Map<String, Value>) -> Result<Value, String> {
    let text_of = |key: &str| opt_text(input, key).unwrap_or("").to_string();
    let author = input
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
    if let Some(item_type) = opt_text(input, "itemType")
        && !item_type.is_empty()
    {
        message.insert("itemType".to_string(), Value::String(item_type.to_string()));
    }
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(text_of("id")));
    out.insert("channelId".to_string(), Value::String(text_of("channelId")));
    out.insert(
        "taskId".to_string(),
        input.get("taskId").cloned().unwrap_or(Value::Null),
    );
    out.insert("author".to_string(), Value::Object(author));
    out.insert("sequence".to_string(), Value::from(0));
    out.insert("superseded".to_string(), Value::Bool(false));
    out.insert("message".to_string(), Value::Object(message));
    Ok(Value::Object(out))
}

fn op_skipped_tasks(input: &Map<String, Value>) -> Result<Value, String> {
    let target = opt_text(input, "taskId").unwrap_or("");
    let request_id = opt_text(input, "requestMessageId").unwrap_or("");
    let assigned = string_list(input, "assignedIds");
    let mut out = Vec::new();
    if let Some(tasks) = input.get("tasks").and_then(Value::as_array) {
        for task in tasks {
            let Some(mut entry) = task.as_object().cloned() else {
                continue;
            };
            let id = entry.get("id").and_then(Value::as_str).unwrap_or("");
            let own = id == target;
            let sibling = entry.get("requestMessageId").and_then(Value::as_str) == Some(request_id)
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
    Ok(Value::Array(out))
}

fn op_dispatch_order(input: &Map<String, Value>) -> Result<Value, String> {
    let items = input
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let item_flag = |entry: &Value, key: &str| entry.get(key) == Some(&Value::Bool(true));
    let any_running_answer = items
        .iter()
        .any(|item| item_flag(item, "running") && item_flag(item, "answersPerson"));
    let mut order: Vec<Value> = Vec::with_capacity(items.len());
    if any_running_answer {
        for index in 0..items.len() {
            order.push(Value::from(index as i64));
        }
    } else {
        for wanted in [true, false] {
            for (index, item) in items.iter().enumerate() {
                let first = item_flag(item, "queued") && item_flag(item, "answersPerson");
                if first == wanted {
                    order.push(Value::from(index as i64));
                }
            }
        }
    }
    Ok(Value::Array(order))
}

fn op_handoff_targets(input: &Map<String, Value>) -> Result<Value, String> {
    let archived_only = flag(input, "archivedOnly");
    let archived_ids = string_list(input, "archivedIds");
    let channels = input
        .get("channels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let agent_names = input
        .get("agentNames")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let live_ids: HashSet<String> = agent_names
        .iter()
        .filter_map(|pair| {
            pair.as_array()
                .and_then(|items| items.first())
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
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
                    .filter_map(|item| match item {
                        Value::String(agent_id) => Some(agent_id.as_str()),
                        Value::Object(record) => record.get("agentId").and_then(Value::as_str),
                        _ => None,
                    })
                    .filter(|agent_id| live_ids.contains(*agent_id))
                    .map(|agent_id| json!({ "agentId": agent_id, "name": name_of(agent_id) }))
                    .collect()
            })
            .unwrap_or_default();
        let mut target = Map::new();
        target.insert(
            "id".to_string(),
            entry.get("id").cloned().unwrap_or(Value::Null),
        );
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
    Ok(Value::Array(out))
}

fn op_tool_route(input: &Map<String, Value>) -> Result<Value, String> {
    let tool = opt_text(input, "tool").unwrap_or("");
    let is_history_or_result = tool == "channel_history" || tool == "channel_result";
    let late_check = !is_history_or_result && flag(input, "providerTurnHas");
    let branch = if !flag(input, "argsRecord") {
        "failArgs"
    } else if tool == "channel_cancel" {
        "cancel"
    } else if flag(input, "isManage") {
        "manage"
    } else if tool == "channel_history" {
        "history"
    } else if tool == "channel_result" {
        "result"
    } else {
        "normal"
    };
    Ok(json!({
        "lateCheck": late_check,
        "useResultTask": is_history_or_result,
        "branch": branch,
    }))
}

fn op_reply_turn_refusal(input: &Map<String, Value>) -> Result<Value, String> {
    let is_reply = flag(input, "isReply");
    let tool = opt_text(input, "tool").unwrap_or("");
    let refused = is_reply
        && matches!(
            tool,
            "channel_reply"
                | "channel_assign"
                | "channel_transfer"
                | "channel_remember"
                | "channel_forget_memory"
        );
    if refused {
        Ok(Value::String(
            "This turn only answers a member reply. Write your answer as your message; it goes back to that member. Do not mention this refusal."
                .to_string(),
        ))
    } else {
        Ok(Value::Null)
    }
}

fn op_history_offset(input: &Map<String, Value>) -> Result<Value, String> {
    let value = match input.get("value") {
        Some(Value::Number(number)) => number
            .as_i64()
            .filter(|value| *value >= 0 && *value <= 9_007_199_254_740_991)
            .map_or(0, |value| value),
        _ => 0,
    };
    Ok(Value::from(value))
}

fn op_before_sequence(input: &Map<String, Value>) -> Result<Value, String> {
    let value = input.get("value");
    if let Some(Value::Number(number)) = value {
        let Some(parsed) = number.as_i64() else {
            return Ok(Value::Null);
        };
        if parsed >= 0 && parsed <= 9_007_199_254_740_991 {
            return Ok(Value::from(parsed));
        }
    }
    Ok(Value::Null)
}

fn op_forget_memory_args(input: &Map<String, Value>) -> Result<Value, String> {
    let given_id = match input.get("memoryId") {
        Some(Value::String(text)) => js_trim(text).to_string(),
        _ => String::new(),
    };
    let text_raw = input.get("text").and_then(Value::as_str);
    let mut fields = Map::new();
    set_field(&mut fields, "givenId", Value::String(given_id.clone()));
    set_field(
        &mut fields,
        "textRaw",
        text_raw.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    let parsed = capture_flow("channelForgetParseAll", &fields)?;
    let memory_id = parsed
        .get("memoryId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| given_id.clone());
    let text = parsed
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| given_id.clone());
    Ok(json!({ "memoryId": memory_id, "text": text }))
}

fn op_remember_validation(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = capture_flow("channelRememberValidationAll", input)?;
    let action = raw
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("failMissing");
    let text_length = raw.get("textLength").cloned().unwrap_or(Value::Null);
    Ok(json!({ "action": action, "textLength": text_length }))
}

fn op_result_unanswered_reason(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let task = input.get("task").ok_or_else(invalid)?;
    let assignment = input.get("assignment").ok_or_else(invalid)?;
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let dependencies = strings_of(task, "dependencies");
    let awaited = strings_of(assignment, "awaitedTaskIds");
    let unanswered = tasks.iter().find(|item| {
        let id = value_text(item, "id");
        dependencies.iter().any(|known| known == &id)
            && item.get("state").and_then(Value::as_str) != Some("cancelled")
            && (!settled_task(item) || !awaited.iter().any(|known| known == &id))
    });
    let Some(item) = unanswered else {
        return Ok(json!({ "found": false, "reason": Value::Null }));
    };
    let owner = item
        .get("ownerAgentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let name = agents
        .iter()
        .find(|agent| agent.get("id").and_then(Value::as_str) == Some(owner.as_str()))
        .and_then(|agent| agent.get("name").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or(owner);
    let is_settled = settled_task(item);
    let is_reply = is_reply_task(item);
    let mut reason_fields = Map::new();
    set_field(&mut reason_fields, "found", Value::Bool(true));
    set_field(&mut reason_fields, "settled", Value::Bool(is_settled));
    set_field(&mut reason_fields, "isReply", Value::Bool(is_reply));
    let reason_kind = capture_flow("channelUnansweredReasonAll", &reason_fields)?;
    let kind = reason_kind
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("resultPending");
    let text = service_flow(
        "resultToolText",
        json!({
            "kind": "reason",
            "reasonKind": kind,
            "settled": is_settled,
            "isReply": is_reply,
            "name": name,
        }),
    )?;
    let reason = text.get("text").and_then(Value::as_str).unwrap_or("");
    Ok(json!({ "found": true, "reason": reason }))
}

fn op_parent_assignment_pick(input: &Map<String, Value>) -> Result<Value, String> {
    let parent = input.get("parent").ok_or_else(invalid)?;
    let assignments = array_field(input, "assignments")?;
    let parent_id = value_text(parent, "id");
    let parent_running = parent.get("state").and_then(Value::as_str) == Some("running");
    let parent_revision = parent.get("revision").cloned().unwrap_or(Value::Null);
    let mut selected: Option<Value> = None;
    for item in assignments {
        if value_text(item, "taskId") != parent_id {
            continue;
        }
        let matches = if parent_running {
            active_assignment(item)
        } else {
            item.get("taskRevision").cloned().unwrap_or(Value::Null) == parent_revision
        };
        if matches {
            selected = Some(item.clone());
        }
    }
    Ok(selected.unwrap_or(Value::Null))
}

fn op_root_replied(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let root_id = text_field(input, "rootId")?;
    let first_source = opt_text(input, "firstSourceMessageId");
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let Some(first_source) = first_source else {
        return Ok(Value::Bool(false));
    };
    let root_ids: HashSet<String> = tasks
        .iter()
        .filter(|task| task.get("rootTaskId").and_then(Value::as_str) == Some(root_id))
        .map(|task| value_text(task, "id"))
        .collect();
    let replied = messages.iter().any(|message| {
        let reply_to = message
            .get("message")
            .and_then(Value::as_object)
            .and_then(|inner| inner.get("replyToMessageId"))
            .and_then(Value::as_str);
        let task_id = message.get("taskId").and_then(Value::as_str);
        reply_to == Some(first_source) && task_id.is_some_and(|id| root_ids.contains(id))
    });
    Ok(Value::Bool(replied))
}

fn op_send_running_request(input: &Map<String, Value>) -> Result<Value, String> {
    let all_tasks = array_field(input, "allTasks")?;
    let open: Vec<&Value> = all_tasks
        .iter()
        .filter(|task| !is_terminal_task(task))
        .collect();
    let running_request =
        if open.len() == 1 && open[0].get("state").and_then(Value::as_str) == Some("running") {
            open[0]
                .get("requestMessageId")
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        };
    let running_owner = if !running_request.is_null() {
        open[0].get("ownerAgentId").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let mut seen = IndexSet::new();
    for task in all_tasks {
        let state = task.get("state").and_then(Value::as_str);
        if state == Some("paused") || state == Some("failed") {
            if let Some(first) = task
                .get("sourceMessageIds")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(Value::as_str)
            {
                seen.insert(first.to_string());
            }
        }
    }
    Ok(json!({
        "runningRequest": running_request,
        "runningOwner": running_owner,
        "sourceIds": seen.into_iter().collect::<Vec<_>>(),
    }))
}

fn op_send_address_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let running_request = opt_text(input, "runningRequest");
    let running_request_message = input
        .get("runningRequestMessage")
        .filter(|value| !value.is_null());
    let actor = input.get("actor").and_then(Value::as_object);
    let actor_id = actor
        .and_then(|record| record.get("id"))
        .and_then(Value::as_str);
    let recipients = string_list(input, "recipients");
    let channel = input
        .get("channel")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let eligible = string_list(input, "eligible");
    let own_request = running_request.is_some()
        && running_request_message
            .and_then(|message| message.get("author"))
            .and_then(Value::as_object)
            .is_some_and(|author| {
                author.get("kind").and_then(Value::as_str) == Some("member")
                    && author.get("id").and_then(Value::as_str) == actor_id
            });
    let running = if own_request {
        input.get("runningOwner").and_then(Value::as_str)
    } else {
        None
    };
    let addressed = running.is_some_and(|running| {
        if !recipients.is_empty() {
            recipients.iter().all(|agent_id| agent_id == running)
        } else {
            channel.get("leadAgentId").and_then(Value::as_str) == Some(running)
                || eligible.iter().all(|agent_id| agent_id == running)
        }
    });
    Ok(json!({
        "ownRequest": own_request,
        "running": running.map_or(Value::Null, |value| Value::String(value.to_string())),
        "addressed": addressed,
    }))
}

fn op_continued_message_updates(input: &Map<String, Value>) -> Result<Value, String> {
    let messages = array_field(input, "messages")?;
    let continued = string_list(input, "continuedIds");
    let mut out = Vec::new();
    for entry in messages {
        let author_agent = entry
            .get("author")
            .and_then(Value::as_object)
            .and_then(|author| author.get("kind"))
            .and_then(Value::as_str)
            == Some("agent");
        let task_id = entry.get("taskId").and_then(Value::as_str);
        if author_agent && task_id.is_some_and(|id| continued.iter().any(|known| known == id)) {
            let mut updated = entry.as_object().cloned().unwrap_or_default();
            updated.insert("superseded".to_string(), Value::Bool(true));
            out.push(Value::Object(updated));
        }
    }
    Ok(Value::Array(out))
}

fn op_queued_for(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let continued = input
        .get("continued")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let continued_ids: HashSet<String> = continued
        .iter()
        .map(|entry| value_text(entry, "id"))
        .collect();
    let mut seen = IndexSet::new();
    for task in tasks {
        let id = value_text(task, "id");
        let owner = task.get("ownerAgentId").and_then(Value::as_str);
        if let Some(owner) = owner
            && !owner.is_empty()
            && !continued_ids.contains(&id)
        {
            seen.insert(owner.to_string());
        }
    }
    Ok(Value::Array(seen.into_iter().map(Value::String).collect()))
}

fn op_resume_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let resumed = array_field(input, "resumed")?;
    let continued = input
        .get("continued")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for (index, item) in resumed.iter().enumerate() {
        let Some(before) = continued.get(index) else {
            continue;
        };
        let state = before.get("state").and_then(Value::as_str).unwrap_or("");
        let stopped = state == "paused" || state == "failed";
        out.push(json!({ "item": item, "stopped": stopped }));
    }
    Ok(Value::Array(out))
}

fn op_work_blocked(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    let tasks = array_field(input, "tasks")?;
    let owner = text_field(input, "owner")?;
    let root_id = task.get("rootTaskId").and_then(Value::as_str);
    let root_state = root_id
        .and_then(|id| tasks.iter().find(|item| value_text(item, "id") == id))
        .and_then(|item| item.get("state"))
        .cloned()
        .unwrap_or(Value::Null);
    let dependencies: Vec<Value> = strings_of(task, "dependencies")
        .into_iter()
        .map(|id| {
            let dependency = tasks.iter().find(|item| value_text(item, "id") == id);
            Value::Bool(dependency.is_some_and(settled_task))
        })
        .collect();
    let assignments = input
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let fields = json!({
        "taskId": value_text(task, "id"),
        "channelId": value_text(task, "channelId"),
        "owner": owner,
        "root": root_state,
        "dependencies": dependencies,
        "assignments": assignments,
        "parallelLimit": input.get("parallelLimit").cloned().unwrap_or(Value::from(2)),
        "turnLimit": input.get("turnLimit").cloned().unwrap_or(Value::from(1)),
    });
    scheduling_flow("workBlocked", fields)
}

fn op_resource_holds(input: &Map<String, Value>) -> Result<Value, String> {
    let queue_ids = string_list(input, "queueIds");
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut queue = Vec::new();
    for id in queue_ids {
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id.clone()));
        if let Some(waiter) = tasks.iter().find(|task| value_text(task, "id") == id) {
            if let Some(state) = waiter.get("state") {
                entry.insert("state".to_string(), state.clone());
            }
            if let Some(resources) = waiter.get("resources") {
                entry.insert("resources".to_string(), resources.clone());
            }
        }
        queue.push(Value::Object(entry));
    }
    let fields = json!({
        "taskId": text_field(input, "taskId")?,
        "resources": input.get("resources").cloned().unwrap_or(Value::Array(Vec::new())),
        "assignments": input.get("assignments").cloned().unwrap_or(Value::Array(Vec::new())),
        "queue": queue,
        "page": flag(input, "page"),
        "sep": opt_text(input, "sep").unwrap_or("/"),
    });
    scheduling_flow("resourceHolds", fields)
}

fn op_recover_assignment_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let assignment_value = input.get("assignment").ok_or_else(invalid)?;
    let mut assignment = assignment_value.as_object().cloned().ok_or_else(invalid)?;
    let context = input.get("context").filter(|value| !value.is_null());
    let task = input.get("task").filter(|value| !value.is_null());
    let archived = flag(input, "archived");
    let has_delivery = assignment
        .get("deliveryId")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    let mut delivery_updated = false;
    if let Some(context) = context
        && !has_delivery
    {
        if let Some(delivery_id) = context
            .get("delivery")
            .and_then(Value::as_object)
            .and_then(|delivery| delivery.get("id"))
        {
            assignment.insert("deliveryId".to_string(), delivery_id.clone());
            delivery_updated = true;
        }
    }
    let status = context
        .and_then(|value| value.get("delivery"))
        .and_then(Value::as_object)
        .and_then(|delivery| delivery.get("status"))
        .and_then(Value::as_str);
    let action = if status == Some("starting") || status == Some("running") {
        "continue"
    } else if status == Some("queued")
        && task
            .and_then(|value| value.get("state"))
            .and_then(Value::as_str)
            == Some("queued")
        && task
            .and_then(|value| value.get("revision"))
            .cloned()
            .unwrap_or(Value::Null)
            == assignment
                .get("taskRevision")
                .cloned()
                .unwrap_or(Value::Null)
        && !archived
    {
        "continue"
    } else if status == Some("queued") {
        "cancel"
    } else {
        "settle"
    };
    Ok(json!({
        "action": action,
        "assignment": Value::Object(assignment),
        "deliveryUpdated": delivery_updated,
    }))
}

fn op_stopped_paused_tasks(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let stopped_text = text_field(input, "stoppedText")?;
    let mut out = Vec::new();
    for task in tasks {
        if task.get("state").and_then(Value::as_str) == Some("paused")
            && !js_truthy(task.get("error"))
        {
            let mut updated = task.as_object().cloned().unwrap_or_default();
            updated.insert("error".to_string(), Value::String(stopped_text.to_string()));
            out.push(Value::Object(updated));
        }
    }
    Ok(Value::Array(out))
}

fn op_superseded_tasks(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let assignments = array_field(input, "assignments")?;
    let active: Vec<&Value> = assignments
        .iter()
        .filter(|assignment| active_assignment(assignment))
        .collect();
    let out: Vec<Value> = tasks
        .iter()
        .filter(|task| {
            let task_id_text = value_text(task, "id");
            let revision = task.get("revision").cloned().unwrap_or(Value::Null);
            active.iter().any(|assignment| {
                value_text(assignment, "taskId") == task_id_text
                    && assignment
                        .get("taskRevision")
                        .cloned()
                        .unwrap_or(Value::Null)
                        != revision
                    && assignment
                        .get("pendingRevision")
                        .cloned()
                        .unwrap_or(Value::Null)
                        != revision
            })
        })
        .cloned()
        .collect();
    Ok(Value::Array(out))
}

fn op_cancelled_task_updates(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let mut out = Vec::new();
    for task in tasks {
        let mut updated = task.as_object().cloned().unwrap_or_default();
        let revision = updated.get("revision").and_then(Value::as_i64).unwrap_or(0) + 1;
        updated.insert("state".to_string(), Value::String("cancelled".to_string()));
        updated.insert("error".to_string(), Value::Null);
        updated.insert("revision".to_string(), Value::from(revision));
        out.push(Value::Object(updated));
    }
    Ok(Value::Array(out))
}

fn op_running_task_kind(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = if !flag(input, "assignmentActive") || flag(input, "archived") {
        "assignmentInactive"
    } else if !flag(input, "taskFound")
        || input.get("taskRevision").and_then(Value::as_i64)
            != input.get("assignmentRevision").and_then(Value::as_i64)
        || opt_text(input, "taskState") != Some("running")
    {
        "taskChanged"
    } else {
        "ok"
    };
    Ok(Value::String(kind.to_string()))
}

fn op_result_task_kind(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = if !flag(input, "assignmentCompleted") || flag(input, "archived") {
        "assignmentInactive"
    } else if !flag(input, "taskFound")
        || input.get("taskRevision").and_then(Value::as_i64)
            != input.get("assignmentRevision").and_then(Value::as_i64)
        || opt_text(input, "taskState") != Some("completed")
    {
        "taskChanged"
    } else {
        "ok"
    };
    Ok(Value::String(kind.to_string()))
}

fn op_local_request_holds(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "personPresent") || flag(input, "isRemotePerson") {
        return Ok(Value::Bool(false));
    }
    if !flag(input, "rootFound") {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(
        flag(input, "requestFound") && flag(input, "holdsToken"),
    ))
}

fn op_late_assignment(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "archived") {
        return Ok(Value::Bool(false));
    }
    if opt_text(input, "assignmentState") != Some("completed") {
        return Ok(Value::Bool(false));
    }
    let task_state = opt_text(input, "taskState");
    let task_revision = input.get("taskRevision").and_then(Value::as_i64);
    let assignment_revision = input.get("assignmentRevision").and_then(Value::as_i64);
    Ok(Value::Bool(
        task_state == Some("completed") && task_revision == assignment_revision,
    ))
}

fn op_capture_after_restart(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "hasActiveOwn") {
        return Ok(json!({ "action": "capture-all" }));
    }
    match opt_text(input, "latestTurnId") {
        Some(turn_id) if !turn_id.is_empty() => {
            Ok(json!({ "action": "capture-turn", "turnId": turn_id }))
        }
        _ => Ok(json!({ "action": "none" })),
    }
}

fn filtered_snapshot_messages<'a>(
    snapshot: &'a Value,
    turn_id: Option<&str>,
) -> Result<Vec<&'a Value>, String> {
    let messages = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    Ok(messages
        .iter()
        .filter(|message| match turn_id {
            Some(turn_id) => message.get("turnId").and_then(Value::as_str) == Some(turn_id),
            None => true,
        })
        .collect())
}

fn op_capture_prepare(input: &Map<String, Value>) -> Result<Value, String> {
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let turn_id = opt_text(input, "turnId");
    let provider = opt_text(input, "provider");
    let messages = filtered_snapshot_messages(snapshot, turn_id)?;
    let mut filtered = Vec::with_capacity(messages.len());
    let mut note_eligible = Vec::with_capacity(messages.len());
    let mut turn_ids = IndexSet::new();
    for message in messages {
        filtered.push(message.clone());
        let has_turn = message.get("turnId").is_some();
        let author_assistant = message.get("author").and_then(Value::as_str) == Some("assistant");
        let item_commentary = message.get("itemType").and_then(Value::as_str) == Some("commentary");
        let id = message.get("id").and_then(Value::as_str).unwrap_or("");
        note_eligible.push(Value::Bool(
            has_turn && author_assistant && item_commentary && is_narration_id(id, provider),
        ));
        if let Some(turn) = message.get("turnId").and_then(Value::as_str) {
            turn_ids.insert(turn.to_string());
        }
    }
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut tasks_by_id: HashMap<String, Value> = HashMap::new();
    for task in &tasks {
        if let Some(id) = task.get("id").and_then(Value::as_str) {
            tasks_by_id.insert(id.to_string(), task.clone());
        }
    }
    let assignments = input
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut quiet_request_ids = IndexSet::new();
    for assignment in &assignments {
        let Some(task) = tasks_by_id.get(&value_text(assignment, "taskId")) else {
            continue;
        };
        let Some(root_id) = task.get("rootTaskId").and_then(Value::as_str) else {
            continue;
        };
        let Some(root) = tasks_by_id.get(root_id) else {
            continue;
        };
        if let Some(request_id) = root.get("requestMessageId").and_then(Value::as_str) {
            quiet_request_ids.insert(request_id.to_string());
        }
    }
    Ok(json!({
        "messages": filtered,
        "noteEligible": note_eligible,
        "turnIds": turn_ids.into_iter().collect::<Vec<_>>(),
        "quietRequestIds": quiet_request_ids.into_iter().collect::<Vec<_>>(),
    }))
}

fn op_capture_lookup_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let turn_id = opt_text(input, "turnId");
    let messages = filtered_snapshot_messages(snapshot, turn_id)?;
    let late_turns = input.get("lateTurns").and_then(Value::as_object);
    let mut ids = IndexSet::new();
    for message in &messages {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            ids.insert(id.to_string());
            ids.insert(format!("{id}:result"));
        }
    }
    let mut all_assignments = input
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(extra) = input.get("extraAssignments").and_then(Value::as_array) {
        all_assignments.extend(extra.iter().cloned());
    }
    for assignment in &all_assignments {
        let result_id = channel_result_id_for(assignment);
        ids.insert(result_id.clone());
        for turn in late_turns.into_iter().flat_map(Map::keys) {
            ids.insert(format!("{result_id}-late-{turn}"));
        }
    }
    if let Some(tasks) = input.get("tasks").and_then(Value::as_array) {
        for task in tasks {
            if let Some(request_id) = task.get("requestMessageId").and_then(Value::as_str) {
                ids.insert(request_id.to_string());
            }
        }
    }
    Ok(Value::Array(ids.into_iter().map(Value::String).collect()))
}

fn op_capture_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let channel_id = text_field(input, "channelId")?;
    let name = opt_text(input, "name").unwrap_or("");
    let assignments = input
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let extra_assignments = input
        .get("extraAssignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let existing_messages = input
        .get("existingMessages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let note_eligible: Vec<bool> = input
        .get("noteEligible")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_bool() == Some(true))
                .collect()
        })
        .unwrap_or_default();
    let notes: Vec<Value> = input
        .get("notes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let quiet_turns: Vec<bool> = input
        .get("quietTurns")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_bool() == Some(true))
                .collect()
        })
        .unwrap_or_default();
    let quiet_requests = input
        .get("quietRequests")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let late_turns = input
        .get("lateTurns")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let provider_turns = input
        .get("providerTurns")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let provisional = flag(input, "provisionalAnswers");
    let archived = flag(input, "archived");
    let turn_id = opt_text(input, "turnId");
    let snapshot_agent_id = snapshot.get("agentId").cloned().unwrap_or(Value::Null);
    let snapshot_active_turn = snapshot.get("activeTurnId").cloned().unwrap_or(Value::Null);
    let snapshot_agent_text = snapshot.get("agentId").and_then(Value::as_str);

    let mut tasks_by_id: HashMap<String, Value> = HashMap::new();
    for task in &tasks {
        if let Some(id) = task.get("id").and_then(Value::as_str) {
            tasks_by_id.insert(id.to_string(), task.clone());
        }
    }
    let mut messages_by_id: HashMap<String, Value> = HashMap::new();
    for message in &existing_messages {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            messages_by_id.insert(id.to_string(), message.clone());
        }
    }
    let existing = |id: &str| -> Option<&Value> { messages_by_id.get(id) };
    let task_of = |id: &str| -> Option<&Value> { tasks_by_id.get(id) };
    let active = assignments
        .iter()
        .find(|assignment| {
            assignment.get("agentId").and_then(Value::as_str) == snapshot_agent_text
                && active_assignment(assignment)
        })
        .cloned();
    let shown_routine_run = |assignment: &Value| -> bool {
        let task = task_of(&value_text(assignment, "taskId"));
        let root_id = task
            .and_then(|item| item.get("rootTaskId"))
            .and_then(Value::as_str);
        let request_id = root_id
            .and_then(|id| tasks_by_id.get(id))
            .and_then(|root| root.get("requestMessageId"))
            .and_then(Value::as_str);
        let Some(request_id) = request_id else {
            return false;
        };
        let request = existing(request_id);
        let author_kind = request
            .and_then(|item| item.get("author"))
            .and_then(Value::as_object)
            .and_then(|author| author.get("kind"))
            .and_then(Value::as_str);
        let author_id = request
            .and_then(|item| item.get("author"))
            .and_then(Value::as_object)
            .and_then(|author| author.get("id"))
            .and_then(Value::as_str);
        let quiet = quiet_requests.get(request_id).and_then(Value::as_bool) == Some(true);
        author_kind == Some("member")
            && author_id.is_some_and(|id| id.starts_with("routine:"))
            && !quiet
    };

    let mut out_messages: Vec<Value> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let message_id = message.get("id").and_then(Value::as_str).unwrap_or("");
        let candidate = channel_candidate_message(message);
        let message_turn = message.get("turnId");
        let late = message_turn
            .and_then(Value::as_str)
            .and_then(|turn| late_turns.get(turn))
            .and_then(Value::as_str)
            .and_then(|id| find_assignment_by_id(&assignments, &extra_assignments, id))
            .cloned();
        let owner_by_turn = assignments
            .iter()
            .find(|assignment| opt_same(assignment.get("turnId"), message_turn))
            .cloned();
        let note_is_defined = note_eligible.get(index).copied().unwrap_or(false);
        let note_value = if note_is_defined {
            notes.get(index).cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let note_string = if note_is_defined {
            notes.get(index).and_then(Value::as_str)
        } else {
            None
        };
        let result_note_id = format!("{message_id}:result");
        let existing_message = existing(message_id).cloned();
        let existing_result_note = existing(&result_note_id).cloned();
        let entry_id_for_original = if note_is_defined
            && existing_message.is_none()
            && (note_string == Some("result") || existing_result_note.is_some())
        {
            result_note_id.clone()
        } else {
            message_id.to_string()
        };
        let original = existing(&entry_id_for_original).cloned();
        let text = message.get("text").and_then(Value::as_str).unwrap_or("");
        let transformed_text = if message.get("author").and_then(Value::as_str) == Some("assistant")
        {
            without_own_name_label_text(
                text,
                name,
                original.is_none()
                    && message.get("status").and_then(Value::as_str) == Some("streaming"),
            )
        } else {
            text.to_string()
        };
        let mut candidate_assignments: Vec<Value> = Vec::new();
        let mut seen_assignments = HashSet::new();
        for candidate_assignment in [owner_by_turn.clone(), late.clone(), active.clone()]
            .into_iter()
            .flatten()
        {
            let id = value_text(&candidate_assignment, "id");
            if seen_assignments.insert(id) {
                candidate_assignments.push(candidate_assignment);
            }
        }
        let mut tasks_by_assignment = Map::new();
        let mut results_by_assignment = Map::new();
        let mut result_is_end_by_assignment = Map::new();
        let mut end_replies_by_assignment = Map::new();
        let mut shown_by_assignment = Map::new();
        let mut reply_task_by_assignment = Map::new();
        let mut active_flags_by_assignment = Map::new();
        for candidate_assignment in &candidate_assignments {
            let assignment_id = value_text(candidate_assignment, "id");
            let task = task_of(&value_text(candidate_assignment, "taskId")).cloned();
            tasks_by_assignment.insert(assignment_id.clone(), task.clone().unwrap_or(Value::Null));
            let first_result = existing(&channel_result_id_for(candidate_assignment)).cloned();
            let first_turn = first_result
                .as_ref()
                .and_then(|item| item.get("message"))
                .and_then(Value::as_object)
                .and_then(|inner| inner.get("turnId"));
            let result = if late.is_some()
                && message_turn.is_some()
                && !opt_same(first_turn, message_turn)
            {
                match message_turn.and_then(Value::as_str) {
                    Some(turn) => existing(&late_result_id_for(candidate_assignment, turn))
                        .cloned()
                        .or(first_result.clone()),
                    None => first_result.clone(),
                }
            } else {
                first_result.clone()
            };
            let result_turn = result
                .as_ref()
                .and_then(|item| item.get("message"))
                .and_then(Value::as_object)
                .and_then(|inner| inner.get("turnId"));
            let result_is_end = opt_same(result_turn, message_turn);
            results_by_assignment
                .insert(assignment_id.clone(), result.clone().unwrap_or(Value::Null));
            result_is_end_by_assignment.insert(assignment_id.clone(), Value::Bool(result_is_end));
            let mut end_reply = Value::Null;
            if let Some(task) = &task {
                for dependency in strings_of(task, "dependencies") {
                    let Some(child) = task_of(&dependency) else {
                        continue;
                    };
                    if !is_reply_task(child) {
                        continue;
                    }
                    let request_id = child
                        .get("requestMessageId")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let reply = existing(request_id).cloned().unwrap_or(Value::Null);
                    let reply_turn = if reply.is_object() {
                        reply
                            .get("message")
                            .and_then(Value::as_object)
                            .and_then(|inner| inner.get("turnId"))
                    } else {
                        None
                    };
                    if opt_same(reply_turn, message_turn) {
                        end_reply = reply;
                        break;
                    }
                }
            }
            end_replies_by_assignment.insert(assignment_id.clone(), end_reply);
            shown_by_assignment.insert(
                assignment_id.clone(),
                Value::Bool(shown_routine_run(candidate_assignment)),
            );
            reply_task_by_assignment.insert(
                assignment_id.clone(),
                Value::Bool(task.as_ref().is_some_and(is_reply_task)),
            );
            active_flags_by_assignment.insert(
                assignment_id.clone(),
                Value::Bool(active_assignment(candidate_assignment)),
            );
        }
        let has_provider_turn = message_turn
            .and_then(Value::as_str)
            .is_some_and(|turn| provider_turns.get(turn).and_then(Value::as_bool) == Some(true));
        let mut context = Map::new();
        set_field(&mut context, "message", message.clone());
        set_field(
            &mut context,
            "channelId",
            Value::String(channel_id.to_string()),
        );
        set_field(&mut context, "snapshotAgentId", snapshot_agent_id.clone());
        set_field(
            &mut context,
            "snapshotActiveTurnId",
            snapshot_active_turn.clone(),
        );
        set_field(&mut context, "authorName", Value::String(name.to_string()));
        set_field(&mut context, "candidate", Value::Bool(candidate));
        set_field(&mut context, "note", note_value);
        set_field(
            &mut context,
            "existingMessage",
            existing_message.clone().unwrap_or(Value::Null),
        );
        set_field(
            &mut context,
            "existingResultNote",
            existing_result_note.clone().unwrap_or(Value::Null),
        );
        set_field(
            &mut context,
            "hasProviderTurn",
            Value::Bool(has_provider_turn),
        );
        set_field(
            &mut context,
            "ownerAssignment",
            owner_by_turn.clone().unwrap_or(Value::Null),
        );
        set_field(
            &mut context,
            "lateAssignment",
            late.clone().unwrap_or(Value::Null),
        );
        set_field(
            &mut context,
            "activeAssignment",
            active.clone().unwrap_or(Value::Null),
        );
        set_field(
            &mut context,
            "turnIdFilterSet",
            Value::Bool(turn_id.is_some()),
        );
        set_field(
            &mut context,
            "transformedText",
            Value::String(transformed_text),
        );
        set_field(
            &mut context,
            "isNoUpdateMarker",
            Value::Bool(is_no_update_marker_text(message)),
        );
        set_field(&mut context, "provisionalAnswers", Value::Bool(provisional));
        set_field(
            &mut context,
            "quietTurn",
            Value::Bool(quiet_turns.get(index).copied().unwrap_or(false)),
        );
        set_field(
            &mut context,
            "isTextAnswer",
            Value::Bool(message_text_answer(message)),
        );
        set_field(&mut context, "archived", Value::Bool(archived));
        set_field(
            &mut context,
            "routineQuietType",
            Value::String("routine_quiet_answer".to_string()),
        );
        set_field(
            &mut context,
            "resultNoteSuffix",
            Value::String(":result".to_string()),
        );
        set_field(
            &mut context,
            "tasksByAssignment",
            Value::Object(tasks_by_assignment),
        );
        set_field(
            &mut context,
            "resultsByAssignment",
            Value::Object(results_by_assignment),
        );
        set_field(
            &mut context,
            "resultIsEndByAssignment",
            Value::Object(result_is_end_by_assignment),
        );
        set_field(
            &mut context,
            "endRepliesByAssignment",
            Value::Object(end_replies_by_assignment),
        );
        set_field(
            &mut context,
            "shownByAssignment",
            Value::Object(shown_by_assignment),
        );
        set_field(
            &mut context,
            "replyTaskByAssignment",
            Value::Object(reply_task_by_assignment),
        );
        set_field(
            &mut context,
            "activeFlagsByAssignment",
            Value::Object(active_flags_by_assignment),
        );
        let raw = capture_flow("channelCaptureMessageAll", &context)?;
        let action = raw.get("action").and_then(Value::as_str);
        if action != Some("push") {
            continue;
        }
        let (Some(decided_entry), Some(decided_message)) = (
            raw.get("entryId").and_then(Value::as_str),
            raw.get("messageId").and_then(Value::as_str),
        ) else {
            continue;
        };
        let Some(value) = raw.get("value").cloned() else {
            continue;
        };
        let decided_original = if decided_entry == message_id {
            existing_message.clone()
        } else {
            existing_result_note.clone()
        };
        if decided_message != decided_entry
            && js_stringify_message(decided_original.as_ref()) == js_stringify_message(Some(&value))
        {
            continue;
        }
        let value_id = value.get("id").and_then(Value::as_str).unwrap_or("");
        let previous = existing(value_id).cloned();
        let changed = match &previous {
            None => true,
            Some(previous) => {
                js_stringify_message(Some(previous)) != js_stringify_message(Some(&value))
                    || previous.get("superseded") != value.get("superseded")
            }
        };
        if changed {
            out_messages.push(value);
        }
    }
    let capture_only = out_messages.len() == 1;
    Ok(json!({
        "messages": out_messages,
        "captureOnly": capture_only,
    }))
}

fn op_delivered_context_eligible(input: &Map<String, Value>) -> Result<Value, String> {
    let context = input.get("context").and_then(Value::as_object);
    let session_id = context
        .and_then(|record| record.get("sessionId"))
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    let through = context
        .and_then(|record| record.get("throughSequence"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    Ok(Value::Bool(
        session_id && through > 0.0 && flag(input, "accepted") && flag(input, "reportsCompactions"),
    ))
}

fn op_delivered_context_result(input: &Map<String, Value>) -> Result<Value, String> {
    let context = input.get("context").and_then(Value::as_object);
    let context_session = context
        .and_then(|record| record.get("sessionId"))
        .and_then(Value::as_str);
    let session_external = opt_text(input, "sessionExternalId");
    if context_session.is_none() || context_session != session_external {
        return Ok(Value::Null);
    }
    let delivered = input.get("delivered").and_then(Value::as_object);
    let channel_facts = delivered
        .and_then(|record| record.get("channelFacts"))
        .cloned()
        .unwrap_or(Value::Null);
    let channel_memories = delivered
        .and_then(|record| record.get("channelMemories"))
        .cloned()
        .unwrap_or(Value::Null);
    let through = context
        .and_then(|record| record.get("throughSequence"))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({
        "sessionId": context_session.unwrap_or(""),
        "throughSequence": through,
        "channelFacts": channel_facts,
        "channelMemories": channel_memories,
    }))
}

fn op_accepted_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let assignment = input.get("assignment").ok_or_else(invalid)?;
    let task = input.get("task").ok_or_else(invalid)?;
    let turn_id = text_field(input, "turnId")?;
    let session_id = text_field(input, "sessionId")?;
    let repeated = assignment.get("state").and_then(Value::as_str) == Some("running")
        && assignment.get("turnId").and_then(Value::as_str) == Some(turn_id);
    let use_cursor = flag(input, "preparedMatches");
    let cursor_through = if use_cursor {
        assignment
            .get("throughSequence")
            .cloned()
            .unwrap_or(Value::from(0))
    } else {
        Value::from(0)
    };
    let cursor_version = if use_cursor {
        assignment
            .get("summaryVersion")
            .cloned()
            .unwrap_or(Value::from(0))
    } else {
        Value::from(0)
    };
    let delta = input.get("delta").filter(|value| !value.is_null());
    let delta_matches = match delta {
        None => true,
        Some(delta) => delta.get("sessionId").and_then(Value::as_str) == Some(session_id),
    };
    let accept = !repeated && delta_matches;
    let facts = input
        .get("facts")
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| json!({ "channelFacts": Value::Null, "channelMemories": Value::Null }));
    let mut updated_assignment = assignment.as_object().cloned().ok_or_else(invalid)?;
    updated_assignment.insert("throughSequence".to_string(), cursor_through.clone());
    updated_assignment.insert("summaryVersion".to_string(), cursor_version.clone());
    updated_assignment.insert("state".to_string(), Value::String("running".to_string()));
    updated_assignment.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    let task_update = if task.get("revision").cloned().unwrap_or(Value::Null)
        == assignment
            .get("taskRevision")
            .cloned()
            .unwrap_or(Value::Null)
    {
        let mut updated_task = task.as_object().cloned().ok_or_else(invalid)?;
        updated_task.insert("state".to_string(), Value::String("running".to_string()));
        vec![Value::Object(updated_task)]
    } else {
        Vec::new()
    };
    Ok(json!({
        "repeated": repeated,
        "accept": accept,
        "cursor": { "throughSequence": cursor_through, "summaryVersion": cursor_version },
        "facts": facts,
        "assignments": [Value::Object(updated_assignment)],
        "tasks": task_update,
    }))
}

fn op_resumes_after_subtasks(input: &Map<String, Value>) -> Result<Value, String> {
    let assignment = input.get("assignment").ok_or_else(invalid)?;
    let assignments = array_field(input, "assignments")?;
    let awaited = strings_of(assignment, "awaitedTaskIds");
    if awaited.is_empty() {
        return Ok(Value::Bool(false));
    }
    let assignment_id = value_text(assignment, "id");
    let task_id_text = value_text(assignment, "taskId");
    let agent_id = value_text(assignment, "agentId");
    let request_id = value_text(assignment, "requestMessageId");
    let revision = assignment
        .get("taskRevision")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let matches = assignments.iter().any(|item| {
        let item_awaited = strings_of(item, "awaitedTaskIds");
        value_text(item, "id") != assignment_id
            && value_text(item, "taskId") == task_id_text
            && value_text(item, "agentId") == agent_id
            && value_text(item, "requestMessageId") == request_id
            && item
                .get("taskRevision")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                < revision
            && awaited
                .iter()
                .any(|id| !item_awaited.iter().any(|known| known == id))
    });
    Ok(Value::Bool(matches))
}

fn op_prepare_ok(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").filter(|value| !value.is_null());
    let archived = flag(input, "archived");
    let revision = input
        .get("assignmentTaskRevision")
        .cloned()
        .unwrap_or(Value::Null);
    let ok = task.is_some_and(|task| {
        !archived
            && task.get("revision").cloned().unwrap_or(Value::Null) == revision
            && task.get("state").and_then(Value::as_str) == Some("queued")
    });
    Ok(Value::Bool(ok))
}

fn op_mark_read_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let requested = input
        .get("requestedSequence")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let stored = input
        .get("storedSequence")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let through = requested.min(stored);
    let skip = input
        .get("currentThrough")
        .and_then(Value::as_f64)
        .is_some_and(|current| through <= current);
    let through_value = if through.fract() == 0.0 && through >= 0.0 && through <= i64::MAX as f64 {
        Value::from(through as i64)
    } else {
        serde_json::Number::from_f64(through)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    };
    Ok(json!({ "throughSequence": through_value, "skip": skip }))
}

fn op_accept_context_skip(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(current) = input.get("current").filter(|value| !value.is_null()) else {
        return Ok(Value::Bool(false));
    };
    let session_id = text_field(input, "sessionId")?;
    let through = input
        .get("throughSequence")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let version = input
        .get("summaryVersion")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let same = current.get("session_id").and_then(Value::as_str) == Some(session_id)
        && current.get("through_sequence").and_then(Value::as_f64) == Some(through)
        && current.get("summary_version").and_then(Value::as_f64) == Some(version);
    Ok(Value::Bool(same))
}

fn op_context_reset_marker(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let channel_id = text_field(input, "channelId")?;
    let person = input
        .get("person")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let person_id = person.get("id").and_then(Value::as_str).unwrap_or("");
    let person_name = person.get("name").and_then(Value::as_str).unwrap_or("");
    let text = text_field(input, "text")?;
    let created_at = text_field(input, "createdAt")?;
    let mut inner = Map::new();
    inner.insert("id".to_string(), Value::String(id.to_string()));
    inner.insert("text".to_string(), Value::String(text.to_string()));
    inner.insert("author".to_string(), Value::String("system".to_string()));
    inner.insert("source".to_string(), Value::String("system".to_string()));
    inner.insert(
        "createdAt".to_string(),
        Value::String(created_at.to_string()),
    );
    inner.insert("status".to_string(), Value::String("completed".to_string()));
    inner.insert(
        "itemType".to_string(),
        Value::String("context-reset".to_string()),
    );
    Ok(json!({
        "id": id,
        "channelId": channel_id,
        "taskId": Value::Null,
        "author": { "kind": "member", "id": person_id, "name": person_name },
        "sequence": 0,
        "superseded": false,
        "message": inner,
    }))
}

fn op_delete_message_access(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").ok_or_else(invalid)?;
    let access = input
        .get("access")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let delete_any = access.get("deleteAny").and_then(Value::as_bool) == Some(true);
    let member_id = access.get("memberId").and_then(Value::as_str);
    let author = message.get("author").and_then(Value::as_object);
    let own = author
        .and_then(|record| record.get("kind"))
        .and_then(Value::as_str)
        == Some("member")
        && author
            .and_then(|record| record.get("id"))
            .and_then(Value::as_str)
            == member_id;
    Ok(Value::Bool(!delete_any && !own))
}

fn op_delete_message_busy(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").ok_or_else(invalid)?;
    let tasks = array_field(input, "tasks")?;
    let status = message
        .get("message")
        .and_then(Value::as_object)
        .and_then(|inner| inner.get("status"))
        .and_then(Value::as_str);
    if status == Some("streaming") {
        return Ok(Value::Bool(true));
    }
    let message_id = value_text(message, "id");
    let task_id = message.get("taskId").and_then(Value::as_str);
    let busy = tasks.iter().any(|task| {
        if is_terminal_task(task) {
            return false;
        }
        let same_task = task_id.is_some_and(|id| value_text(task, "id") == id);
        let request_match = value_text(task, "requestMessageId") == message_id;
        let source_match = strings_of(task, "sourceMessageIds")
            .iter()
            .any(|id| id == &message_id);
        same_task || request_match || source_match
    });
    Ok(Value::Bool(busy))
}

fn op_save_validation_error_key(input: &Map<String, Value>) -> Result<Value, String> {
    let error = text_field(input, "error")?;
    let key = if error == "notFound" {
        "error.backend.channelNotFound"
    } else if error == "instructionsTooLong" {
        "error.backend.channelInstructionsTooLong"
    } else {
        "error.backend.channelMemberUnavailable"
    };
    Ok(Value::String(key.to_string()))
}

static CHAT_TAG_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"@\[([^\]\r\n]+)\]\((agent|skill|mcp|quote|tab|thread)(\+uri)?:([^)\r\n]+)\)")
        .expect("chat tag pattern")
});

struct ChatTag {
    kind: String,
    id: String,
    byte_start: usize,
    byte_end: usize,
}

fn decode_uri_component(value: &str, encoded: bool) -> String {
    if !encoded {
        return value.to_string();
    }
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return value.to_string();
            }
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            let (Some(high), Some(low)) = (high, low) else {
                return value.to_string();
            };
            out.push(((high << 4) | low) as u8);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_string())
}

fn chat_tag_references(value: &str) -> Vec<ChatTag> {
    let mut tags = Vec::new();
    for captures in CHAT_TAG_PATTERN.captures_iter(value) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        let encoded = captures.get(3).is_some();
        let name = captures
            .get(1)
            .map(|item| decode_uri_component(item.as_str(), encoded))
            .unwrap_or_default();
        let _ = name;
        let kind = captures.get(2).map(|item| item.as_str()).unwrap_or("agent");
        let kind = if matches!(kind, "skill" | "mcp" | "quote" | "tab" | "thread") {
            kind
        } else {
            "agent"
        };
        let id = captures
            .get(4)
            .map(|item| decode_uri_component(item.as_str(), encoded))
            .unwrap_or_default();
        tags.push(ChatTag {
            kind: kind.to_string(),
            id,
            byte_start: whole.start(),
            byte_end: whole.end(),
        });
    }
    tags
}

fn is_word_boundary_next(text: &str, index: usize) -> bool {
    text[index..]
        .chars()
        .next()
        .is_none_or(|ch| !(ch.is_ascii_alphanumeric() || ch == '_'))
}

fn match_address_separators(text: &str) -> (usize, bool) {
    let mut index = 0usize;
    let mut everyone = false;
    loop {
        let rest = &text[index..];
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if is_js_whitespace(ch) || ch == ',' || ch == '&' {
            index += ch.len_utf8();
            continue;
        }
        let lower = rest.to_lowercase();
        if lower.starts_with("and") && is_word_boundary_next(rest, 3) {
            index += 3;
            continue;
        }
        if lower.starts_with("@everyone") {
            let after = &rest[9..];
            let blocked = after.chars().next().is_some_and(|ch| {
                ch.is_alphanumeric() || matches!(ch, '_' | '\'' | '\u{2019}' | '-')
            });
            if !blocked {
                everyone = true;
                index += 9;
                continue;
            }
        }
        break;
    }
    (index, everyone)
}

fn leading_address(value: &str) -> (Vec<String>, bool, usize) {
    let tags = chat_tag_references(value);
    let mut mentions = Vec::new();
    let mut everyone = false;
    let mut end = 0usize;
    let mut index = 0usize;
    loop {
        let reference = tags.get(index);
        index += 1;
        let reference_start = reference.map_or(value.len(), |tag| tag.byte_start);
        let gap = if reference_start >= end {
            &value[end..reference_start]
        } else {
            ""
        };
        let (consumed, gap_everyone) = match_address_separators(gap);
        everyone = everyone || gap_everyone;
        let Some(tag) = reference else {
            break;
        };
        if (tag.kind != "agent" && tag.kind != "quote") || consumed != gap.len() {
            break;
        }
        if tag.kind == "agent" {
            mentions.push(tag.id.clone());
        }
        end = tag.byte_end;
    }
    (mentions, everyone, end)
}

fn flow_typed_address(eligible: &[String], text: &str, agents: &[Value]) -> Vec<String> {
    let outcome = flow_call(
        "typedAddress",
        json!({
            "eligible": eligible,
            "text": text,
            "agents": agents,
        }),
    );
    match outcome {
        Ok(Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn op_routing_named(input: &Map<String, Value>) -> Result<Value, String> {
    let instruction = text_field(input, "instruction")?;
    let eligible = string_list(input, "eligible");
    let idle = flag(input, "decisionIdle");
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tags = chat_tag_references(instruction);
    let mut seen = IndexSet::new();
    for tag in &tags {
        if tag.kind == "agent" && eligible.iter().any(|id| id == &tag.id) {
            seen.insert(tag.id.clone());
        }
    }
    if idle {
        let bytes = instruction.as_bytes();
        for index in 0..bytes.len() {
            if bytes[index] != b'@' {
                continue;
            }
            let boundary_ok = if index == 0 {
                true
            } else {
                match instruction[..index].chars().next_back() {
                    Some(ch) => is_js_whitespace(ch) || ch == '(',
                    None => true,
                }
            };
            if !boundary_ok {
                continue;
            }
            if tags
                .iter()
                .any(|tag| index >= tag.byte_start && index < tag.byte_end)
            {
                continue;
            }
            for id in flow_typed_address(&eligible, &instruction[index..], &agents) {
                seen.insert(id);
            }
        }
    }
    Ok(Value::Array(seen.into_iter().map(Value::String).collect()))
}

fn op_recipients(input: &Map<String, Value>) -> Result<Value, String> {
    let eligible = string_list(input, "eligible");
    let text = text_field(input, "text")?;
    let recipient_agent_id = opt_text(input, "recipientAgentId");
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let (mentions, everyone, end) = leading_address(text);
    let rest = if end <= text.len() { &text[end..] } else { "" };
    flow_call(
        "recipients",
        json!({
            "eligible": eligible,
            "mentionIds": mentions,
            "everyone": everyone,
            "restText": rest,
            "recipientAgentId": recipient_agent_id.map_or(Value::Null, |value| Value::String(value.to_string())),
            "agents": agents,
        }),
    )
}

fn op_typed_address(input: &Map<String, Value>) -> Result<Value, String> {
    let eligible = string_list(input, "eligible");
    let text = text_field(input, "text")?;
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    flow_call(
        "typedAddress",
        json!({ "eligible": eligible, "text": text, "agents": agents }),
    )
}

fn op_eligible_members(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input
        .get("channel")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let live: HashSet<String> = input
        .get("agents")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|agent| agent.get("id").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let members = channel
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| {
                    member
                        .as_object()
                        .and_then(|record| record.get("agentId"))
                        .and_then(Value::as_str)
                        .or_else(|| member.as_str())
                })
                .filter(|id| live.contains(*id))
                .map(|id| Value::String(id.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(Value::Array(members))
}

fn op_peers(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = input
        .get("tasks")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let task = input.get("task").cloned().unwrap_or(Value::Null);
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    flow_call(
        "peers",
        json!({ "tasks": tasks, "task": task, "agents": agents }),
    )
}

fn unfence_response(response: &str) -> &str {
    let mut value = js_trim(response);
    if let Some(rest) = value.strip_prefix("```") {
        let after_json = rest.strip_prefix("json").unwrap_or(rest);
        let bytes = after_json.as_bytes();
        let mut start = 0;
        while start < bytes.len() && is_js_whitespace(bytes[start] as char) {
            start += 1;
        }
        value = &after_json[start..];
    }
    if value.ends_with("```") {
        let mut end = value.len() - 3;
        let bytes = value.as_bytes();
        while end > 0 && is_js_whitespace(bytes[end - 1] as char) {
            end -= 1;
        }
        value = &value[..end];
    }
    js_trim(value)
}

fn balanced_object(value: &str) -> Option<&str> {
    let bytes = value.as_bytes();
    let start = bytes.iter().position(|byte| *byte == b'{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for index in start..bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        if byte == b'"' {
            in_string = true;
        } else if byte == b'{' {
            depth += 1;
        } else if byte == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(&value[start..=index]);
            }
        }
    }
    None
}

fn has_huge_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut run_start: Option<usize> = None;
    for (index, byte) in bytes.iter().enumerate() {
        if byte.is_ascii_digit() {
            if run_start.is_none() {
                run_start = Some(index);
            }
            if index - run_start.unwrap() >= 309 {
                return true;
            }
        } else {
            run_start = None;
            if (*byte == b'e' || *byte == b'E') && index > 0 {
                let mut cursor = index + 1;
                let negative = matches!(bytes.get(cursor), Some(b'-'));
                if matches!(bytes.get(cursor), Some(b'+') | Some(b'-')) {
                    cursor += 1;
                }
                let exp_start = cursor;
                let mut exponent: i64 = 0;
                while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                    exponent = exponent
                        .saturating_mul(10)
                        .saturating_add((bytes[cursor] - b'0') as i64);
                    cursor += 1;
                }
                if cursor > exp_start && !negative && exponent > 308 {
                    let mantissa_nonzero = text[..index]
                        .bytes()
                        .rev()
                        .take_while(|ch| ch.is_ascii_digit() || *ch == b'.')
                        .any(|ch| (b'1'..=b'9').contains(&ch));
                    if mantissa_nonzero {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn extract_json_object(response: &str) -> Result<Option<Value>, String> {
    let unfenced = unfence_response(response);
    let candidate = if unfenced.starts_with('{') {
        unfenced
    } else {
        balanced_object(unfenced).unwrap_or(unfenced)
    };
    match serde_json::from_str::<Value>(candidate) {
        Ok(Value::Object(map)) => Ok(Some(Value::Object(map))),
        Ok(_) => Ok(None),
        Err(_) => {
            if candidate.contains("\\u") || has_huge_number(candidate) {
                Err(invalid())
            } else {
                Ok(None)
            }
        }
    }
}

fn nonempty_string(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty())
}

fn valid_routing_decision(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    if record.len() != 1 {
        return None;
    }
    let (key, item) = record.iter().next()?;
    match key.as_str() {
        "agentIds" => {
            let items = item.as_array()?;
            if items.is_empty() || items.len() > 500 {
                return None;
            }
            if !items.iter().all(nonempty_string) {
                return None;
            }
            Some(value.clone())
        }
        "taskId" | "agentId" => {
            if nonempty_string(item) {
                Some(value.clone())
            } else {
                None
            }
        }
        "idle" => {
            if item == &Value::Bool(true) {
                Some(value.clone())
            } else {
                None
            }
        }
        "question" => {
            if item.is_string() {
                Some(value.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn op_routing_decision_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let timed_out = flag(input, "timedOut");
    let used_tool = flag(input, "usedTool");
    let lead_id = text_field(input, "leadId")?;
    let response = opt_text(input, "response").unwrap_or("");
    let characters = response.encode_utf16().count();
    if timed_out {
        return Ok(json!({
            "decision": { "agentId": lead_id },
            "keys": Value::Null,
            "warning": "timedOut",
            "reason": Value::Null,
            "characters": characters,
            "fields": [],
        }));
    }
    if used_tool {
        return Ok(json!({
            "decision": { "agentId": lead_id },
            "keys": Value::Null,
            "warning": "usedTool",
            "reason": Value::Null,
            "characters": characters,
            "fields": [],
        }));
    }
    let extracted = extract_json_object(response)?;
    let Some(answer) = extracted else {
        return Ok(json!({
            "decision": { "agentId": lead_id },
            "keys": Value::Null,
            "warning": "unreadable",
            "reason": "The provider returned no JSON object.",
            "characters": characters,
            "fields": [],
        }));
    };
    let keys: Vec<String> = answer
        .as_object()
        .map(|record| record.keys().cloned().collect())
        .unwrap_or_default();
    let fields: Vec<String> = keys
        .iter()
        .take(8)
        .map(|key| key.chars().take(40).collect())
        .collect();
    if let Some(decision) = valid_routing_decision(&answer) {
        return Ok(json!({
            "decision": decision,
            "keys": keys,
            "warning": Value::Null,
            "reason": Value::Null,
            "characters": characters,
            "fields": fields,
        }));
    }
    Ok(json!({
        "decision": { "agentId": lead_id },
        "keys": keys,
        "warning": "unreadable",
        "reason": "The provider returned a JSON object of the wrong shape.",
        "characters": characters,
        "fields": fields,
    }))
}

fn op_routing_continue_target(input: &Map<String, Value>) -> Result<Value, String> {
    let decision = input.get("decision").ok_or_else(invalid)?;
    let task = input.get("task").ok_or_else(invalid)?;
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let lead_id = text_field(input, "leadId")?;
    let continued_id = decision.get("taskId").and_then(Value::as_str);
    let existing = continued_id.and_then(|id| {
        tasks.iter().find(|item| {
            value_text(item, "id") == id
                && value_text(item, "id") != value_text(task, "id")
                && !is_terminal_task(item)
        })
    });
    let owner = existing
        .and_then(|item| item.get("ownerAgentId"))
        .and_then(Value::as_str);
    if let (Some(existing), Some(owner)) = (existing, owner) {
        return Ok(json!({
            "kind": "continue",
            "existing": existing,
            "ownerAgentId": owner,
        }));
    }
    if continued_id.is_some() {
        return Ok(json!({
            "kind": "fallback",
            "decision": { "agentId": lead_id },
        }));
    }
    Ok(json!({ "kind": "decision", "decision": decision }))
}

fn op_routing_selection(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input
        .get("channel")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let task = input.get("task").ok_or_else(invalid)?;
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let member_ids: Vec<Value> = channel
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| {
                    member
                        .as_object()
                        .and_then(|record| record.get("agentId"))
                        .and_then(Value::as_str)
                })
                .map(|id| Value::String(id.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let agent_ids: Vec<Value> = agents
        .iter()
        .filter_map(|agent| agent.get("id").and_then(Value::as_str))
        .map(|id| Value::String(id.to_string()))
        .collect();
    let attachment_present = task
        .get("attachmentDraftIds")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    let fields = json!({
        "decision": input.get("decision").cloned().unwrap_or(Value::Null),
        "eligible": input.get("eligible").cloned().unwrap_or(Value::Array(Vec::new())),
        "leadId": input.get("leadId").cloned().unwrap_or(Value::Null),
        "keys": input.get("keys").cloned().unwrap_or(Value::Null),
        "named": input.get("named").cloned().unwrap_or(Value::Array(Vec::new())),
        "unnamedIdle": flag(input, "unnamedIdle"),
        "attachmentPresent": attachment_present,
        "memberIds": member_ids,
        "agentIds": agent_ids,
    });
    flow_call("routingSelection", fields)
}

fn op_routing_assign(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = input.clone();
    set_field(
        &mut fields,
        "expectedResult",
        Value::String("Complete the requested work and report the result.".to_string()),
    );
    flow_call("routingAssign", Value::Object(fields))
}

fn op_routing_paused_update(input: &Map<String, Value>) -> Result<Value, String> {
    let channel_id = text_field(input, "channelId")?;
    let task = input.get("task").ok_or_else(invalid)?;
    let detail = text_field(input, "detail")?;
    let created_at = text_field(input, "createdAt")?;
    let mut paused = task.as_object().cloned().ok_or_else(invalid)?;
    paused.insert("state".to_string(), Value::String("paused".to_string()));
    paused.insert("error".to_string(), Value::String(detail.to_string()));
    let message = op_channel_message(&{
        let mut fields = Map::new();
        set_field(
            &mut fields,
            "id",
            input.get("messageId").cloned().unwrap_or(Value::Null),
        );
        set_field(
            &mut fields,
            "channelId",
            Value::String(channel_id.to_string()),
        );
        set_field(
            &mut fields,
            "taskId",
            task.get("id").cloned().unwrap_or(Value::Null),
        );
        set_field(
            &mut fields,
            "author",
            json!({ "kind": "coordinator", "id": "coordinator", "name": "Coordinator" }),
        );
        set_field(&mut fields, "text", Value::String(detail.to_string()));
        set_field(
            &mut fields,
            "createdAt",
            Value::String(created_at.to_string()),
        );
        set_field(&mut fields, "itemType", Value::Null);
        fields
    })?;
    Ok(json!({
        "tasks": [Value::Object(paused)],
        "messages": [message],
    }))
}

fn op_assignment_delivery_flags(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    let request = input.get("request").filter(|value| !value.is_null());
    let task_id = value_text(task, "id");
    let owns_request = request
        .and_then(|message| message.get("taskId"))
        .and_then(Value::as_str)
        == Some(task_id.as_str());
    let committing = owns_request
        && task
            .get("attachmentDraftIds")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty());
    let answers_request =
        owns_request || (request.is_some() && task.get("parentTaskId").is_some_and(Value::is_null));
    Ok(json!({
        "ownsRequest": owns_request,
        "committing": committing,
        "answersRequest": answers_request,
    }))
}

fn op_reorder_queue_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let delivery_id = text_field(input, "deliveryId")?;
    let queued = string_list(input, "queuedDeliveryIds");
    let mut out = vec![Value::String(delivery_id.to_string())];
    for id in queued {
        if id != delivery_id {
            out.push(Value::String(id));
        }
    }
    Ok(Value::Array(out))
}

fn op_assignment_latest_ok(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    let latest = input.get("latest").filter(|value| !value.is_null());
    let archived = flag(input, "archived");
    let ok = !archived
        && latest.is_some_and(|latest| {
            latest.get("revision").cloned().unwrap_or(Value::Null)
                == task.get("revision").cloned().unwrap_or(Value::Null)
                && latest.get("state").and_then(Value::as_str) == Some("queued")
        });
    Ok(Value::Bool(ok))
}

fn op_save_validation(input: &Map<String, Value>) -> Result<Value, String> {
    let existing = input.get("existing").filter(|value| !value.is_null());
    let draft = input.get("draft").ok_or_else(invalid)?;
    let draft_members: Vec<Value> = draft
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| member.get("agentId").cloned())
                .collect()
        })
        .unwrap_or_default();
    let existing_members: Vec<Value> = existing
        .and_then(|channel| channel.get("members"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| member.get("agentId").cloned())
                .collect()
        })
        .unwrap_or_default();
    let known_ids: Vec<Value> = input
        .get("knownAgents")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|agent| agent.get("id").cloned())
                .collect()
        })
        .unwrap_or_default();
    let fields = json!({
        "existing": existing.cloned().unwrap_or(Value::Null),
        "update": flag(input, "update"),
        "instructions": draft.get("instructions").cloned().unwrap_or(Value::Null),
        "instructionsLimit": input.get("instructionsLimit").cloned().unwrap_or(Value::Null),
        "draftMemberIds": draft_members,
        "existingMemberIds": existing_members,
        "knownAgentIds": known_ids,
    });
    service_flow("saveValidation", fields)
}

fn op_save_tasks(input: &Map<String, Value>) -> Result<Value, String> {
    let draft = input.get("draft").ok_or_else(invalid)?;
    let draft_members: Vec<Value> = draft
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| member.get("agentId").cloned())
                .collect()
        })
        .unwrap_or_default();
    let fields = json!({
        "tasks": input.get("tasks").cloned().unwrap_or(Value::Array(Vec::new())),
        "draftMemberIds": draft_members,
        "draftLeadAgentId": draft.get("leadAgentId").cloned().unwrap_or(Value::Null),
        "existingLeadAgentId": input.get("existingLeadAgentId").cloned().unwrap_or(Value::Null),
        "existingArchived": flag(input, "existingArchived"),
        "leadRequiredText": input.get("leadRequiredText").cloned().unwrap_or(Value::Null),
        "assigneeRemovedText": input.get("assigneeRemovedText").cloned().unwrap_or(Value::Null),
    });
    service_flow("saveTasks", fields)
}

fn op_send_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let source_messages = input
        .get("sourceMessages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut source_sequences = Map::new();
    for message in source_messages {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            source_sequences.insert(
                id.to_string(),
                message.get("sequence").cloned().unwrap_or(Value::Null),
            );
        }
    }
    let fields = json!({
        "channelId": input.get("channelId").cloned().unwrap_or(Value::Null),
        "allTasks": input.get("allTasks").cloned().unwrap_or(Value::Array(Vec::new())),
        "sourceSequences": source_sequences,
        "text": input.get("text").cloned().unwrap_or(Value::Null),
        "recipients": input.get("recipients").cloned().unwrap_or(Value::Array(Vec::new())),
        "referenced": input.get("referenced").cloned().unwrap_or(Value::Null),
        "committed": flag(input, "committed"),
        "actor": input.get("actor").cloned().unwrap_or(Value::Null),
        "eligible": input.get("eligible").cloned().unwrap_or(Value::Array(Vec::new())),
        "steersWhenBusy": flag(input, "steersWhenBusy"),
        "requestMessageId": input.get("requestMessageId").cloned().unwrap_or(Value::Null),
        "expectedResult": "Complete the requested work and report the result.",
        "newTaskId": input.get("newTaskId").cloned().unwrap_or(Value::Null),
        "otherTaskIds": input.get("otherTaskIds").cloned().unwrap_or(Value::Array(Vec::new())),
        "createdAt": input.get("createdAt").cloned().unwrap_or(Value::Null),
        "replyToMessageId": input.get("replyToMessageId").cloned().unwrap_or(Value::Null),
        "attachments": input.get("attachments").cloned().unwrap_or(Value::Null),
    });
    flow_call("sendPlan", fields)
}

fn op_command_tasks_message(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = input.clone();
    set_field(
        &mut fields,
        "expectedResult",
        Value::String("Complete the requested work and report the result.".to_string()),
    );
    flow_call("commandTasksMessage", Value::Object(fields))
}

fn op_handoff_pre(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input
        .get("channel")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let member_ids: Vec<Value> = channel
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| {
                    member
                        .as_object()
                        .and_then(|record| record.get("agentId"))
                        .and_then(Value::as_str)
                })
                .map(|id| Value::String(id.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let agents: Vec<Value> = input
        .get("agents")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|agent| {
                    let id = agent.get("id").and_then(Value::as_str)?;
                    let name = agent.get("name").and_then(Value::as_str)?;
                    Some(json!({ "id": id, "name": name }))
                })
                .collect()
        })
        .unwrap_or_default();
    let fields = json!({
        "tool": input.get("tool").cloned().unwrap_or(Value::Null),
        "args": input.get("args").cloned().unwrap_or(Value::Null),
        "agentId": input.get("agentId").cloned().unwrap_or(Value::Null),
        "task": input.get("task").cloned().unwrap_or(Value::Null),
        "tasks": input.get("tasks").cloned().unwrap_or(Value::Array(Vec::new())),
        "memberIds": member_ids,
        "agents": agents,
    });
    flow_call("handoffPre", fields)
}

fn op_handoff_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let agents: Vec<Value> = input
        .get("agents")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|agent| {
                    let id = agent.get("id").and_then(Value::as_str)?;
                    let name = agent.get("name").and_then(Value::as_str)?;
                    Some(json!({ "id": id, "name": name }))
                })
                .collect()
        })
        .unwrap_or_default();
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let source_message_ids = input
        .get("sourceMessageIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let root_id = input
        .get("root")
        .and_then(|root| root.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let first_source = source_message_ids.first().and_then(Value::as_str);
    let source_messages = input
        .get("sourceMessages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let root_replied = if let (Some(first_source), false) = (first_source, root_id.is_empty()) {
        let root_ids: HashSet<String> = tasks
            .iter()
            .filter(|task| task.get("rootTaskId").and_then(Value::as_str) == Some(root_id))
            .map(|task| value_text(task, "id"))
            .collect();
        source_messages.iter().any(|message| {
            let reply_to = message
                .get("message")
                .and_then(Value::as_object)
                .and_then(|inner| inner.get("replyToMessageId"))
                .and_then(Value::as_str);
            let task_id_value = message.get("taskId").and_then(Value::as_str);
            reply_to == Some(first_source) && task_id_value.is_some_and(|id| root_ids.contains(id))
        })
    } else {
        false
    };
    let fields = json!({
        "channelId": input.get("channelId").cloned().unwrap_or(Value::Null),
        "tool": input.get("tool").cloned().unwrap_or(Value::Null),
        "agentId": input.get("agentId").cloned().unwrap_or(Value::Null),
        "task": input.get("task").cloned().unwrap_or(Value::Null),
        "tasks": Value::Array(tasks),
        "root": input.get("root").cloned().unwrap_or(Value::Null),
        "recipientAgentId": input.get("recipientAgentId").cloned().unwrap_or(Value::Null),
        "taskText": input.get("taskText").cloned().unwrap_or(Value::Null),
        "expectedResult": input.get("expectedResult").cloned().unwrap_or(Value::Null),
        "sourceMessageIds": Value::Array(source_message_ids),
        "resources": input.get("resources").cloned().unwrap_or(Value::Array(Vec::new())),
        "dependencies": input.get("dependencies").cloned().unwrap_or(Value::Array(Vec::new())),
        "rootRepliedToSource": root_replied,
        "agents": agents,
        "newTaskId": input.get("newTaskId").cloned().unwrap_or(Value::Null),
        "messageId": input.get("messageId").cloned().unwrap_or(Value::Null),
        "createdAt": input.get("createdAt").cloned().unwrap_or(Value::Null),
        "assignmentLimit": 8,
        "assignmentLimitError": "The automatic assignment limit was reached. Continue or reassign this task.",
        "languageRule": input.get("languageRule").cloned().unwrap_or(Value::Null),
    });
    flow_call("handoffPlan", fields)
}

fn op_active_assignments_key(input: &Map<String, Value>) -> Result<Value, String> {
    let assignments = input
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let parts: Vec<String> = assignments
        .iter()
        .map(|assignment| {
            format!(
                "{}:{}",
                value_text(assignment, "id"),
                value_text(assignment, "agentId")
            )
        })
        .collect();
    Ok(Value::String(parts.join(",")))
}

fn op_sync_queue_holds(input: &Map<String, Value>) -> Result<Value, String> {
    let assignments: Vec<Value> = input
        .get("assignments")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|assignment| {
                    json!([
                        assignment.get("id").cloned().unwrap_or(Value::Null),
                        assignment
                            .get("resources")
                            .cloned()
                            .unwrap_or(Value::Array(Vec::new())),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();
    let channels: Vec<Value> = input
        .get("channels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|channel| {
                    let tasks: Vec<Value> = channel
                        .get("tasks")
                        .and_then(Value::as_array)
                        .map(|tasks| {
                            tasks
                                .iter()
                                .map(|task| {
                                    json!({
                                        "state": task.get("state").cloned().unwrap_or(Value::Null),
                                        "ownerAgentId": task.get("ownerAgentId").cloned().unwrap_or(Value::Null),
                                        "resources": task.get("resources").cloned().unwrap_or(Value::Array(Vec::new())),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    json!({
                        "channelId": channel.get("channelId").cloned().unwrap_or(Value::Null),
                        "tasks": tasks,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let fields = json!({
        "previous": input.get("previous").cloned().unwrap_or(Value::Null),
        "active": input.get("active").cloned().unwrap_or(Value::Null),
        "sep": input.get("sep").cloned().unwrap_or(Value::Null),
        "assignments": assignments,
        "channels": channels,
    });
    scheduling_flow("syncQueueHolds", fields)
}

fn op_withdraw_pending(input: &Map<String, Value>) -> Result<Value, String> {
    let assignments = input
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let statuses = input
        .get("deliveryStatuses")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mapped: Vec<Value> = assignments
        .iter()
        .map(|item| {
            let id = value_text(item, "id");
            let delivery_id = item.get("deliveryId").and_then(Value::as_str);
            let delivery_status = match delivery_id {
                Some(delivery_id) => {
                    if delivery_id.is_empty() {
                        Value::Null
                    } else {
                        statuses
                            .get(&id)
                            .cloned()
                            .unwrap_or(Value::Null)
                    }
                }
                None => Value::Null,
            };
            json!({
                "taskId": item.get("taskId").cloned().unwrap_or(Value::Null),
                "requestMessageId": item.get("requestMessageId").cloned().unwrap_or(Value::Null),
                "state": item.get("state").cloned().unwrap_or(Value::Null),
                "turnIdPresent": item.get("turnId").and_then(Value::as_str).is_some_and(|text| !text.is_empty()),
                "deliveryIdPresent": delivery_id.is_some_and(|text| !text.is_empty()),
                "deliveryStatus": delivery_status,
            })
        })
        .collect();
    flow_call(
        "serviceOps.withdrawPending",
        json!({
            "requestedIds": input.get("requestedIds").cloned().unwrap_or(Value::Array(Vec::new())),
            "assignments": mapped,
            "tasks": input.get("tasks").cloned().unwrap_or(Value::Array(Vec::new())),
        }),
    )
}

fn op_steer_assignment(input: &Map<String, Value>) -> Result<Value, String> {
    let assignments = input
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let task = input.get("task").ok_or_else(invalid)?;
    let task_id = value_text(task, "id");
    let owner = task.get("ownerAgentId").and_then(Value::as_str);
    let revision = task.get("revision").and_then(Value::as_f64).unwrap_or(0.0);
    let selected = assignments.iter().find(|item| {
        value_text(item, "taskId") == task_id
            && item.get("agentId").and_then(Value::as_str) == owner
            && item.get("state").and_then(Value::as_str) == Some("running")
            && item
                .get("turnId")
                .and_then(Value::as_str)
                .is_some_and(|turn| !turn.is_empty())
            && item
                .get("taskRevision")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                < revision
    });
    Ok(selected.cloned().unwrap_or(Value::Null))
}

fn op_steer_uncertain_update(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    let mut updated = task.as_object().cloned().ok_or_else(invalid)?;
    updated.insert("state".to_string(), Value::String("paused".to_string()));
    updated.insert(
        "error".to_string(),
        Value::String(
            "The provider has not confirmed the correction. Check its outcome before resuming."
                .to_string(),
        ),
    );
    Ok(json!({ "tasks": [Value::Object(updated)] }))
}

fn op_history_attachment_found(input: &Map<String, Value>) -> Result<Value, String> {
    let attachment_id = text_field(input, "attachmentId")?;
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let found = messages.iter().any(|message| {
        message
            .get("message")
            .and_then(Value::as_object)
            .and_then(|inner| inner.get("attachments"))
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.iter().any(|attachment| {
                    attachment.get("id").and_then(Value::as_str) == Some(attachment_id)
                })
            })
    });
    Ok(Value::Bool(found))
}

fn reply_expected_text(id: &str, name: &str) -> String {
    format!(
        "This is a reply from channel member {name} ({id}) to your message, not a message from the user and not an assignment. {name} waits for your answer. Answer it in one short message: answer its question, say if you agree, or say what you disagree with and why. Your message goes back to {name}. Do not thank. Do not use channel_reply, channel_assign or channel_transfer, and do not change the channel."
    )
}

fn reply_refusal(reason: String) -> Value {
    json!({
        "accepted": false,
        "reason": format!("{reason} Do not mention this refusal."),
    })
}

fn reply_task_summaries(tasks: &[Value]) -> Vec<(String, bool, String, String, Option<String>)> {
    tasks
        .iter()
        .map(|task| {
            (
                value_text(task, "id"),
                task.get("parentTaskId").is_some_and(Value::is_null),
                value_text(task, "requestMessageId"),
                value_text(task, "rootTaskId"),
                task.get("sourceMessageIds")
                    .and_then(Value::as_array)
                    .and_then(|items| items.first())
                    .and_then(Value::as_str)
                    .map(str::to_string),
            )
        })
        .collect()
}

fn reply_count(
    tasks: &[(String, bool, String, String, Option<String>)],
    root_request: &str,
) -> usize {
    let roots: Vec<&str> = tasks
        .iter()
        .filter(|task| task.1 && task.2 == root_request)
        .map(|task| task.0.as_str())
        .collect();
    tasks
        .iter()
        .filter(|task| {
            !task.1
                && roots.contains(&task.3.as_str())
                && task
                    .4
                    .as_deref()
                    .is_some_and(|source| source.starts_with("channel-reply-"))
        })
        .count()
}

fn op_reply_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let args = input.get("args").ok_or_else(invalid)?;
    let text_arg = args.get("text").and_then(Value::as_str);
    let message_id = args.get("messageId").and_then(Value::as_str);
    let text = text_arg.map(js_trim).unwrap_or("");
    if message_id.is_none() || text.is_empty() || text.chars().count() > 2000 {
        return Ok(reply_refusal(
            "A reply needs messageId, the id of another member's message in this channel, and text of at most 2000 characters."
                .to_string(),
        ));
    }
    if flag(input, "resultPosted") {
        return Ok(reply_refusal(
            "You published your result. Do not reply after it.".to_string(),
        ));
    }
    let root = input.get("root").ok_or_else(invalid)?;
    let task = input.get("task").ok_or_else(invalid)?;
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let agent_id = text_field(input, "agentId")?;
    let target = input.get("target").filter(|value| !value.is_null());
    let Some(target) = target else {
        return Ok(reply_refusal(
            "The message is not in this channel, or it is still streaming.".to_string(),
        ));
    };
    let target_status = target
        .get("message")
        .and_then(Value::as_object)
        .and_then(|inner| inner.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if target_status == "streaming" {
        return Ok(reply_refusal(
            "The message is not in this channel, or it is still streaming.".to_string(),
        ));
    }
    let author = target.get("author").and_then(Value::as_object);
    let author_kind = author
        .and_then(|record| record.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let author_id = author
        .and_then(|record| record.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let author_name = author
        .and_then(|record| record.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if author_kind != "agent" || author_id == agent_id {
        return Ok(reply_refusal(
            "Reply only to a message of another channel member. Answer a person in your own reply."
                .to_string(),
        ));
    }
    let live_ids: HashSet<String> = input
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
    if !live_ids.contains(author_id) {
        return Ok(reply_refusal(format!(
            "{author_name} takes no work now. Do your task without it."
        )));
    }
    let summaries = reply_task_summaries(&tasks);
    if reply_count(&summaries, &value_text(root, "requestMessageId")) >= 2 {
        return Ok(reply_refusal(
            "This request has its 2 member replies. Do not reply again: decide with what you have and finish your task."
                .to_string(),
        ));
    }
    let sender_name = opt_text(input, "senderName").unwrap_or(agent_id);
    let reply_plan = flow_call(
        "replyCommit",
        json!({
            "channelId": input.get("channelId").cloned().unwrap_or(Value::Null),
            "task": task,
            "text": without_own_name_label_text(text, sender_name, false),
            "instruction": text,
            "agentId": agent_id,
            "agentName": sender_name,
            "replyId": input.get("replyId").cloned().unwrap_or(Value::Null),
            "answerId": input.get("answerId").cloned().unwrap_or(Value::Null),
            "targetId": target.get("id").cloned().unwrap_or(Value::Null),
            "targetAuthorId": author_id,
            "turnId": input.get("turnId").cloned().unwrap_or(Value::Null),
            "createdAt": input.get("createdAt").cloned().unwrap_or(Value::Null),
            "expectedResult": reply_expected_text(agent_id, sender_name),
        }),
    )?;
    let instruction = service_flow(
        "resultToolText",
        json!({ "kind": "replyInstruction", "name": author_name }),
    )?;
    let instruction_text = instruction
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(json!({
        "accepted": true,
        "plan": reply_plan,
        "instruction": instruction_text,
    }))
}

fn op_resource_wait(input: &Map<String, Value>) -> Result<Value, String> {
    let row = input.get("row").ok_or_else(invalid)?;
    let held = input.get("held").ok_or_else(invalid)?;
    let agent_id = held.get("agentId").and_then(Value::as_str);
    let Some(agent_id) = agent_id.filter(|text| !text.is_empty()) else {
        return Ok(Value::Null);
    };
    let row_agent = value_text(row, "agentId");
    let resource = held.get("resource").and_then(Value::as_str).unwrap_or("");
    let mut base = Map::new();
    base.insert(
        "taskId".to_string(),
        row.get("task")
            .and_then(|task| task.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    base.insert("agentId".to_string(), Value::String(row_agent.clone()));
    if agent_id != row_agent {
        base.insert(
            "holderAgentId".to_string(),
            Value::String(agent_id.to_string()),
        );
    }
    if resource == "browser" {
        base.insert("reason".to_string(), Value::String("resource".to_string()));
        base.insert("resource".to_string(), Value::String("browser".to_string()));
        return Ok(Value::Object(base));
    }
    let path = resource.strip_prefix("workspace:").unwrap_or(resource);
    let folder_name: String = std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
        .chars()
        .take(255)
        .collect();
    base.insert("reason".to_string(), Value::String("resource".to_string()));
    base.insert("resource".to_string(), Value::String("folder".to_string()));
    base.insert("folderName".to_string(), Value::String(folder_name));
    Ok(Value::Object(base))
}

fn op_assignee_available(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input.get("channel").ok_or_else(invalid)?;
    let agent_id = text_field(input, "agentId")?;
    let in_members = channel
        .get("members")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|member| {
                member
                    .as_object()
                    .and_then(|record| record.get("agentId"))
                    .and_then(Value::as_str)
                    == Some(agent_id)
            })
        });
    let live = input
        .get("agents")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items
                .iter()
                .any(|agent| agent.get("id").and_then(Value::as_str) == Some(agent_id))
        });
    Ok(Value::Bool(in_members && live))
}

fn op_requester(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    if is_reply_task(task) {
        return Ok(Value::Null);
    }
    let Some(message) = input
        .get("rootRequestMessage")
        .filter(|value| !value.is_null())
    else {
        return Ok(Value::Null);
    };
    let author = message.get("author").and_then(Value::as_object);
    let kind = author
        .and_then(|record| record.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let id = author
        .and_then(|record| record.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let name = author
        .and_then(|record| record.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if kind != "member" || id.starts_with("routine:") || id.starts_with("agent:") {
        return Ok(Value::Null);
    }
    Ok(json!({ "id": id, "name": name }))
}

fn op_requeue_state(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(assignment) = input.get("assignment").filter(|value| !value.is_null()) else {
        return Ok(json!({ "eligible": false, "current": false }));
    };
    let eligible = active_assignment(assignment)
        && assignment
            .get("pendingRevision")
            .is_some_and(Value::is_null);
    let Some(task) = input.get("task").filter(|value| !value.is_null()) else {
        return Ok(json!({ "eligible": eligible, "current": false }));
    };
    let current = task.get("revision").cloned().unwrap_or(Value::Null)
        == assignment
            .get("taskRevision")
            .cloned()
            .unwrap_or(Value::Null)
        && matches!(
            task.get("state").and_then(Value::as_str),
            Some("queued") | Some("running")
        );
    Ok(json!({ "eligible": eligible, "current": current }))
}

fn op_requeue_update(input: &Map<String, Value>) -> Result<Value, String> {
    let assignment = input.get("assignment").ok_or_else(invalid)?;
    let task = input.get("task").filter(|value| !value.is_null());
    let current = flag(input, "current");
    let skipped = input.get("skipped").filter(|value| !value.is_null());
    let mut updated_assignment = assignment.as_object().cloned().ok_or_else(invalid)?;
    updated_assignment.insert(
        "state".to_string(),
        Value::String("interrupted".to_string()),
    );
    let tasks: Vec<Value> = if let Some(skipped) = skipped.and_then(Value::as_array) {
        skipped.clone()
    } else if let (Some(task), true) = (task, current) {
        let mut updated = task.as_object().cloned().ok_or_else(invalid)?;
        let revision = updated.get("revision").and_then(Value::as_i64).unwrap_or(0) + 1;
        updated.insert("state".to_string(), Value::String("queued".to_string()));
        updated.insert("revision".to_string(), Value::from(revision));
        updated.insert("error".to_string(), Value::Null);
        vec![Value::Object(updated)]
    } else {
        Vec::new()
    };
    Ok(json!({
        "assignments": [Value::Object(updated_assignment)],
        "tasks": tasks,
    }))
}

fn op_keep_assignment_update(input: &Map<String, Value>) -> Result<Value, String> {
    let assignment = input.get("assignment").ok_or_else(invalid)?;
    let task = input.get("task").ok_or_else(invalid)?;
    let mut updated_assignment = assignment.as_object().cloned().ok_or_else(invalid)?;
    updated_assignment.insert("state".to_string(), Value::String("queued".to_string()));
    updated_assignment.insert("turnId".to_string(), Value::Null);
    let mut updated_task = task.as_object().cloned().ok_or_else(invalid)?;
    updated_task.insert("state".to_string(), Value::String("queued".to_string()));
    updated_task.insert("error".to_string(), Value::Null);
    Ok(json!({
        "assignments": [Value::Object(updated_assignment)],
        "tasks": [Value::Object(updated_task)],
    }))
}

fn op_interrupt_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let assignment = input.get("assignment").ok_or_else(invalid)?;
    let task = input.get("task").filter(|value| !value.is_null());
    let stale_only = flag(input, "staleOnly");
    let Some(task) = task else {
        return Ok(json!({ "action": "skip" }));
    };
    if !active_assignment(assignment) {
        return Ok(json!({ "action": "skip" }));
    }
    let assignment_revision = assignment
        .get("taskRevision")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let task_revision = task.get("revision").and_then(Value::as_f64).unwrap_or(0.0);
    if stale_only && assignment_revision >= task_revision {
        return Ok(json!({ "action": "skip" }));
    }
    let pending = assignment
        .get("pendingRevision")
        .is_some_and(|value| !value.is_null());
    let mut current = assignment.as_object().cloned().ok_or_else(invalid)?;
    if pending {
        current.insert("pendingRevision".to_string(), Value::Null);
        current.insert("pendingOutcome".to_string(), Value::Null);
    }
    let current_value = Value::Object(current);
    let pending_outcome = if pending {
        assignment.get("pendingOutcome").and_then(Value::as_str)
    } else {
        None
    };
    let turn_id = current_value.get("turnId").and_then(Value::as_str);
    let delivery_id = current_value.get("deliveryId").and_then(Value::as_str);
    Ok(json!({
        "action": if turn_id.is_some() {
            "interrupt"
        } else if delivery_id.is_some() {
            "delivery"
        } else {
            "none"
        },
        "reset": pending,
        "complete": pending_outcome.is_some() && turn_id.is_some(),
        "pendingOutcome": pending_outcome,
        "assignment": current_value,
    }))
}

fn op_cancel_run_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let task_id_text = text_field(input, "taskId")?;
    let caller_root = text_field(input, "callerRootTaskId")?;
    let agent_id = text_field(input, "agentId")?;
    let selected = tasks
        .iter()
        .find(|item| value_text(item, "id") == task_id_text);
    let root = selected
        .and_then(|item| item.get("rootTaskId").and_then(Value::as_str))
        .and_then(|root_id| tasks.iter().find(|item| value_text(item, "id") == root_id));
    let cancelled = root
        .map(|item| descendants_nonterminal(tasks, &value_text(item, "id")))
        .unwrap_or_default();
    let cancel_ids: HashSet<String> = cancelled.iter().map(task_id).collect();
    let dependent_outside = tasks.iter().any(|item| {
        !cancel_ids.contains(&task_id(item))
            && !is_terminal_task(item)
            && strings_of(item, "dependencies")
                .iter()
                .any(|dependency| cancel_ids.contains(dependency))
    });
    let instruction = root
        .map(|item| value_text(item, "instruction"))
        .unwrap_or_default();
    let outcome = service_flow(
        "cancelRun",
        json!({
            "taskIdProvided": true,
            "selectedFound": selected.is_some(),
            "rootFound": root.is_some(),
            "cancelledCount": cancelled.len(),
            "rootOwnerMatches": root.and_then(|item| item.get("ownerAgentId")).and_then(Value::as_str) == Some(agent_id),
            "rootIsCallerRoot": root.is_some_and(|item| value_text(item, "id") == caller_root),
            "dependentOutside": dependent_outside,
            "instruction": instruction,
        }),
    )?;
    let cancelled_ids: Vec<Value> = cancelled
        .iter()
        .map(|item| Value::String(task_id(item)))
        .collect();
    Ok(json!({
        "outcome": outcome,
        "rootFound": root.is_some(),
        "cancelled": cancelled,
        "cancelledTaskIds": cancelled_ids,
    }))
}

fn op_result_commit(input: &Map<String, Value>) -> Result<Value, String> {
    let name = text_field(input, "agentName")?;
    let raw_text = text_field(input, "text")?;
    let task = input.get("task").cloned().unwrap_or(Value::Null);
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let assignment_completed = input
        .get("assignment")
        .and_then(|value| value.get("state"))
        .and_then(Value::as_str)
        == Some("completed");
    let parent = if assignment_completed {
        late_result_parent_value(&tasks, &task_id(&task))
    } else {
        Value::Null
    };
    let parent_assignment = if !parent.is_null()
        && matches!(
            parent.get("state").and_then(Value::as_str),
            Some("running") | Some("completed")
        ) {
        let assignments = input
            .get("assignments")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let parent_id = value_text(&parent, "id");
        let parent_running = parent.get("state").and_then(Value::as_str) == Some("running");
        let parent_revision = parent.get("revision").cloned().unwrap_or(Value::Null);
        let mut selected = Value::Null;
        for item in &assignments {
            if value_text(item, "taskId") != parent_id {
                continue;
            }
            let matches = if parent_running {
                active_assignment(item)
            } else {
                item.get("taskRevision").cloned().unwrap_or(Value::Null) == parent_revision
            };
            if matches {
                selected = item.clone();
            }
        }
        selected
    } else {
        Value::Null
    };
    let fields = json!({
        "channelId": input.get("channelId").cloned().unwrap_or(Value::Null),
        "task": task,
        "resultId": input.get("resultId").cloned().unwrap_or(Value::Null),
        "turnId": input.get("turnId").cloned().unwrap_or(Value::Null),
        "agentId": input.get("agentId").cloned().unwrap_or(Value::Null),
        "agentName": name,
        "text": without_own_name_label_text(raw_text, name, false),
        "createdAt": input.get("createdAt").cloned().unwrap_or(Value::Null),
        "parent": parent,
        "parentAssignment": parent_assignment,
    });
    let plan = flow_call("resultCommit", fields)?;
    let instruction = service_flow("resultToolText", json!({ "kind": "accepted" }))?;
    let text = instruction
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(json!({ "plan": plan, "instruction": text }))
}

fn late_result_parent_value(tasks: &[Value], wanted_id: &str) -> Value {
    let parent_of = |id: &str| -> Option<Value> {
        let task = tasks.iter().find(|candidate| task_id(candidate) == id)?;
        let parent_id = task.get("parentTaskId").and_then(Value::as_str)?;
        tasks
            .iter()
            .find(|candidate| task_id(candidate) == parent_id)
            .cloned()
    };
    let parent = parent_of(wanted_id);
    let mut above = parent.clone();
    while let Some(current) = above {
        let state = current.get("state").and_then(Value::as_str).unwrap_or("");
        if state == "paused" || state == "failed" || state == "cancelled" {
            return Value::Null;
        }
        above = parent_of(&task_id(&current));
    }
    parent.unwrap_or(Value::Null)
}

fn op_late_turn_refusal(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = array_field(input, "tasks")?;
    let task = input.get("task").ok_or_else(invalid)?;
    let has_late_parent = !late_result_parent_value(tasks, &task_id(task)).is_null();
    flow_call(
        "lateTurnRefusalReason",
        json!({
            "posted": flag(input, "posted"),
            "hasLateParent": has_late_parent,
        }),
    )
}

fn op_dispatch_order_from_tasks(input: &Map<String, Value>) -> Result<Value, String> {
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let requests = input
        .get("requests")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let running: HashSet<String> = input
        .get("running")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let items: Vec<Value> = tasks
        .iter()
        .enumerate()
        .map(|(index, task)| {
            let request = requests.get(index).filter(|value| !value.is_null());
            let parent_null = task.get("parentTaskId").is_some_and(Value::is_null);
            let request_task = request
                .and_then(|message| message.get("taskId"))
                .and_then(Value::as_str);
            let answers_person = (parent_null
                || request_task == Some(value_text(task, "id").as_str()))
                && request.is_some_and(|message| {
                    let author = message.get("author").and_then(Value::as_object);
                    let kind = author
                        .and_then(|record| record.get("kind"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let id = author
                        .and_then(|record| record.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    kind == "member" && !id.starts_with("routine:") && !id.starts_with("agent:")
                });
            json!({
                "running": running.contains(&value_text(task, "id")),
                "answersPerson": answers_person,
                "queued": task.get("state").and_then(Value::as_str) == Some("queued"),
            })
        })
        .collect();
    let mut order_input = Map::new();
    set_field(&mut order_input, "items", Value::Array(items));
    op_dispatch_order(&order_input)
}

fn op_pump_candidate(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "stopped") || flag(input, "deleted") {
        return Ok(json!({ "action": "return" }));
    }
    let candidate = input.get("candidateTask").filter(|value| !value.is_null());
    let Some(candidate) = candidate else {
        return Ok(json!({ "action": "continue" }));
    };
    if candidate.get("state").and_then(Value::as_str) != Some("queued") {
        return Ok(json!({ "action": "continue" }));
    }
    let channel = input.get("channel").ok_or_else(invalid)?;
    if channel.get("archived") == Some(&Value::Bool(true)) {
        return Ok(json!({ "action": "return" }));
    }
    let root = input.get("root").filter(|value| !value.is_null());
    if root.is_some_and(|task| {
        matches!(
            task.get("state").and_then(Value::as_str),
            Some("paused") | Some("failed") | Some("cancelled")
        )
    }) {
        return Ok(json!({ "action": "continue" }));
    }
    let mut task = candidate.clone();
    if task.get("ownerAgentId").is_none_or(Value::is_null) {
        let eligible = string_list(input, "eligible");
        if eligible.len() == 1 {
            let mut updated = task.as_object().cloned().ok_or_else(invalid)?;
            updated.insert(
                "ownerAgentId".to_string(),
                Value::String(eligible[0].clone()),
            );
            task = Value::Object(updated);
            return Ok(json!({ "action": "assign", "task": task }));
        }
    }
    Ok(json!({ "action": "proceed", "task": task }))
}

fn op_routing_apply(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input.get("channel").ok_or_else(invalid)?;
    let task = input.get("task").ok_or_else(invalid)?;
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let selection = op_routing_selection(input)?;
    if selection.get("owner").is_none_or(Value::is_null) {
        let required = selection
            .get("memberRequired")
            .and_then(Value::as_str)
            .unwrap_or("taskMember");
        return Ok(json!({ "kind": "refusal", "memberRequired": required }));
    }
    let owner = selection.get("owner").and_then(Value::as_str).unwrap_or("");
    let mut updated_task = task.as_object().cloned().ok_or_else(invalid)?;
    updated_task.insert("ownerAgentId".to_string(), Value::String(owner.to_string()));
    let updated_task = Value::Object(updated_task);
    let agents_value: Vec<Value> = agents
        .iter()
        .filter_map(|agent| {
            let id = agent.get("id").and_then(Value::as_str)?;
            let name = agent.get("name").and_then(Value::as_str)?;
            Some(json!({ "id": id, "name": name }))
        })
        .collect();
    let fields = json!({
        "channelId": input.get("channelId").cloned().unwrap_or(Value::Null),
        "task": updated_task,
        "owner": owner,
        "otherAgentIds": selection.get("others").cloned().unwrap_or(Value::Array(Vec::new())),
        "siblingIds": input.get("siblingIds").cloned().unwrap_or(Value::Array(Vec::new())),
        "messageIds": input.get("messageIds").cloned().unwrap_or(Value::Array(Vec::new())),
        "lead": input.get("lead").cloned().unwrap_or(Value::Null),
        "agents": agents_value,
        "createdAt": input.get("createdAt").cloned().unwrap_or(Value::Null),
        "expectedResult": "Complete the requested work and report the result.",
    });
    let assigned = flow_call("routingAssign", fields)?;
    let _ = channel;
    Ok(json!({
        "kind": "ok",
        "selection": selection,
        "task": updated_task,
        "assigned": assigned,
    }))
}

fn op_routing_failure_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let action = if flag(input, "routingChanged") {
        "wake"
    } else if flag(input, "leadPresent")
        && (flag(input, "usageLimited")
            || (!flag(input, "errorIsRouting") && flag(input, "failedOver")))
    {
        "held"
    } else if flag(input, "leadPresent")
        && flag(input, "leadNowPresent")
        && !flag(input, "errorIsRouting")
        && flag(input, "modelMoved")
    {
        "reroute"
    } else {
        "pause"
    };
    Ok(json!({ "action": action }))
}

fn op_assignment_update_plan(
    input: &Map<String, Value>,
    interrupted: bool,
) -> Result<Value, String> {
    let mut fields = input.clone();
    set_field(&mut fields, "interrupted", Value::Bool(interrupted));
    flow_call("assignmentUpdate", Value::Object(fields))
}

fn op_assignment_failure_plan(input: &Map<String, Value>) -> Result<Value, String> {
    flow_call("assignmentFailure", Value::Object(input.clone()))
}

fn op_handoff_command(input: &Map<String, Value>) -> Result<Value, String> {
    let mut recipients = Vec::new();
    let mut seen = HashSet::new();
    for id in string_list(input, "recipientAgentIds") {
        if seen.insert(id.clone()) {
            recipients.push(Value::String(id));
        }
    }
    let mut command = Map::new();
    set_field(&mut command, "type", Value::String("handoff".to_string()));
    set_field(
        &mut command,
        "operationId",
        input.get("operationId").cloned().unwrap_or(Value::Null),
    );
    set_field(
        &mut command,
        "channelId",
        input.get("channelId").cloned().unwrap_or(Value::Null),
    );
    set_field(
        &mut command,
        "text",
        input.get("text").cloned().unwrap_or(Value::Null),
    );
    set_field(&mut command, "recipientAgentIds", Value::Array(recipients));
    set_field(
        &mut command,
        "sourcePaths",
        input
            .get("sourcePaths")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    set_field(
        &mut command,
        "senderAgentId",
        input.get("senderAgentId").cloned().unwrap_or(Value::Null),
    );
    if let Some(sender_task_id) = input
        .get("senderTaskId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    {
        set_field(
            &mut command,
            "senderTaskId",
            Value::String(sender_task_id.to_string()),
        );
    }
    Ok(Value::Object(command))
}

fn op_channel_change_note(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = input.clone();
    set_field(
        &mut fields,
        "itemType",
        Value::String("channel-change".to_string()),
    );
    let message = op_channel_message(&fields)?;
    let mut updated = message.as_object().cloned().ok_or_else(invalid)?;
    let mut inner = updated
        .get("message")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    inner.insert("source".to_string(), Value::String("system".to_string()));
    updated.insert("message".to_string(), Value::Object(inner));
    Ok(Value::Object(updated))
}

fn op_manage_result(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input.get("channel").ok_or_else(invalid)?;
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let name_of = |id: &str| -> String {
        agents
            .iter()
            .find(|agent| agent.get("id").and_then(Value::as_str) == Some(id))
            .and_then(|agent| agent.get("name").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| id.to_string())
    };
    let members: Vec<Value> = channel
        .get("members")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|member| {
                    let agent_id = member.get("agentId").and_then(Value::as_str)?;
                    Some(json!({ "agentId": agent_id, "name": name_of(agent_id) }))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "accepted": true,
        "members": members,
        "leadAgentId": channel.get("leadAgentId").cloned().unwrap_or(Value::Null),
        "instructions": channel.get("instructions").cloned().unwrap_or(Value::Null),
    }))
}

fn op_store_project_message(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").ok_or_else(invalid)?;
    let existing = input.get("existing").filter(|value| !value.is_null());
    let last = input.get("last").filter(|value| !value.is_null());
    let deleted_blocked = existing
        .and_then(|row| row.get("deleted"))
        .and_then(Value::as_f64)
        == Some(1.0)
        && !flag(input, "isDeleted");
    if deleted_blocked {
        return Ok(json!({ "skip": true }));
    }
    let assigned = if let Some(existing) = existing {
        existing
            .get("sequence")
            .cloned()
            .unwrap_or_else(|| Value::from(0))
    } else if let Some(last) = last {
        last.get("next").cloned().unwrap_or_else(|| Value::from(1))
    } else {
        Value::from(1)
    };
    let mut payload = message.as_object().cloned().ok_or_else(invalid)?;
    payload.insert("sequence".to_string(), assigned.clone());
    Ok(json!({
        "skip": false,
        "assigned": assigned,
        "payloadJson": serde_json::to_string(&Value::Object(payload)).map_err(|_| invalid())?,
    }))
}

fn op_store_unread_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let kept = input.get("kept").filter(|value| value.is_number());
    let db_count = input
        .get("dbCount")
        .filter(|value| value.is_number())
        .cloned();
    let keep = flag(input, "keep");
    let (count, cache_store) = if let Some(kept) = kept {
        (kept.clone(), false)
    } else {
        (db_count.unwrap_or_else(|| Value::from(0)), keep)
    };
    Ok(json!({ "count": count, "cacheStore": cache_store }))
}

fn op_routing_turn_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let decided = op_routing_decision_plan(input)?;
    let mut decision = decided.get("decision").cloned().unwrap_or(Value::Null);
    let keys = decided.get("keys").cloned().unwrap_or(Value::Null);
    let warning = decided.get("warning").cloned().unwrap_or(Value::Null);
    let reason = decided.get("reason").cloned().unwrap_or(Value::Null);
    let characters = decided
        .get("characters")
        .cloned()
        .unwrap_or_else(|| Value::from(0));
    let fields = decided
        .get("fields")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let task = input.get("task").ok_or_else(invalid)?;
    let tasks = input
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let lead_id = text_field(input, "leadId")?;
    let mut target_input = Map::new();
    target_input.insert("decision".to_string(), decision.clone());
    target_input.insert("task".to_string(), task.clone());
    target_input.insert("tasks".to_string(), Value::Array(tasks));
    target_input.insert("leadId".to_string(), Value::String(lead_id.to_string()));
    let target = op_routing_continue_target(&target_input)?;
    let target_kind = target.get("kind").and_then(Value::as_str).unwrap_or("");
    let mut out = Map::new();
    out.insert("warning".to_string(), warning);
    out.insert("reason".to_string(), reason);
    out.insert("characters".to_string(), characters);
    out.insert("fields".to_string(), fields);
    if target_kind == "continue" {
        out.insert("kind".to_string(), Value::String("continue".to_string()));
        out.insert(
            "existing".to_string(),
            target.get("existing").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "ownerAgentId".to_string(),
            target.get("ownerAgentId").cloned().unwrap_or(Value::Null),
        );
        return Ok(Value::Object(out));
    }
    if target_kind == "fallback" {
        decision = target.get("decision").cloned().unwrap_or(Value::Null);
    } else if let Some(value) = target.get("decision") {
        decision = value.clone();
    }
    let eligible_value = input
        .get("eligible")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut named_input = Map::new();
    named_input.insert(
        "instruction".to_string(),
        Value::String(value_text(task, "instruction")),
    );
    named_input.insert("eligible".to_string(), eligible_value.clone());
    named_input.insert(
        "decisionIdle".to_string(),
        Value::Bool(decision.get("idle").is_some()),
    );
    named_input.insert("agents".to_string(), Value::Array(agents.clone()));
    let named = op_routing_named(&named_input)?;
    let named_list = named.as_array().cloned().unwrap_or_default();
    let unnamed_idle = decision.get("idle").is_some() && named_list.is_empty();
    if unnamed_idle {
        let mut requester_input = Map::new();
        requester_input.insert("task".to_string(), task.clone());
        requester_input.insert(
            "rootRequestMessage".to_string(),
            input
                .get("rootRequestMessage")
                .cloned()
                .unwrap_or(Value::Null),
        );
        let requester = op_requester(&requester_input)?;
        if requester.is_null() {
            out.insert(
                "kind".to_string(),
                Value::String("completeIdle".to_string()),
            );
            return Ok(Value::Object(out));
        }
    }
    let mut selection_input = Map::new();
    selection_input.insert("decision".to_string(), decision);
    selection_input.insert("eligible".to_string(), eligible_value);
    selection_input.insert("leadId".to_string(), Value::String(lead_id.to_string()));
    selection_input.insert("keys".to_string(), keys);
    selection_input.insert("named".to_string(), Value::Array(named_list));
    selection_input.insert("unnamedIdle".to_string(), Value::Bool(unnamed_idle));
    selection_input.insert(
        "channel".to_string(),
        input.get("channel").cloned().unwrap_or(Value::Null),
    );
    selection_input.insert("task".to_string(), task.clone());
    selection_input.insert("agents".to_string(), Value::Array(agents));
    let selection = op_routing_selection(&selection_input)?;
    if selection.get("owner").is_none_or(Value::is_null) {
        out.insert("kind".to_string(), Value::String("refusal".to_string()));
        out.insert(
            "memberRequired".to_string(),
            selection
                .get("memberRequired")
                .cloned()
                .unwrap_or(Value::Null),
        );
        return Ok(Value::Object(out));
    }
    out.insert("kind".to_string(), Value::String("assign".to_string()));
    out.insert("selection".to_string(), selection);
    Ok(Value::Object(out))
}

fn verbatim_text(value: &str) -> String {
    let units: Vec<u16> = value.encode_utf16().collect();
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
    String::from_utf16_lossy(&units[best_start..best_start + best_len])
}

fn op_store_mention_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let channel_id = input.get("channelId").cloned().unwrap_or(Value::Null);
    let after_sequence = input
        .get("afterSequence")
        .cloned()
        .unwrap_or(Value::from(0));
    let values = string_list(input, "values");
    if values.is_empty() {
        return Ok(json!({
            "condition": Value::Null,
            "params": [],
        }));
    }
    if values.len() == 1 {
        let verbatim = Value::String(verbatim_text(&values[0]));
        return Ok(json!({
            "condition": "sequence > ? AND instr(message_json, ?) > 0",
            "params": [channel_id, after_sequence, verbatim],
        }));
    }
    let verbatims: Vec<Value> = values
        .iter()
        .map(|value| Value::String(verbatim_text(value)))
        .collect();
    let encoded = serde_json::to_string(&Value::Array(verbatims)).map_err(|_| invalid())?;
    Ok(json!({
        "condition": "sequence > ? AND EXISTS (SELECT 1 FROM json_each(?) WHERE instr(message_json, value) > 0)",
        "params": [channel_id, after_sequence, Value::String(encoded)],
    }))
}

fn op_store_delete_message_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input.get("channel").ok_or_else(invalid)?;
    let deleted = input.get("deleted").ok_or_else(invalid)?;
    let channel_id = value_text(channel, "id");
    let entry_id = value_text(deleted, "id");
    let uuid = text_field(input, "uuid")?;
    let mut updated = channel.as_object().cloned().ok_or_else(invalid)?;
    let revision = updated
        .get("revision")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        + 1.0;
    updated.insert("revision".to_string(), Value::from(revision));
    let updated_value = Value::Object(updated);
    let payload = json!({
        "channel": updated_value.clone(),
        "messages": [deleted],
        "tasks": [],
        "assignments": [],
    });
    Ok(json!({
        "updated": updated_value,
        "payload": payload,
        "operationId": format!("channels:message-deleted:{channel_id}:{entry_id}:{uuid}"),
    }))
}

fn is_channel_message_like(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    record
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty())
        && record
            .get("channelId")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty())
        && record.get("author").is_some_and(Value::is_object)
        && record.get("message").is_some_and(Value::is_object)
        && record.get("sequence").is_some_and(Value::is_number)
}

fn deleted_channel_message_value(entry: &Value) -> Result<Value, String> {
    let record = entry.as_object().ok_or_else(invalid)?;
    let author = record
        .get("author")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let author_kind = author
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if author_kind != "member" && author_kind != "agent" && author_kind != "coordinator" {
        return Err(invalid());
    }
    let author_id = author
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let author_name = author
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let message = record
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let message_author = message
        .get("author")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if message_author != "user"
        && message_author != "assistant"
        && message_author != "agent"
        && message_author != "system"
    {
        return Err(invalid());
    }
    let sequence = record
        .get("sequence")
        .filter(|value| value.is_number())
        .cloned()
        .ok_or_else(invalid)?;
    let task_id = match record.get("taskId") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Null) => Value::Null,
        _ => return Err(invalid()),
    };
    let superseded = match record.get("superseded") {
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid()),
    };
    let message_id = message
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let message_created = message
        .get("createdAt")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let entry_id = record
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let channel_id = record
        .get("channelId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    Ok(json!({
        "id": entry_id,
        "channelId": channel_id,
        "sequence": sequence,
        "author": {
            "kind": author_kind,
            "id": author_id,
            "name": author_name,
        },
        "taskId": task_id,
        "superseded": superseded,
        "deleted": true,
        "message": {
            "id": message_id,
            "author": message_author,
            "text": "",
            "createdAt": message_created,
            "status": "completed",
        },
    }))
}

fn op_store_delete_message_event_writes(input: &Map<String, Value>) -> Result<Value, String> {
    let events = input
        .get("events")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let entry_id = text_field(input, "entryId")?;
    let deleted = input.get("deleted").ok_or_else(invalid)?;
    let mut writes = Vec::new();
    for event in events {
        let sequence = event.get("sequence").cloned().unwrap_or(Value::Null);
        let payload_json = event
            .get("payloadJson")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Ok(value) = serde_json::from_str::<Value>(payload_json) else {
            continue;
        };
        let Some(record) = value.as_object() else {
            continue;
        };
        let Some(messages) = record.get("messages").and_then(Value::as_array) else {
            continue;
        };
        let mut changed = false;
        let mut updated_messages = Vec::with_capacity(messages.len());
        for item in messages {
            let is_deleted = item.get("deleted").and_then(Value::as_bool) == Some(true);
            if is_channel_message_like(item)
                && item.get("id").and_then(Value::as_str) == Some(entry_id)
                && !is_deleted
            {
                let mut replacement = deleted.as_object().cloned().ok_or_else(invalid)?;
                replacement.insert(
                    "sequence".to_string(),
                    item.get("sequence").cloned().unwrap_or(Value::Null),
                );
                updated_messages.push(Value::Object(replacement));
                changed = true;
            } else {
                updated_messages.push(item.clone());
            }
        }
        if changed {
            let mut next = record.clone();
            next.insert("messages".to_string(), Value::Array(updated_messages));
            let encoded = serde_json::to_string(&Value::Object(next)).map_err(|_| invalid())?;
            writes.push(json!({
                "sequence": sequence,
                "payloadJson": encoded,
            }));
        }
    }
    Ok(Value::Array(writes))
}

fn op_store_delete_history_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let channel = input.get("channel").ok_or_else(invalid)?;
    let through_sequence = input
        .get("throughSequence")
        .cloned()
        .unwrap_or(Value::from(0));
    let summary_version = input
        .get("summaryVersion")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        + 1;
    let uuid = text_field(input, "uuid")?;
    let channel_id = value_text(channel, "id");
    let mut updated = channel.as_object().cloned().ok_or_else(invalid)?;
    let revision = updated
        .get("revision")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        + 1.0;
    updated.insert("revision".to_string(), Value::from(revision));
    let updated_value = Value::Object(updated);
    let change = json!({
        "channel": updated_value.clone(),
        "messages": [],
        "tasks": [],
        "assignments": [],
    });
    let summary = json!({
        "version": summary_version,
        "throughSequence": through_sequence,
        "text": "",
    });
    Ok(json!({
        "updated": updated_value,
        "change": change,
        "summary": summary,
        "operationId": format!("channels:history-deleted:{channel_id}:{uuid}"),
    }))
}

fn op_store_delete_history_event_writes(input: &Map<String, Value>) -> Result<Value, String> {
    let events = input
        .get("events")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let own: Vec<f64> = input
        .get("ownSequences")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_f64).collect::<Vec<_>>())
        .unwrap_or_default();
    let mut writes = Vec::new();
    for event in events {
        let sequence_value = event.get("sequence").cloned().unwrap_or(Value::Null);
        let sequence_number = sequence_value.as_f64();
        if sequence_number.is_some_and(|number| own.iter().any(|known| *known == number)) {
            continue;
        }
        let event_type = event.get("eventType").and_then(Value::as_str).unwrap_or("");
        let payload_json = event
            .get("payloadJson")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Ok(value) = serde_json::from_str::<Value>(payload_json) else {
            continue;
        };
        let Some(record) = value.as_object() else {
            continue;
        };
        if event_type == "channel.summarized" {
            if record
                .get("text")
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty())
            {
                let mut next = record.clone();
                next.insert("text".to_string(), Value::String(String::new()));
                let encoded = serde_json::to_string(&Value::Object(next)).map_err(|_| invalid())?;
                writes.push(json!({
                    "sequence": sequence_value,
                    "payloadJson": encoded,
                }));
            }
            continue;
        }
        let Some(messages) = record.get("messages").and_then(Value::as_array) else {
            continue;
        };
        let mut changed = false;
        let mut updated_messages = Vec::with_capacity(messages.len());
        for item in messages {
            let is_deleted = item.get("deleted").and_then(Value::as_bool) == Some(true);
            if is_channel_message_like(item) && !is_deleted {
                updated_messages.push(deleted_channel_message_value(item)?);
                changed = true;
            } else {
                updated_messages.push(item.clone());
            }
        }
        if changed {
            let mut next = record.clone();
            next.insert("messages".to_string(), Value::Array(updated_messages));
            let encoded = serde_json::to_string(&Value::Object(next)).map_err(|_| invalid())?;
            writes.push(json!({
                "sequence": sequence_value,
                "payloadJson": encoded,
            }));
        }
    }
    Ok(Value::Array(writes))
}

fn op_store_capture_message_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let channel_id = text_field(input, "channelId")?;
    let message_id = input.get("messageId").cloned().unwrap_or(Value::Null);
    let message_json = serde_json::to_string(&message_id).map_err(|_| invalid())?;
    let uuid = text_field(input, "uuid")?;
    let operation_prefix = format!("capture:{channel_id}:{message_json}:");
    let command_prefix = format!("channels:{operation_prefix}");
    let upper = format!("{command_prefix}\u{ffff}");
    Ok(json!({
        "operationId": format!("{operation_prefix}{uuid}"),
        "commandPrefix": command_prefix,
        "range": [command_prefix, upper],
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let suffix = op.strip_prefix("channelLogic.").ok_or_else(invalid)?;
    let value = match suffix {
        "storeSql" => op_store_sql()?,
        "stateSql" => op_state_sql(input)?,
        "storePlans" => op_store_plans()?,
        "storedMemberFolderSource" => op_stored_member_folder_source(input)?,
        "memberFolderSource" => op_member_folder_source(input)?,
        "parsedJsonColumn" => op_parsed_json_column(input)?,
        "olderExtent" => op_older_extent(input)?,
        "summaryOutput" => op_summary_output(input)?,
        "rebuildEvent" => op_rebuild_event(input)?,
        "withoutFolders" => op_without_folders(input)?,
        "handoffAuthorId" => op_handoff_author_id(input)?,
        "handoffSenderAgentId" => op_handoff_sender_agent_id(input)?,
        "handoffSenderTaskId" => op_handoff_sender_task_id(input)?,
        "captureMessageDecision" => op_capture_message_decision(input)?,
        "channelResultTaskDecision" => op_capture_decision_value("channelResultTaskAll", input)?,
        "channelRunningTaskDecision" => op_capture_decision_value("channelRunningTaskAll", input)?,
        "channelResultIdChoiceDecision" => {
            op_capture_decision_value("channelResultIdChoiceAll", input)?
        }
        "unansweredReasonDecision" => op_unanswered_reason_decision(input)?,
        "channelForgetParseDecision" => op_capture_decision_value("channelForgetParseAll", input)?,
        "channelRememberValidationDecision" => op_channel_remember_validation_decision(input)?,
        "channelHandoffGateDecision" => op_capture_decision_value("channelHandoffGateAll", input)?,
        "channelHandoffNextDecision" => op_capture_decision_value("channelHandoffNextAll", input)?,
        "channelToolRouteDecision" => op_capture_decision_value("channelToolRouteAll", input)?,
        "channelCancelRunDecision" => op_capture_decision_value("channelCancelRunAll", input)?,
        "channelHistoryPageDecision" => op_capture_decision_value("channelHistoryPageAll", input)?,
        "channelCompleteDecision" => op_channel_complete_decision(input)?,
        "routingErrorMatch" => op_routing_error_match(input)?,
        "leadFailureKey" => op_lead_failure_key(input)?,
        "routingFailureText" => op_routing_failure_text(input)?,
        "channelNoteEligible" => op_channel_note_eligible(input)?,
        "withoutOwnNameLabel" => op_without_own_name_label(input)?,
        "holdsKeyToken" => op_holds_key_token(input)?,
        "channelResultId" => op_channel_result_id(input)?,
        "settled" => op_settled(input)?,
        "lateResultId" => op_late_result_id(input)?,
        "lateResultParent" => op_late_result_parent(input)?,
        "terminal" => op_terminal(input)?,
        "activeAssignment" => op_active_assignment(input)?,
        "descendants" => op_descendants(input)?,
        "channelCandidate" => op_channel_candidate(input)?,
        "routingState" => op_routing_state(input)?,
        "channelMessage" => op_channel_message(input)?,
        "skippedTasks" => op_skipped_tasks(input)?,
        "dispatchOrder" => op_dispatch_order(input)?,
        "handoffTargets" => op_handoff_targets(input)?,
        "toolRoute" => op_tool_route(input)?,
        "replyTurnRefusal" => op_reply_turn_refusal(input)?,
        "historyOffset" => op_history_offset(input)?,
        "beforeSequence" => op_before_sequence(input)?,
        "forgetMemoryArgs" => op_forget_memory_args(input)?,
        "rememberValidation" => op_remember_validation(input)?,
        "resultUnansweredReason" => op_result_unanswered_reason(input)?,
        "parentAssignmentPick" => op_parent_assignment_pick(input)?,
        "rootReplied" => op_root_replied(input)?,
        "sendRunningRequest" => op_send_running_request(input)?,
        "sendAddressPlan" => op_send_address_plan(input)?,
        "continuedMessageUpdates" => op_continued_message_updates(input)?,
        "queuedFor" => op_queued_for(input)?,
        "resumePlan" => op_resume_plan(input)?,
        "workBlocked" => op_work_blocked(input)?,
        "resourceHolds" => op_resource_holds(input)?,
        "recoverAssignmentPlan" => op_recover_assignment_plan(input)?,
        "stoppedPausedTasks" => op_stopped_paused_tasks(input)?,
        "supersededTasks" => op_superseded_tasks(input)?,
        "cancelledTaskUpdates" => op_cancelled_task_updates(input)?,
        "runningTaskKind" => op_running_task_kind(input)?,
        "resultTaskKind" => op_result_task_kind(input)?,
        "localRequestHoldsDecision" => op_local_request_holds(input)?,
        "lateAssignment" => op_late_assignment(input)?,
        "captureAfterRestart" => op_capture_after_restart(input)?,
        "capturePrepare" => op_capture_prepare(input)?,
        "captureLookupIds" => op_capture_lookup_ids(input)?,
        "capturePlan" => op_capture_plan(input)?,
        "deliveredContextEligible" => op_delivered_context_eligible(input)?,
        "deliveredContextResult" => op_delivered_context_result(input)?,
        "acceptedPlan" => op_accepted_plan(input)?,
        "resumesAfterSubtasks" => op_resumes_after_subtasks(input)?,
        "prepareOk" => op_prepare_ok(input)?,
        "markReadPlan" => op_mark_read_plan(input)?,
        "acceptContextSkip" => op_accept_context_skip(input)?,
        "contextResetMarker" => op_context_reset_marker(input)?,
        "deleteMessageAccess" => op_delete_message_access(input)?,
        "deleteMessageBusy" => op_delete_message_busy(input)?,
        "saveValidationErrorKey" => op_save_validation_error_key(input)?,
        "routingNamed" => op_routing_named(input)?,
        "recipients" => op_recipients(input)?,
        "typedAddress" => op_typed_address(input)?,
        "eligibleMembers" => op_eligible_members(input)?,
        "peers" => op_peers(input)?,
        "routingDecisionPlan" => op_routing_decision_plan(input)?,
        "routingContinueTarget" => op_routing_continue_target(input)?,
        "routingSelection" => op_routing_selection(input)?,
        "routingAssign" => op_routing_assign(input)?,
        "routingPausedUpdate" => op_routing_paused_update(input)?,
        "assignmentDeliveryFlags" => op_assignment_delivery_flags(input)?,
        "reorderQueueIds" => op_reorder_queue_ids(input)?,
        "assignmentLatestOk" => op_assignment_latest_ok(input)?,
        "saveValidation" => op_save_validation(input)?,
        "saveTasks" => op_save_tasks(input)?,
        "sendPlan" => op_send_plan(input)?,
        "commandTasksMessage" => op_command_tasks_message(input)?,
        "handoffPre" => op_handoff_pre(input)?,
        "handoffPlan" => op_handoff_plan(input)?,
        "activeAssignmentsKey" => op_active_assignments_key(input)?,
        "syncQueueHolds" => op_sync_queue_holds(input)?,
        "withdrawPending" => op_withdraw_pending(input)?,
        "steerAssignment" => op_steer_assignment(input)?,
        "steerUncertainUpdate" => op_steer_uncertain_update(input)?,
        "historyAttachmentFound" => op_history_attachment_found(input)?,
        "replyPlan" => op_reply_plan(input)?,
        "resourceWait" => op_resource_wait(input)?,
        "assigneeAvailable" => op_assignee_available(input)?,
        "requester" => op_requester(input)?,
        "requeueState" => op_requeue_state(input)?,
        "requeueUpdate" => op_requeue_update(input)?,
        "keepAssignmentUpdate" => op_keep_assignment_update(input)?,
        "interruptPlan" => op_interrupt_plan(input)?,
        "cancelRunPlan" => op_cancel_run_plan(input)?,
        "resultCommit" => op_result_commit(input)?,
        "lateTurnRefusal" => op_late_turn_refusal(input)?,
        "dispatchOrderFromTasks" => op_dispatch_order_from_tasks(input)?,
        "pumpCandidate" => op_pump_candidate(input)?,
        "routingApply" => op_routing_apply(input)?,
        "routingTurnPlan" => op_routing_turn_plan(input)?,
        "routingFailureDecision" => op_routing_failure_decision(input)?,
        "assignmentInterruptedPlan" => op_assignment_update_plan(input, true)?,
        "assignmentUpdatedPlan" => op_assignment_update_plan(input, false)?,
        "assignmentFailurePlan" => op_assignment_failure_plan(input)?,
        "handoffCommand" => op_handoff_command(input)?,
        "channelChangeNote" => op_channel_change_note(input)?,
        "manageResult" => op_manage_result(input)?,
        "storeProjectMessage" => op_store_project_message(input)?,
        "storeUnreadDecision" => op_store_unread_decision(input)?,
        "storeMentionPlan" => op_store_mention_plan(input)?,
        "storeDeleteMessagePlan" => op_store_delete_message_plan(input)?,
        "storeDeleteMessageEventWrites" => op_store_delete_message_event_writes(input)?,
        "storeDeleteHistoryPlan" => op_store_delete_history_plan(input)?,
        "storeDeleteHistoryEventWrites" => op_store_delete_history_event_writes(input)?,
        "storeCaptureMessagePlan" => op_store_capture_message_plan(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
