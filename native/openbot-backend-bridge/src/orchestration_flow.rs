use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn optional_bool(input: &Map<String, Value>, key: &str) -> Option<bool> {
    input.get(key).and_then(Value::as_bool)
}

fn usize_field(input: &Map<String, Value>, key: &str) -> Result<usize, String> {
    input
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn string_list(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let values = array_field(input, key)?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn optional_string_set(input: &Map<String, Value>, key: &str) -> Result<HashSet<String>, String> {
    let mut set = HashSet::new();
    let Some(value) = input.get(key) else {
        return Ok(set);
    };
    if value.is_null() {
        return Ok(set);
    }
    let values = value.as_array().ok_or_else(invalid)?;
    for item in values {
        set.insert(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(set)
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0 && !value.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn fit_title(title: &str, limit: usize) -> Result<String, String> {
    if utf16_len(title) > limit {
        let mut text = if limit == 0 {
            String::new()
        } else {
            slice_utf16(title, limit - 1)?
        };
        text.push('…');
        Ok(text)
    } else {
        Ok(title.to_string())
    }
}

fn parse_attachment(chars: &[char], at: usize) -> Option<(usize, usize, usize, usize, usize)> {
    if chars.get(at) != Some(&'@') || chars.get(at + 1) != Some(&'[') {
        return None;
    }
    let name_start = at + 2;
    let mut cursor = name_start;
    while cursor < chars.len() && chars[cursor] != ']' && chars[cursor] != '\r' && chars[cursor] != '\n' {
        cursor += 1;
    }
    if cursor == name_start || chars.get(cursor) != Some(&']') || chars.get(cursor + 1) != Some(&'(') {
        return None;
    }
    let name_end = cursor;
    let prefix = "attachment:";
    let mut id_start = cursor + 2;
    for expected in prefix.chars() {
        if chars.get(id_start) != Some(&expected) {
            return None;
        }
        id_start += 1;
    }
    let mut id_end = id_start;
    while id_end < chars.len() && chars[id_end] != ')' && chars[id_end] != '\r' && chars[id_end] != '\n' {
        id_end += 1;
    }
    if id_end == id_start || chars.get(id_end) != Some(&')') {
        return None;
    }
    Some((id_end + 1, name_start, name_end, id_start, id_end))
}

fn expand_attachments(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut output = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '@'
            && let Some((end, name_start, name_end, _id_start, _id_end)) = parse_attachment(&chars, index)
        {
            let name: String = chars[name_start..name_end].iter().collect();
            output.push_str(&name);
            index = end;
            continue;
        }
        output.push(chars[index]);
        index += 1;
    }
    output
}

fn normalized_task_title(text: &str, limit: usize) -> Result<String, String> {
    let expanded = expand_attachments(text);
    let line = expanded
        .split('\n')
        .map(js_trim)
        .find(|part| !part.is_empty())
        .unwrap_or("");
    fit_title(line, limit)
}

fn branch_title_numbered(source: &str, titles: &[Value], limit: f64) -> Result<String, String> {
    let room = limit - 6.0;
    let room_usize = if room > 0.0 { room as usize } else { 0 };
    let root = if (utf16_len(source) as f64) > room {
        format!("{}\u{2026}", slice_utf16(source, room_usize.saturating_sub(1))?)
    } else {
        source.to_string()
    };
    let prefix = format!("{root} #");
    let mut last: i64 = 1;
    for title in titles.iter().filter_map(Value::as_str) {
        let Some(number) = title.strip_prefix(&prefix) else {
            continue;
        };
        if !number.is_empty()
            && number.len() <= 4
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && let Ok(parsed) = number.parse::<i64>()
        {
            last = last.max(parsed);
        }
    }
    Ok(format!("{prefix}{}", last + 1))
}

fn strip_branch_number(title: &str) -> String {
    let bytes = title.as_bytes();
    let mut end = bytes.len();
    let mut digits = 0usize;
    while end > 0 && bytes[end - 1].is_ascii_digit() {
        end -= 1;
        digits += 1;
    }
    if digits == 0 {
        return title.to_string();
    }
    if end >= 2 && bytes[end - 1] == b'#' && bytes[end - 2] == b' ' {
        return title[..end - 2].to_string();
    }
    title.to_string()
}

fn is_agent_answer(message: &Value) -> bool {
    let Some(object) = message.as_object() else {
        return false;
    };
    if object.get("author").and_then(Value::as_str) != Some("assistant") {
        return false;
    }
    if let Some(item_type) = object.get("itemType").and_then(Value::as_str)
        && matches!(
            item_type,
            "commentary" | "question_prompt" | "plan" | "subagents" | "routine_quiet_answer"
        )
    {
        return false;
    }
    object
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|text| !js_trim(text).is_empty())
}

fn delivery_from_person(context: Option<&Value>) -> bool {
    let Some(context) = context.and_then(Value::as_object) else {
        return false;
    };
    let Some(delivery) = context.get("delivery").and_then(Value::as_object) else {
        return false;
    };
    let sender_kind = delivery
        .get("sender")
        .and_then(Value::as_object)
        .and_then(|sender| sender.get("kind"))
        .and_then(Value::as_str);
    sender_kind == Some("user") && !context.contains_key("channelId")
}

fn valid_batch_context(context: Option<&Value>) -> bool {
    let Some(context) = context else {
        return true;
    };
    if context.is_null() {
        return true;
    }
    let Some(object) = context.as_object() else {
        return true;
    };
    let status = object
        .get("delivery")
        .and_then(Value::as_object)
        .and_then(|delivery| delivery.get("status"))
        .and_then(Value::as_str);
    if !matches!(status, Some("starting") | Some("running")) {
        return true;
    }
    delivery_from_person(Some(context))
}

fn opt_value_js_eq(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::String(a)), Some(Value::String(b))) => a == b,
        (Some(Value::Bool(a)), Some(Value::Bool(b))) => a == b,
        (Some(Value::Number(a)), Some(Value::Number(b))) => a == b,
        _ => false,
    }
}

fn visual_reply(message: &Value) -> Option<(Value, Option<f64>)> {
    let object = message.as_object()?;
    let item_type = object.get("itemType").and_then(Value::as_str)?;
    let suffix = item_type.strip_prefix("visual-reply:")?;
    let attachments = object.get("attachments").and_then(Value::as_array)?;
    if attachments.len() != 1 {
        return None;
    }
    let attachment = attachments.first()?.clone();
    let mime_type = attachment.get("mimeType").and_then(Value::as_str)?;
    let base = mime_type.split(';').next().unwrap_or("");
    if js_trim(base).to_lowercase() != "text/html" {
        return None;
    }
    let height = if !suffix.is_empty()
        && suffix.len() <= 4
        && suffix.bytes().all(|byte| byte.is_ascii_digit())
    {
        let parsed = suffix.parse::<f64>().ok()?;
        Some(parsed.ceil().clamp(80.0, 2000.0))
    } else {
        None
    };
    Some((attachment, height))
}

fn visual_reply_message_id(
    main_thread_id: &str,
    task_thread_id: &str,
    message_id: &str,
) -> Result<String, String> {
    let request = json!({
        "op": "messageId",
        "prefix": "visual-reply:",
        "threadId": main_thread_id,
        "turnId": task_thread_id,
        "callId": message_id,
    });
    let result = openbot_delivery_prompts::run(request)?;
    result
        .get("value")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(invalid)
}

fn op_threads_plan(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agents = array_field(input, "a")?.clone();
    let execution = input.get("e").and_then(Value::as_array);
    let task = input.get("t").and_then(Value::as_array);
    let mut entries = agents.clone();
    let mut actions: Vec<Value> = Vec::new();
    for (kind, list) in [("e", execution), ("t", task)] {
        let Some(list) = list else { continue; };
        for context in list {
            let record = context.as_object().ok_or_else(invalid)?;
            let id = record.get("id");
            let thread_id = record.get("threadId");
            let found = agents.iter().find(|agent| agent.get("id") == id).and_then(Value::as_object);
            let agent = agents.iter().find(|agent| agent.get("id") == id && agent.is_object()).cloned();
            let same_thread = found.is_some_and(|item| item.get("threadId") == thread_id);
            let has_channel = kind == "e" && record.get("channelId").is_some_and(js_truthy);
            let action = if found.is_none() || same_thread {
                "s"
            } else if kind == "e" {
                if has_channel { "c" } else { "e" }
            } else {
                "t"
            };
            if action == "s" {
                continue;
            }
            let mut action_record = Map::new();
            action_record.insert("a".to_string(), Value::String(action.to_string()));
            action_record.insert("i".to_string(), id.cloned().unwrap_or(Value::Null));
            action_record.insert("t".to_string(), thread_id.cloned().unwrap_or(Value::Null));
            action_record.insert("c".to_string(), record.get("channelId").cloned().unwrap_or(Value::Null));
            actions.push(Value::Object(action_record));
            if let Some(mut agent_map) = agent.and_then(|value| value.as_object().cloned()) {
                agent_map.insert("threadId".to_string(), thread_id.cloned().unwrap_or(Value::Null));
                entries.push(Value::Object(agent_map));
            }
        }
    }
    Ok(json!({"e": entries, "a": actions}))
}

fn op_orphan_provider(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let contexts = array_field(input, "contexts")?;
    let agents = array_field(input, "agents")?;
    let provider = text_field(input, "provider")?;
    let own_process = optional_string_set(input, "ownProcess")?;
    let mut agents_by_id: HashMap<&str, &str> = HashMap::new();
    for agent in agents {
        let Some(object) = agent.as_object() else {
            continue;
        };
        if let (Some(id), Some(agent_provider)) = (
            object.get("id").and_then(Value::as_str),
            object.get("provider").and_then(Value::as_str),
        ) {
            agents_by_id.insert(id, agent_provider);
        }
    }
    let mut ids = Vec::new();
    for context in contexts {
        let Some(delivery) = context.get("delivery").and_then(Value::as_object) else {
            continue;
        };
        let Some(id) = delivery.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(agent_id) = delivery.get("recipientAgentId").and_then(Value::as_str) else {
            continue;
        };
        let Some(agent_provider) = agents_by_id.get(agent_id) else {
            continue;
        };
        if *agent_provider == provider && !own_process.contains(agent_id) {
            ids.push(Value::String(id.to_string()));
        }
    }
    Ok(Value::Array(ids))
}

fn op_orphan_agent(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let contexts = array_field(input, "contexts")?;
    let agent_id = text_field(input, "agentId")?;
    let mut ids = Vec::new();
    for context in contexts {
        let Some(delivery) = context.get("delivery").and_then(Value::as_object) else {
            continue;
        };
        if delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id) {
            continue;
        }
        if let Some(id) = delivery.get("id").and_then(Value::as_str) {
            ids.push(Value::String(id.to_string()));
        }
    }
    Ok(Value::Array(ids))
}

fn op_orphan_own_chat(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agent_id = text_field(input, "agentId")?;
    let entries = array_field(input, "entries")?;
    for entry in entries {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let Some(delivery) = entry
            .get("context")
            .and_then(Value::as_object)
            .and_then(|context| context.get("delivery"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let status = delivery.get("status").and_then(Value::as_str);
        if !matches!(status, Some("starting") | Some("running")) {
            continue;
        }
        if delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id) {
            continue;
        }
        if matches!(entry.get("laneId"), Some(Value::Null)) {
            return Ok(Value::Bool(true));
        }
    }
    Ok(Value::Bool(false))
}

fn op_from_person(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    Ok(Value::Bool(delivery_from_person(input.get("context"))))
}

fn op_person_turn_rest(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    if !delivery_from_person(input.get("current")) {
        return Ok(Value::Bool(false));
    }
    let turn = array_field(input, "turn")?;
    if !turn.iter().all(|context| delivery_from_person(Some(context))) {
        return Ok(Value::Bool(false));
    }
    let batch = array_field(input, "batch")?;
    for context in batch {
        if valid_batch_context(Some(context)) {
            continue;
        }
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn op_has_agent_answer(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let messages = array_field(input, "messages")?;
    let turn_id = text_field(input, "turnId")?;
    let found = messages.iter().any(|message| {
        message.get("turnId").and_then(Value::as_str) == Some(turn_id) && is_agent_answer(message)
    });
    Ok(Value::Bool(found))
}

fn op_reconcile_prepare(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let unresolved = array_field(input, "unresolved")?;
    let lanes_input = array_field(input, "lanes")?;
    if lanes_input.len() != unresolved.len() {
        return Err(invalid());
    }
    let own_chat = optional_text(input, "ownChatAgentId");
    let mut keep: HashSet<String> = HashSet::new();
    let mut groups: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut entries = Vec::with_capacity(unresolved.len());
    let mut infos: Vec<(String, bool, String, Option<String>, String)> =
        Vec::with_capacity(unresolved.len());
    for (index, context) in unresolved.iter().enumerate() {
        let delivery = context
            .get("delivery")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let id = delivery
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?
            .to_string();
        let status = delivery
            .get("status")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?
            .to_string();
        let turn_id = delivery.get("turnId").cloned().unwrap_or(Value::Null);
        let recipient = delivery
            .get("recipientAgentId")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?
            .to_string();
        let lane_id = match &lanes_input[index] {
            Value::String(value) => Some(value.clone()),
            Value::Null => None,
            _ => return Err(invalid()),
        };
        let lane = format!("{recipient}\u{0000}{}", lane_id.as_deref().unwrap_or(""));
        let first = keep.insert(id.clone());
        let turn_truthy = js_truthy(&turn_id);
        if first && status == "starting" && !turn_truthy {
            groups.entry(lane.clone()).or_default().push(id.clone());
        }
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id.clone()));
        entry.insert("status".to_string(), Value::String(status));
        entry.insert("turnId".to_string(), turn_id);
        entry.insert("lane".to_string(), Value::String(lane.clone()));
        entries.push(Value::Object(entry));
        infos.push((id, turn_truthy, lane, lane_id, recipient));
    }
    let mut candidates = Vec::new();
    for (index, (_id, turn_truthy, lane, lane_id, recipient)) in infos.iter().enumerate() {
        let allowed = match own_chat {
            None => true,
            Some(agent) => recipient.as_str() == agent && lane_id.is_none(),
        };
        if !allowed {
            continue;
        }
        let batch = if *turn_truthy {
            Value::Null
        } else {
            match groups.get(lane) {
                Some(ids) => Value::Array(ids.iter().cloned().map(Value::String).collect()),
                None => Value::Null,
            }
        };
        candidates.push(json!({"index": index, "batchIds": batch}));
    }
    Ok(json!({"entries": entries, "candidates": candidates}))
}

fn op_history_fragment(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let fragment = input.get("fragment").ok_or_else(invalid)?;
    let fragment_object = object_of(fragment)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let same_turn = opt_value_js_eq(fragment_object.get("turnId"), input.get("deliveryTurnId"));
    let mut matches = same_turn;
    if !matches && let Some(items) = fragment_object.get("items").and_then(Value::as_array) {
        let batch = input.get("batchIds").and_then(Value::as_array);
        for item in items {
            let Some(item_object) = item.as_object() else {
                continue;
            };
            if item_object.get("type").and_then(Value::as_str) != Some("userMessage") {
                continue;
            }
            let Some(client_id) = item_object.get("clientId") else {
                continue;
            };
            if !js_truthy(client_id) {
                continue;
            }
            let Some(client_text) = client_id.as_str() else {
                continue;
            };
            if client_text == delivery_id
                || batch.is_some_and(|list| list.iter().any(|value| value.as_str() == Some(client_text)))
            {
                matches = true;
                break;
            }
        }
    }
    if !matches {
        return Ok(Value::Null);
    }
    let mut result = Map::new();
    if let Some(turn_id) = fragment_object.get("turnId") {
        result.insert("turnId".to_string(), turn_id.clone());
    }
    if let Some(status) = fragment_object.get("status") {
        result.insert("status".to_string(), status.clone());
    }
    Ok(Value::Object(result))
}

fn op_recovered_outcome(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let recovered = input.get("recovered").filter(|value| !value.is_null());
    let delivery_turn_truthy = input
        .get("deliveryTurnId")
        .is_some_and(js_truthy);
    let interrupted_reason = "OpenBot restarted before this delivery reached a confirmed terminal state.";
    let Some(recovered) = recovered else {
        return Ok(json!({
            "markRunning": Value::Null,
            "terminal": "interrupted",
            "reason": interrupted_reason,
        }));
    };
    let object = object_of(recovered)?;
    let turn_id = object.get("turnId").cloned().unwrap_or(Value::Null);
    let status = object.get("status").and_then(Value::as_str).unwrap_or("");
    let mark_running = if delivery_turn_truthy {
        Value::Null
    } else {
        turn_id
    };
    if status == "completed" {
        Ok(json!({
            "markRunning": mark_running,
            "terminal": "completed",
            "reason": Value::Null,
        }))
    } else if status == "failed" {
        Ok(json!({
            "markRunning": mark_running,
            "terminal": "failed",
            "reason": "The recovered Codex turn failed.",
        }))
    } else {
        Ok(json!({
            "markRunning": mark_running,
            "terminal": "interrupted",
            "reason": interrupted_reason,
        }))
    }
}

fn op_target_pick(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agents = array_field(input, "agents")?;
    let agent_id = text_field(input, "agentId")?;
    let index = agents.iter().position(|agent| {
        agent.get("id").and_then(Value::as_str) == Some(agent_id)
    });
    let hook_thread = input.get("hookThreadId");
    let thread_id = match hook_thread {
        Some(Value::String(value)) => Value::String(value.clone()),
        Some(Value::Null) | None => match index.and_then(|position| agents.get(position)) {
            Some(agent) => match agent.get("threadId") {
                Some(Value::String(value)) => Value::String(value.clone()),
                _ => Value::Null,
            },
            None => Value::Null,
        },
        Some(other) => other.clone(),
    };
    Ok(json!({
        "index": index.map_or(-1, |value| value as i64),
        "threadId": thread_id,
    }))
}

fn op_reconcile_cut(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let terminal = input
        .get("recovered")
        .and_then(|recovered| recovered.get("terminal"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let target = input.get("target");
    let streaming = target
        .and_then(|target| target.get("streaming"))
        .and_then(Value::as_array);
    let cut = terminal == "interrupted"
        && streaming.is_some_and(|messages| {
            messages.iter().any(|message| {
                message.get("author").and_then(Value::as_str) == Some("assistant")
                    && message
                        .get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|text| text.chars().any(|ch| !is_js_space(ch)))
            })
        });
    let target_object = target.and_then(Value::as_object);
    let same_thread = target_object.is_some_and(|target| {
        let agent_thread = target
            .get("agent")
            .and_then(Value::as_object)
            .and_then(|agent| agent.get("threadId"));
        target.get("threadId") == agent_thread
    });
    let has_turn = target_object
        .and_then(|target| target.get("turnId"))
        .is_some_and(js_truthy);
    let stopped_candidate = !cut && terminal == "interrupted" && has_turn && same_thread;
    Ok(json!({
        "cut": cut,
        "stoppedCandidate": stopped_candidate,
    }))
}

fn op_reconcile_deliveries(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let delivery_id = text_field(input, "deliveryId")?;
    let ended = bool_field(input, "ended")?;
    let target = input.get("target").filter(|value| !value.is_null());
    let own_chat = ended
        && target.and_then(Value::as_object).is_some_and(|target| {
            let agent_thread = target
                .get("agent")
                .and_then(Value::as_object)
                .and_then(|agent| agent.get("threadId"));
            target.get("threadId") == agent_thread
        });
    let mut ids: Vec<String> = vec![delivery_id.to_string()];
    let target_turn = target
        .and_then(|target| target.get("turnId"))
        .filter(|value| js_truthy(value));
    if ended && target_turn.is_some() {
        let turn_delivery_ids = array_field(input, "turnDeliveryIds")?;
        for item in turn_delivery_ids {
            if let Some(id) = item.as_str() {
                push_unique(&mut ids, id);
            }
        }
        let batch = array_field(input, "batch")?;
        for entry in batch {
            let status = entry.get("status").and_then(Value::as_str);
            if matches!(status, Some("starting") | Some("running"))
                && let Some(id) = entry.get("id").and_then(Value::as_str)
            {
                push_unique(&mut ids, id);
            }
        }
    }
    Ok(json!({
        "ownChat": own_chat,
        "deliveryIds": ids,
    }))
}

fn push_unique(ids: &mut Vec<String>, id: &str) {
    if !ids.iter().any(|seen| seen == id) {
        ids.push(id.to_string());
    }
}

fn op_reconcile_terminal(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let recovered = input.get("recovered").and_then(Value::as_object);
    let cut = optional_bool(input, "cut").unwrap_or(false);
    let has_continuation = optional_bool(input, "hasContinuation").unwrap_or(false);
    let stopped = optional_bool(input, "stopped").unwrap_or(false);
    if cut && !has_continuation {
        return Ok(json!({
            "terminal": "failed",
            "reasonKind": "answerCutOff",
            "reason": Value::Null,
        }));
    }
    if stopped {
        return Ok(json!({
            "terminal": "failed",
            "reasonKind": "stopped",
            "reason": Value::Null,
        }));
    }
    Ok(json!({
        "terminal": recovered
            .and_then(|item| item.get("terminal"))
            .cloned()
            .unwrap_or(Value::String("interrupted".to_string())),
        "reasonKind": "recovered",
        "reason": recovered
            .and_then(|item| item.get("reason"))
            .cloned()
            .unwrap_or(Value::Null),
    }))
}

fn op_requeue_plan(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let delivery_ids = string_list(input, "deliveryIds")?;
    let continuation = bool_field(input, "continuation")?;
    let turn_id = input.get("turnId");
    let turn_truthy = turn_id.is_some_and(js_truthy);
    let terminal = text_field(input, "terminal")?;
    let has_target = bool_field(input, "target")?;
    let retries = optional_string_set(input, "retries")?;
    let mut actions = Vec::with_capacity(delivery_ids.len());
    for id in delivery_ids {
        let (kind, routine) = if continuation && turn_truthy {
            ("plan", false)
        } else if terminal == "interrupted" && has_target {
            ("restart", retries.contains(&id))
        } else {
            ("terminal", false)
        };
        actions.push(json!({"id": id, "kind": kind, "routine": routine}));
    }
    Ok(Value::Array(actions))
}

fn op_reconcile_messages(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let streaming = array_field(input, "streaming")?;
    let terminal = text_field(input, "terminal")?;
    let streaming_count = streaming.len();
    let mut changed_messages: Vec<Value> = Vec::with_capacity(streaming.len() + 1);
    for message in streaming {
        let mut changed = message.clone();
        if let Some(object) = changed.as_object_mut() {
            object.insert("status".to_string(), Value::String(terminal.to_string()));
        }
        changed_messages.push(changed);
    }
    let continuation_line = match input.get("continuation").and_then(Value::as_object) {
        Some(continuation) => {
            let turn_id = continuation
                .get("turnId")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let mut line = Map::new();
            line.insert(
                "id".to_string(),
                Value::String(format!("{turn_id}:plan-continuation")),
            );
            line.insert("author".to_string(), Value::String("system".to_string()));
            line.insert("source".to_string(), Value::String("system".to_string()));
            line.insert("status".to_string(), Value::String("completed".to_string()));
            line.insert(
                "createdAt".to_string(),
                continuation.get("createdAt").cloned().unwrap_or(Value::Null),
            );
            line.insert(
                "itemType".to_string(),
                continuation.get("itemType").cloned().unwrap_or(Value::Null),
            );
            line.insert(
                "text".to_string(),
                continuation.get("text").cloned().unwrap_or(Value::Null),
            );
            let value = Value::Object(line);
            changed_messages.push(value.clone());
            value
        }
        None => Value::Null,
    };
    Ok(json!({
        "changedMessages": changed_messages,
        "continuationLine": continuation_line,
        "streamingCount": streaming_count,
    }))
}

fn op_merge_messages(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let messages = array_field(input, "messages")?;
    let changed = array_field(input, "changed")?;
    let mut changed_by_id: HashMap<String, Value> = HashMap::new();
    for message in changed {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            changed_by_id.insert(id.to_string(), message.clone());
        }
    }
    let mut merged: Vec<Value> = Vec::with_capacity(messages.len() + 1);
    for message in messages {
        let replacement = message
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| changed_by_id.get(id));
        merged.push(replacement.cloned().unwrap_or_else(|| message.clone()));
    }
    if let Some(append) = input.get("append")
        && js_truthy(append)
    {
        merged.push(append.clone());
    }
    Ok(Value::Array(merged))
}

fn op_recover_turn(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let messages = array_field(input, "messages")?;
    let turn_id = input.get("turnId");
    let turn_active = turn_id.is_some_and(js_truthy);
    let uncertain_detail = input
        .get("uncertainDetail")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut changed_messages: Vec<Value> = Vec::with_capacity(messages.len());
    let mut payment_lost_flags: Vec<Value> = Vec::with_capacity(messages.len());
    let mut mark_interrupted_flags: Vec<Value> = Vec::with_capacity(messages.len());
    let mut included_flags: Vec<Value> = Vec::with_capacity(messages.len());
    for message in messages {
        let mut changed = message.clone();
        let mut payment_lost = false;
        let mut mark_interrupted = false;
        if let Some(object) = changed.as_object_mut() {
            let resolution_null = object
                .get("questionPrompt")
                .and_then(Value::as_object)
                .is_some_and(|prompt| matches!(prompt.get("resolution"), Some(Value::Null)));
            if resolution_null {
                if let Some(Value::Object(prompt)) = object.get_mut("questionPrompt") {
                    let mut resolution = Map::new();
                    resolution.insert("status".to_string(), Value::String("expired".to_string()));
                    prompt.insert("resolution".to_string(), Value::Object(resolution));
                }
                let pending = object
                    .get("uiBlock")
                    .and_then(Value::as_object)
                    .and_then(|block| block.get("state"))
                    .and_then(Value::as_object)
                    .and_then(|state| state.get("status"))
                    .and_then(Value::as_str)
                    == Some("pending");
                if pending && let Some(Value::Object(block)) = object.get_mut("uiBlock") {
                    let mut state = Map::new();
                    state.insert("status".to_string(), Value::String("expired".to_string()));
                    block.insert("state".to_string(), Value::Object(state));
                }
            }
            let sending = object
                .get("nearPayment")
                .and_then(Value::as_object)
                .and_then(|payment| payment.get("state"))
                .and_then(Value::as_str)
                == Some("sending");
            if sending {
                payment_lost = true;
                if let Some(Value::Object(payment)) = object.get_mut("nearPayment") {
                    payment.insert("state".to_string(), Value::String("uncertain".to_string()));
                    payment.insert(
                        "detail".to_string(),
                        Value::String(uncertain_detail.clone()),
                    );
                }
            }
            if turn_active
                && object.get("turnId") == turn_id
                && object.get("status").and_then(Value::as_str) == Some("streaming")
            {
                object.insert("status".to_string(), Value::String("interrupted".to_string()));
                mark_interrupted = true;
            }
            let resolution_expired = object
                .get("questionPrompt")
                .and_then(|prompt| prompt.get("resolution"))
                .and_then(|resolution| resolution.get("status"))
                .and_then(Value::as_str)
                == Some("expired");
            let status_interrupted = object.get("status").and_then(Value::as_str) == Some("interrupted");
            included_flags.push(Value::Bool(
                payment_lost || resolution_expired || status_interrupted,
            ));
        } else {
            included_flags.push(Value::Bool(false));
        }
        payment_lost_flags.push(Value::Bool(payment_lost));
        mark_interrupted_flags.push(Value::Bool(mark_interrupted));
        changed_messages.push(changed);
    }
    let running = array_field(input, "runningTurns")?;
    let stale = match turn_id {
        Some(Value::String(current)) => running
            .iter()
            .filter_map(Value::as_str)
            .any(|candidate| candidate != current.as_str()),
        Some(Value::Null) | None => !running.is_empty(),
        Some(other) => running.iter().any(|candidate| candidate != other),
    };
    Ok(json!({
        "messages": changed_messages,
        "paymentLost": payment_lost_flags,
        "markInterrupted": mark_interrupted_flags,
        "included": included_flags,
        "stale": stale,
    }))
}

fn op_search_wait(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let failed = optional_bool(input, "failed").unwrap_or(false);
    let ready = optional_bool(input, "ready").unwrap_or(false);
    let retry_ms = input.get("retryMs").and_then(Value::as_f64).unwrap_or(1_000.0);
    let elapsed_ms = input.get("elapsedMs").and_then(Value::as_f64).unwrap_or(0.0);
    let (wait_ms, next_retry_ms) = if failed {
        (retry_ms, (retry_ms * 2.0).min(300_000.0))
    } else if !ready {
        (elapsed_ms.ceil().max(25.0), 1_000.0)
    } else {
        (0.0, 1_000.0)
    };
    Ok(json!({
        "waitMs": wait_ms,
        "nextRetryMs": next_retry_ms,
        "done": !failed && ready,
    }))
}

fn op_refresh_publish(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let live = bool_field(input, "live")?;
    let changed = bool_field(input, "changed")?;
    Ok(Value::Bool(!live || changed))
}

fn op_backfill_sessions(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let sessions = array_field(input, "sessions")?;
    let imports = array_field(input, "imports")?;
    if imports.len() != sessions.len() {
        return Err(invalid());
    }
    let active_external = input.get("activeExternalSessionId");
    let mut picks = Vec::new();
    for (index, session) in sessions.iter().enumerate() {
        let object = session.as_object().ok_or_else(invalid)?;
        let state = object
            .get("state")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let updated_at = object
            .get("updatedAt")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let provider = object
            .get("provider")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let external_session_id = object
            .get("externalSessionId")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        if state == "inactive" {
            let imported = imports[index].as_object();
            let imported_state = imported
                .and_then(|record| record.get("state"))
                .and_then(Value::as_str);
            let imported_updated = imported
                .and_then(|record| record.get("updatedAt"))
                .and_then(Value::as_str);
            let needs_read = match (imported_state, imported_updated) {
                (Some("complete"), Some(updated)) => updated < updated_at,
                _ => true,
            };
            if !needs_read {
                continue;
            }
        }
        let active = matches!(active_external, Some(Value::String(value)) if value.as_str() == external_session_id);
        picks.push(json!({
            "index": index,
            "historyKey": format!("{provider}:{external_session_id}"),
            "active": active,
        }));
    }
    Ok(Value::Array(picks))
}

fn entry_flag(entries: &[Value], key: &str) -> bool {
    entries.iter().any(|entry| entry.get(key).and_then(Value::as_bool) == Some(true))
}

fn op_unreadable_history(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let entries = array_field(input, "entries")?;
    let unreadable = entry_flag(entries, "lineTooLong")
        || entry_flag(entries, "codexMissing")
        || entry_flag(entries, "missingPi");
    Ok(Value::Bool(unreadable))
}

fn op_backfill_failure(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let inactive = bool_field(input, "inactive")?;
    let entries = array_field(input, "entries")?;
    let unreadable = entry_flag(entries, "lineTooLong")
        || entry_flag(entries, "codexMissing")
        || entry_flag(entries, "missingPi");
    let timeout = entry_flag(entries, "timeout");
    let missing = entry_flag(entries, "codexMissing") || entry_flag(entries, "missingPi");
    let codex_pending = entry_flag(entries, "codexPending");
    Ok(json!({
        "addUnreadable": inactive || unreadable,
        "warnTimeout": timeout,
        "emitPending": !timeout && !missing && !codex_pending,
    }))
}

fn bool_at(values: &[Value], index: usize) -> Result<bool, String> {
    values
        .get(index)
        .and_then(Value::as_bool)
        .ok_or_else(invalid)
}

fn task_flags_value(task: Option<&Value>, agent_id: Option<&str>) -> Value {
    let Some(object) = task.and_then(Value::as_object) else {
        return json!({
            "present": false,
            "open": false,
            "closed": false,
            "sameAgent": false,
            "started": false,
            "side": false,
            "person": false,
            "startedAgent": false,
            "branch": false,
            "routine": false,
        });
    };
    let open = matches!(object.get("closedAt"), Some(Value::Null));
    let closed = !open;
    let same_agent = agent_id.is_some_and(|id| {
        object.get("agentId").and_then(Value::as_str) == Some(id)
    });
    let origin = object.get("origin").and_then(Value::as_str);
    let routine_null = matches!(object.get("routineId"), Some(Value::Null));
    let branch_null = matches!(object.get("branch"), Some(Value::Null));
    let started = origin == Some("agent") && routine_null && branch_null;
    let side = same_agent && origin == Some("user") && routine_null;
    let branch = object.get("branch").is_some_and(js_truthy);
    let routine = match object.get("routineId") {
        Some(Value::Null) | None => false,
        Some(_) => true,
    };
    json!({
        "present": true,
        "open": open,
        "closed": closed,
        "sameAgent": same_agent,
        "started": started,
        "side": side,
        "person": side,
        "startedAgent": same_agent && started,
        "branch": branch,
        "routine": routine,
    })
}

fn op_task_flags(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agent_id = input.get("agentId").and_then(Value::as_str);
    Ok(task_flags_value(input.get("task"), agent_id))
}

fn op_task_access(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agent_id = text_field(input, "agentId")?;
    let open = bool_field(input, "open")?;
    let Some(task) = input.get("task").and_then(Value::as_object) else {
        return Ok(Value::String("missing".to_string()));
    };
    if task.get("agentId").and_then(Value::as_str) != Some(agent_id) {
        return Ok(Value::String("missing".to_string()));
    }
    if open && !matches!(task.get("closedAt"), Some(Value::Null)) {
        return Ok(Value::String("archived".to_string()));
    }
    Ok(Value::String("ok".to_string()))
}

fn op_rename_title(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let text = text_field(input, "text")?;
    let limit = usize_field(input, "limit")?;
    let trimmed = js_trim(text);
    if trimmed.is_empty() || utf16_len(trimmed) > limit {
        return Ok(json!({"ok": false, "title": ""}));
    }
    Ok(json!({"ok": true, "title": trimmed}))
}

fn op_normalize_title(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let text = text_field(input, "text")?;
    let limit = usize_field(input, "limit")?;
    Ok(Value::String(normalized_task_title(text, limit)?))
}

fn op_branch_title(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let source_title = input.get("sourceTitle");
    let messages = array_field(input, "messages")?;
    let titles = array_field(input, "titles")?;
    let limit = input.get("limit").and_then(Value::as_f64).ok_or_else(invalid)?;
    let limit_usize = input.get("limit").and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()).ok_or_else(invalid)?;
    let fallback = text_field(input, "fallback")?;
    let title = match source_title {
        Some(Value::String(source)) => branch_title_numbered(source, titles, limit)?,
        Some(Value::Null) | None => {
            let text = messages
                .iter()
                .rev()
                .find(|message| message.get("author").and_then(Value::as_str) == Some("user"))
                .and_then(|message| message.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let title = normalized_task_title(text, limit_usize)?;
            if title.is_empty() {
                fallback.to_string()
            } else {
                title
            }
        }
        Some(_) => return Err(invalid()),
    };
    Ok(Value::String(title))
}

fn branch_source_error() -> Value {
    json!({"error": true, "threadId": "", "title": Value::Null, "running": false})
}

fn op_branch_source(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = input.get("taskId");
    let lane_active = bool_field(input, "laneActive")?;
    let is_main = matches!(task_id, Some(Value::Null) | None);
    if is_main {
        let main_thread = input
            .get("mainThreadId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let Some(main_thread) = main_thread else {
            return Ok(branch_source_error());
        };
        let running = input.get("snapshot").and_then(Value::as_object).is_some_and(|snapshot| {
            let same_thread = snapshot.get("threadId").and_then(Value::as_str) == Some(main_thread);
            let active_not_null = !matches!(snapshot.get("activeTurnId"), Some(Value::Null));
            same_thread && active_not_null
        });
        return Ok(json!({
            "error": false,
            "threadId": main_thread,
            "title": Value::Null,
            "running": running,
        }));
    }
    let Some(task) = input.get("task").and_then(Value::as_object) else {
        return Ok(branch_source_error());
    };
    if task.get("agentId").and_then(Value::as_str) != Some(agent_id) {
        return Ok(branch_source_error());
    }
    let thread_id = task.get("threadId").and_then(Value::as_str).ok_or_else(invalid)?;
    let raw_title = task.get("title").and_then(Value::as_str);
    let title = if task.get("branch").is_some_and(js_truthy)
        && task.get("titleSource").and_then(Value::as_str) == Some("auto")
    {
        raw_title.map_or(Value::Null, |value| Value::String(strip_branch_number(value)))
    } else {
        raw_title.map_or(Value::Null, |value| Value::String(value.to_string()))
    };
    let execution_active = input.get("executionActive").is_some_and(js_truthy);
    let running = execution_active || lane_active;
    Ok(json!({
        "error": false,
        "threadId": thread_id,
        "title": title,
        "running": running,
    }))
}

fn op_branch_files(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let messages = array_field(input, "messages")?;
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let Some(object) = message.as_object() else {
            return Err(invalid());
        };
        match object.get("attachments") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) => out.extend(items.iter().cloned()),
            Some(_) => return Err(invalid()),
        }
        if let Some(voice) = object.get("voiceRecording")
            && js_truthy(voice)
        {
            out.push(voice.clone());
        }
    }
    Ok(Value::Array(out))
}

fn op_routine_thread(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let existing = input.get("existing").filter(|value| !value.is_null());
    let text = text_field(input, "text")?;
    let title_limit = usize_field(input, "titleLimit")?;
    let open_limit = usize_field(input, "openLimit")?;
    let open_count = usize_field(input, "openCount")?;
    let title = normalized_task_title(text, title_limit)?;
    if let Some(task) = existing {
        let object = object_of(task)?;
        let is_open = matches!(object.get("closedAt"), Some(Value::Null));
        if !is_open && open_count >= open_limit {
            return Ok(json!({"action": "none", "reopen": false, "retitle": false, "title": ""}));
        }
        let current_title = object.get("title").and_then(Value::as_str).unwrap_or("");
        let title_source = object.get("titleSource").and_then(Value::as_str).unwrap_or("");
        let retitle = !title.is_empty() && current_title != title && title_source != "user";
        Ok(json!({
            "action": "existing",
            "reopen": !is_open,
            "retitle": retitle,
            "title": title,
        }))
    } else {
        if open_count >= open_limit {
            return Ok(json!({"action": "none", "reopen": false, "retitle": false, "title": ""}));
        }
        if title.is_empty() {
            return Ok(json!({"action": "none", "reopen": false, "retitle": false, "title": ""}));
        }
        Ok(json!({
            "action": "create",
            "reopen": false,
            "retitle": false,
            "title": title,
        }))
    }
}

fn op_admission(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let open = array_field(input, "open")?;
    let finished = array_field(input, "finished")?;
    let held = array_field(input, "held")?;
    let user_written = array_field(input, "userWritten")?;
    let limit = usize_field(input, "limit")?;
    let unfinished_limit = usize_field(input, "unfinishedLimit")?;
    let open_count = usize_field(input, "openCount")?;
    let starting = bool_field(input, "starting")?;
    let running = bool_field(input, "running")?;
    let reopening = bool_field(input, "reopening")?;
    let mut unfinished = 0usize;
    let mut idle: Vec<(String, String, usize)> = Vec::new();
    for (index, row) in open.iter().enumerate() {
        let object = row.as_object().ok_or_else(invalid)?;
        if object.get("routineId").is_some_and(|value| !value.is_null()) {
            continue;
        }
        let done = bool_at(finished, index)?;
        if !done {
            unfinished += 1;
        } else if starting
            && object.get("origin").and_then(Value::as_str) == Some("agent")
            && object.get("branch").is_none_or(Value::is_null)
            && held.get(index).and_then(Value::as_bool) == Some(false)
            && user_written.get(index).and_then(Value::as_bool) == Some(false)
        {
            let updated = object.get("updatedAt").and_then(Value::as_str).ok_or_else(invalid)?;
            let task_id = object.get("taskId").and_then(Value::as_str).ok_or_else(invalid)?;
            idle.push((updated.to_string(), task_id.to_string(), index));
        }
    }
    if !running && unfinished >= unfinished_limit {
        return Ok(json!({"action": "unfinished", "archive": []}));
    }
    if !starting {
        let action = if reopening && open_count >= limit {
            "full"
        } else if reopening {
            "reopen"
        } else {
            "message"
        };
        return Ok(json!({"action": action, "archive": []}));
    }
    let places = (open.len() + 2).saturating_sub(limit);
    idle.sort_by(|left, right| left.0.cmp(&right.0));
    let archive: Vec<usize> = idle.into_iter().take(places).map(|(_, _, index)| index).collect();
    if open.len() - archive.len() >= limit {
        return Ok(json!({"action": "full", "archive": []}));
    }
    Ok(json!({"action": "start", "archive": archive}))
}

fn op_dispatch_enqueue(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agent_id = text_field(input, "agentId")?;
    let starting = bool_field(input, "starting")?;
    let task_id = text_field(input, "taskId")?;
    let text = text_field(input, "text")?;
    let key = text_field(input, "key")?;
    let mut out = Map::new();
    out.insert(
        "sender".to_string(),
        json!({"kind": "agent", "agentId": agent_id}),
    );
    if let Some(requester_ids) = input.get("requesterIds") {
        out.insert("requesterIds".to_string(), requester_ids.clone());
    }
    out.insert("taskId".to_string(), Value::String(task_id.to_string()));
    if starting {
        let held = input
            .get("heldRequestIds")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        out.insert("heldRequestIds".to_string(), held);
    }
    out.insert(
        "recipientAgentIds".to_string(),
        Value::Array(vec![Value::String(agent_id.to_string())]),
    );
    out.insert("text".to_string(), Value::String(text.to_string()));
    out.insert("replyToMessageId".to_string(), Value::Null);
    out.insert("idempotencyKey".to_string(), Value::String(key.to_string()));
    Ok(Value::Object(out))
}

fn op_report_enqueue(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let agent_id = text_field(input, "agentId")?;
    let task_id = text_field(input, "taskId")?;
    let requester_ids = input.get("requesterIds").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    let held_request_ids = input.get("heldRequestIds").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    let text = text_field(input, "text")?;
    let key = text_field(input, "key")?;
    Ok(json!({
        "sender": {"kind": "agent", "agentId": agent_id},
        "requesterIds": requester_ids,
        "senderTaskId": task_id,
        "heldRequestIds": held_request_ids,
        "recipientAgentIds": [agent_id],
        "text": text,
        "replyToMessageId": Value::Null,
        "expectsReply": false,
        "idempotencyKey": key,
    }))
}

fn op_public_tasks(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let preview = usize_field(input, "preview")?;
    let title_limit = usize_field(input, "titleLimit")?;
    let awaited = array_field(input, "awaited")?;
    let tasks = array_field(input, "tasks")?;
    let active_turns = array_field(input, "activeTurnIds")?;
    let branch_sources = array_field(input, "branchSources")?;
    if active_turns.len() != tasks.len() || branch_sources.len() != tasks.len() {
        return Err(invalid());
    }
    let main_thread_id = input.get("mainThreadId").and_then(Value::as_str);
    let mut replies: HashMap<String, Vec<Value>> = HashMap::new();
    for reply in awaited {
        if let Some(task_id) = reply.get("taskId").and_then(Value::as_str) {
            replies.entry(task_id.to_string()).or_default().push(json!({
                "messageId": reply.get("messageId").cloned().unwrap_or(Value::Null),
                "recipientAgentId": reply.get("recipientAgentId").cloned().unwrap_or(Value::Null),
                "status": reply.get("status").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    struct WorkEntry {
        active: bool,
        queue: Vec<Value>,
        queued_messages: Vec<Value>,
    }
    let work: Option<HashMap<String, WorkEntry>> = match input.get("work") {
        None | Some(Value::Null) => None,
        Some(Value::Array(entries)) => {
            let mut map = HashMap::new();
            for entry in entries {
                let pair = entry.as_array().ok_or_else(invalid)?;
                if pair.len() < 2 {
                    return Err(invalid());
                }
                let task_id = pair[0].as_str().ok_or_else(invalid)?.to_string();
                let object = pair[1].as_object().ok_or_else(invalid)?;
                let active = object.get("active").and_then(Value::as_bool) == Some(true);
                let queue = match object.get("queue") {
                    Some(Value::Array(items)) => items.clone(),
                    _ => Vec::new(),
                };
                let queued_messages = match object.get("queuedMessages") {
                    Some(Value::Array(items)) => items.clone(),
                    _ => Vec::new(),
                };
                map.insert(
                    task_id,
                    WorkEntry {
                        active,
                        queue,
                        queued_messages,
                    },
                );
            }
            Some(map)
        }
        _ => return Err(invalid()),
    };
    let mut items = Vec::with_capacity(tasks.len());
    for (index, row) in tasks.iter().enumerate() {
        let task = row.as_object().ok_or_else(invalid)?;
        let id = task.get("taskId").and_then(Value::as_str).ok_or_else(invalid)?;
        let closed = task.get("closedAt").is_some_and(|value| !value.is_null());
        let entry = work.as_ref().and_then(|map| map.get(id));
        let turn: Option<&str> = if closed {
            None
        } else {
            active_turns[index].as_str()
        };
        let mut queued: Vec<Value> = Vec::new();
        if !closed && let Some(entry) = entry {
            for message in &entry.queued_messages {
                let text = message.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
                let expanded = expand_attachments(text);
                queued.push(json!({
                    "deliveryId": message.get("deliveryId").cloned().unwrap_or(Value::Null),
                    "createdAt": message.get("createdAt").cloned().unwrap_or(Value::Null),
                    "text": slice_utf16(&expanded, preview)?,
                }));
            }
        }
        let state = if closed {
            "closed"
        } else if turn.is_some() || entry.is_some_and(|item| item.active) {
            "running"
        } else if queued.is_empty() {
            "idle"
        } else {
            "queued"
        };
        let awaited_replies = if closed {
            Vec::new()
        } else {
            replies.remove(id).unwrap_or_default()
        };
        let error = if task.get("outcome").and_then(Value::as_str) == Some("failed") {
            task.get("error")
                .and_then(Value::as_str)
                .map_or(Value::Null, |value| Value::String(value.to_string()))
        } else {
            Value::Null
        };
        let title = task.get("title").and_then(Value::as_str).ok_or_else(invalid)?;
        let fitted_title = fit_title(title, title_limit)?;
        let branch = match task.get("branch") {
            Some(branch) if js_truthy(branch) => {
                let branch = branch.as_object().ok_or_else(invalid)?;
                let source_thread = branch
                    .get("sourceThreadId")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let source_message = branch.get("sourceMessageId").cloned().unwrap_or(Value::Null);
                let through_message = branch.get("throughMessageId").cloned().unwrap_or(Value::Null);
                if main_thread_id == Some(source_thread) {
                    json!({
                        "sourceTaskId": Value::Null,
                        "sourceTitle": Value::Null,
                        "sourceMessageId": source_message,
                        "throughMessageId": through_message,
                    })
                } else if let Some(source_task) = branch_sources[index].as_object() {
                    let source_task_id = match source_task.get("taskId") {
                        Some(Value::String(value)) => Value::String(value.clone()),
                        _ => Value::String(source_thread.to_string()),
                    };
                    let source_title = match source_task.get("title").and_then(Value::as_str) {
                        Some(value) => Value::String(fit_title(value, title_limit)?),
                        None => Value::Null,
                    };
                    json!({
                        "sourceTaskId": source_task_id,
                        "sourceTitle": source_title,
                        "sourceMessageId": source_message,
                        "throughMessageId": through_message,
                    })
                } else {
                    json!({
                        "sourceTaskId": Value::String(source_thread.to_string()),
                        "sourceTitle": Value::Null,
                        "sourceMessageId": source_message,
                        "throughMessageId": through_message,
                    })
                }
            }
            _ => Value::Null,
        };
        let queue = if closed {
            Vec::new()
        } else {
            entry.map(|item| item.queue.clone()).unwrap_or_default()
        };
        items.push(json!({
            "id": id,
            "agentId": task.get("agentId").cloned().unwrap_or(Value::Null),
            "threadId": task.get("threadId").cloned().unwrap_or(Value::Null),
            "origin": task.get("origin").cloned().unwrap_or(Value::Null),
            "title": fitted_title,
            "state": state,
            "outcome": task.get("outcome").cloned().unwrap_or(Value::Null),
            "hold": Value::Null,
            "activeTurnId": turn.map_or(Value::Null, |value| Value::String(value.to_string())),
            "progress": Value::Null,
            "error": error,
            "queuedMessages": queued,
            "awaitedReplies": awaited_replies,
            "createdAt": task.get("createdAt").cloned().unwrap_or(Value::Null),
            "updatedAt": task.get("updatedAt").cloned().unwrap_or(Value::Null),
            "closedAt": task.get("closedAt").cloned().unwrap_or(Value::Null),
            "branch": branch,
            "routineId": task.get("routineId").cloned().unwrap_or(Value::Null),
            "queue": queue,
        }));
    }
    Ok(Value::Array(items))
}

fn op_public_hold(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let reason = input.get("reason").and_then(Value::as_str);
    let value = match reason {
        None | Some("providers-not-ready" | "provider-start") => Value::Null,
        Some("task-limit") => Value::String("task-limit".to_string()),
        Some("agent-client-changing" | "provider-cli-replaced" | "endpoint-reload") => {
            Value::String("agent-restarting".to_string())
        }
        Some("usage-limit") => Value::String("usage-limit".to_string()),
        Some("machine") => Value::String("server-busy".to_string()),
        Some("one-turn") => Value::String("one-turn".to_string()),
        Some("sign-in") => Value::String("sign-in".to_string()),
        Some(_) => Value::String("agent-busy".to_string()),
    };
    Ok(value)
}

fn cut_answer(answer: &str, limit: usize, cut_mark: &str) -> Result<String, String> {
    if utf16_len(answer) <= limit {
        Ok(answer.to_string())
    } else {
        Ok(format!("{}\n{cut_mark}", slice_utf16(answer, limit)?))
    }
}

fn op_task_report_text(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let title = text_field(input, "title")?;
    let status = input.get("status").and_then(Value::as_str).unwrap_or("");
    let cut_mark = text_field(input, "cutMark")?;
    let trimmed = input
        .get("answer")
        .and_then(Value::as_str)
        .map(js_trim);
    if let Some(trimmed) = trimmed
        && !trimmed.is_empty()
    {
        return Ok(Value::String(cut_answer(trimmed, 6_000, cut_mark)?));
    }
    let error = input.get("error").and_then(Value::as_str);
    if status == "failed"
        && let Some(error) = error.filter(|text| !text.is_empty())
    {
        return Ok(Value::String(slice_utf16(error, 500)?));
    }
    Ok(Value::String(title.to_string()))
}

fn tool_result(payload: Map<String, Value>) -> Result<Value, String> {
    let text = serde_json::to_string(&Value::Object(payload)).map_err(|_| invalid())?;
    let mut item = Map::new();
    item.insert("type".to_string(), Value::String("inputText".to_string()));
    item.insert("text".to_string(), Value::String(text));
    let mut result = Map::new();
    result.insert("success".to_string(), Value::Bool(true));
    result.insert(
        "contentItems".to_string(),
        Value::Array(vec![Value::Object(item)]),
    );
    Ok(Value::Object(result))
}

fn op_started_task_result(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let task_id = text_field(input, "taskId")?;
    let title = text_field(input, "title")?;
    let waiting = array_field(input, "waiting")?;
    let note = "The task runs in its own conversation beside this chat, and the user can follow it in its tab. When its turn ends, OpenBot sends its final answer to your main chat as a task report. Start the other independent tasks now, do the quick parts yourself, tell the user in one sentence what runs, and end your turn. Do not wait for the task or read it to check progress.";
    let note = if waiting.is_empty() {
        note.to_string()
    } else {
        let names: Vec<String> = waiting
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        format!(
            "{note} {} still wait for the result of their request: OpenBot sends them your answer to the task report as your reply. Do not send them a status or a result now.",
            names.join(", ")
        )
    };
    let mut payload = Map::new();
    payload.insert("taskId".to_string(), Value::String(task_id.to_string()));
    payload.insert("title".to_string(), Value::String(title.to_string()));
    payload.insert("note".to_string(), Value::String(note));
    tool_result(payload)
}

fn op_messaged_task_result(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let task_id = text_field(input, "taskId")?;
    let title = text_field(input, "title")?;
    let running = optional_bool(input, "running").unwrap_or(false);
    let mut payload = Map::new();
    payload.insert("taskId".to_string(), Value::String(task_id.to_string()));
    payload.insert("title".to_string(), Value::String(title.to_string()));
    payload.insert(
        "state".to_string(),
        Value::String(
            if running {
                "queued after the current turn of the task"
            } else {
                "sent"
            }
            .to_string(),
        ),
    );
    payload.insert(
        "note".to_string(),
        Value::String(
            "The task answers in its own conversation, and OpenBot sends that answer to your main chat as a task report. Continue with other work or end your turn."
                .to_string(),
        ),
    );
    tool_result(payload)
}

fn op_task_pages(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let main_thread_id = text_field(input, "mainThreadId")?;
    let task_thread_id = text_field(input, "taskThreadId")?;
    let main_messages = array_field(input, "mainMessages")?;
    let task_messages = array_field(input, "taskMessages")?;
    let mut main_ids: HashSet<String> = HashSet::new();
    for message in main_messages {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            main_ids.insert(id.to_string());
        }
    }
    for message in task_messages {
        if !message.is_object() || message.get("text").and_then(Value::as_str).is_none() {
            return Err(invalid());
        }
    }
    let mut start = 0usize;
    for (index, message) in task_messages.iter().enumerate() {
        if matches!(
            message.get("author").and_then(Value::as_str),
            Some("user") | Some("agent")
        ) {
            start = index + 1;
        }
    }
    let mut order: Vec<&str> = Vec::new();
    let mut chosen: Vec<usize> = Vec::new();
    for (index, message) in task_messages.iter().enumerate().skip(start) {
        if visual_reply(message).is_none() {
            continue;
        }
        let text = message.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
        if let Some(position) = order.iter().position(|seen| *seen == text) {
            chosen[position] = index;
        } else {
            order.push(text);
            chosen.push(index);
        }
    }
    let mut candidates = Vec::new();
    for index in chosen {
        let Some(message) = task_messages.get(index) else {
            continue;
        };
        let Some((attachment, _height)) = visual_reply(message) else {
            continue;
        };
        let attachment_id = attachment
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let text = message.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
        let message_id = message.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        let id = visual_reply_message_id(main_thread_id, task_thread_id, message_id)?;
        if main_ids.contains(&id) {
            continue;
        }
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id));
        entry.insert(
            "attachmentId".to_string(),
            Value::String(attachment_id.to_string()),
        );
        entry.insert("text".to_string(), Value::String(text.to_string()));
        if let Some(item_type) = message.get("itemType") {
            entry.insert("itemType".to_string(), item_type.clone());
        }
        candidates.push(Value::Object(entry));
    }
    Ok(Value::Array(candidates))
}

fn op_archive_page(request: &Value) -> Result<Value, String> {
    let input = object_of(request)?;
    let rows = array_field(input, "rows")?;
    let limit = usize_field(input, "limit")?;
    let has_more = rows.len() > limit;
    let selected: Vec<Value> = rows.iter().take(limit).cloned().collect();
    Ok(json!({"rows": selected, "hasMore": has_more}))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let suffix = op.strip_prefix("orchestrationFlow.").ok_or_else(invalid)?;
    let value = match suffix {
        "threadsPlan" => op_threads_plan(&request)?,
        "orphanProvider" => op_orphan_provider(&request)?,
        "orphanAgent" => op_orphan_agent(&request)?,
        "orphanOwnChat" => op_orphan_own_chat(&request)?,
        "fromPerson" => op_from_person(&request)?,
        "personTurnRest" => op_person_turn_rest(&request)?,
        "hasAgentAnswer" => op_has_agent_answer(&request)?,
        "reconcilePrepare" => op_reconcile_prepare(&request)?,
        "historyFragment" => op_history_fragment(&request)?,
        "recoveredOutcome" => op_recovered_outcome(&request)?,
        "targetPick" => op_target_pick(&request)?,
        "reconcileCut" => op_reconcile_cut(&request)?,
        "reconcileDeliveries" => op_reconcile_deliveries(&request)?,
        "reconcileTerminal" => op_reconcile_terminal(&request)?,
        "requeuePlan" => op_requeue_plan(&request)?,
        "reconcileMessages" => op_reconcile_messages(&request)?,
        "mergeMessages" => op_merge_messages(&request)?,
        "recoverTurn" => op_recover_turn(&request)?,
        "searchWait" => op_search_wait(&request)?,
        "refreshPublish" => op_refresh_publish(&request)?,
        "backfillSessions" => op_backfill_sessions(&request)?,
        "unreadableHistory" => op_unreadable_history(&request)?,
        "backfillFailure" => op_backfill_failure(&request)?,
        "taskFlags" => op_task_flags(&request)?,
        "taskAccess" => op_task_access(&request)?,
        "renameTitle" => op_rename_title(&request)?,
        "normalizeTitle" => op_normalize_title(&request)?,
        "branchTitle" => op_branch_title(&request)?,
        "branchSource" => op_branch_source(&request)?,
        "branchFiles" => op_branch_files(&request)?,
        "routineThread" => op_routine_thread(&request)?,
        "admission" => op_admission(&request)?,
        "dispatchEnqueue" => op_dispatch_enqueue(&request)?,
        "reportEnqueue" => op_report_enqueue(&request)?,
        "publicTasks" => op_public_tasks(&request)?,
        "publicHold" => op_public_hold(&request)?,
        "taskReportText" => op_task_report_text(&request)?,
        "startedTaskResult" => op_started_task_result(&request)?,
        "messagedTaskResult" => op_messaged_task_result(&request)?,
        "taskPages" => op_task_pages(&request)?,
        "archivePage" => op_archive_page(&request)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
