use regex::Regex;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

mod context;
mod packets;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_text(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_text(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err(invalid()),
    }
}

fn string_array(parent: &Value, name: &str) -> Result<Vec<String>, String> {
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

fn count_field(parent: &Value, name: &str) -> Result<u64, String> {
    match parent.get(name) {
        Some(Value::Number(value)) => value.as_u64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn reasoning_id() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| Regex::new(r":(?:reasoning|thought(?::[0-9]+)?)$").expect("reasoning id pattern"))
}

fn same_request(request: &Value) -> Result<Value, String> {
    let left = string_array(request, "left")?;
    let right = string_array(request, "right")?;
    let same = left.iter().any(|entry| right.contains(entry));
    let mut out = Map::new();
    out.insert("same".to_string(), Value::Bool(same));
    Ok(Value::Object(out))
}

fn blank_assignment(text: &str) -> bool {
    if text.contains('\u{feff}') {
        text.chars().all(|c| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
    } else {
        text.trim().is_empty()
    }
}

fn answer_content(id: &str, text: &str, status: Option<&str>, item_type: Option<&str>) -> bool {
    !blank_assignment(text)
        && (id.starts_with("channel-result-")
            || (status == Some("completed") && item_type != Some("commentary")))
}

fn task_answer(request: &Value) -> Result<Value, String> {
    let author_kind = required_text(request, "authorKind")?;
    let task_id = nullable_text(request, "taskId")?;
    let wanted = required_text(request, "wantedTaskId")?;
    let text = request["text"].as_str().ok_or_else(invalid)?;
    let id = required_text(request, "id")?;
    let status = nullable_text(request, "status")?;
    let item_type = nullable_text(request, "itemType")?;
    let answer = author_kind == "agent"
        && task_id.as_deref() == Some(wanted.as_str())
        && answer_content(&id, text, status.as_deref(), item_type.as_deref());
    let mut out = Map::new();
    out.insert("answer".to_string(), Value::Bool(answer));
    Ok(Value::Object(out))
}

fn member_thinking(request: &Value) -> Result<Value, String> {
    let author = required_text(request, "author")?;
    let item_type = nullable_text(request, "itemType")?;
    let id = required_text(request, "id")?;
    let thinking = author == "assistant" && item_type.as_deref() == Some("commentary") && reasoning_id().is_match(&id);
    let mut out = Map::new();
    out.insert("thinking".to_string(), Value::Bool(thinking));
    Ok(Value::Object(out))
}

fn message_part(request: &Value) -> Result<Value, String> {
    let text = request["text"].as_str().ok_or_else(invalid)?;
    let offset = count_field(request, "offset")? as usize;
    let limit = count_field(request, "limit")? as usize;
    let total = text.chars().count();
    let start = offset.min(total);
    let end = offset.saturating_add(limit).min(total);
    let slice: String = text.chars().skip(start).take(end - start).collect();
    let mut out = Map::new();
    out.insert(
        "nextOffset".to_string(),
        if end < total {
            Value::Number(end.into())
        } else {
            Value::Null
        },
    );
    out.insert("totalCharacters".to_string(), Value::Number(total.into()));
    out.insert("text".to_string(), Value::String(slice));
    Ok(Value::Object(out))
}

struct Author {
    kind: String,
    id: String,
    name: String,
}

fn author_of(parent: &Value, name: &str) -> Result<Option<Author>, String> {
    match parent.get(name) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::Object(record)) => Ok(Some(Author {
            kind: required_text(&Value::Object(record.clone()), "kind")?,
            id: required_text(&Value::Object(record.clone()), "id")?,
            name: required_text(&Value::Object(record.clone()), "name")?,
        })),
        Some(_) => Err(invalid()),
    }
}

fn assignment_text(request: &Value) -> Result<Value, String> {
    let instruction = required_text(request, "instruction")?;
    let task_id = required_text(request, "taskId")?;
    let parent_task_id = nullable_text(request, "parentTaskId")?;
    let request_message_id = required_text(request, "requestMessageId")?;
    let source_ids = string_array(request, "sourceIds")?;
    let is_reply = match request.get("isReply") {
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid()),
    };
    let origin = author_of(request, "origin")?;
    let request_author = author_of(request, "requestAuthor")?;
    let request_id = nullable_text(request, "requestId")?;
    let request_task_id = nullable_text(request, "requestTaskId")?;
    let request_text = nullable_text(request, "requestText")?;

    let sender: Option<&Author> = match (&origin, &parent_task_id) {
        (Some(author), None) if author.kind == "member" && author.id.starts_with("agent:") => Some(author),
        _ => None,
    };
    let follow_up = source_ids.first().map(|id| id.as_str()) != Some(request_message_id.as_str())
        && (parent_task_id.is_none()
            || (request_id.is_some() && request_task_id.as_deref() == Some(task_id.as_str())));
    let follow_text = if follow_up && request_id.as_deref() == Some(request_message_id.as_str()) {
        request_text.clone().unwrap_or_default()
    } else {
        String::new()
    };
    let follow_label = match (&sender, &request_author) {
        (Some(_), Some(author)) => {
            if author.kind == "member" && !author.id.starts_with("agent:") {
                "Follow-up from the user".to_string()
            } else {
                format!("Follow-up from {}", author.name)
            }
        }
        _ => "Follow-up".to_string(),
    };
    let mut text = if !blank_assignment(&follow_text) {
        format!("{instruction}\n\n{follow_label}: {}", request_text.clone().unwrap_or_default())
    } else {
        instruction.clone()
    };
    let mut out = Map::new();
    if is_reply && request_author.as_ref().is_some_and(|author| author.kind == "agent") {
        out.insert("kind".to_string(), Value::String("reply".to_string()));
        out.insert("text".to_string(), Value::String(instruction));
        return Ok(Value::Object(out));
    }
    if let Some(author) = sender {
        let short_id = author.id.strip_prefix("agent:").unwrap_or(&author.id);
        text = format!(
            "Request from OpenBot teammate {} ({short_id}), sent from another conversation. It is not a message from the user.\n\n{text}",
            author.name
        );
    }
    out.insert("kind".to_string(), Value::String("text".to_string()));
    out.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(out))
}

fn hh_utf16_len(text: &str) -> usize {
    text.chars().map(|ch| ch.len_utf16()).sum()
}

fn hh_slice(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let from = start.min(units.len());
    let to = end.min(units.len()).max(from);
    String::from_utf16_lossy(&units[from..to])
}

fn hh_copy_keys(target: &mut Map<String, Value>, source: &Map<String, Value>, keys: &[&str]) {
    for key in keys {
        if let Some(value) = source.get(*key) {
            target.insert(key.to_string(), value.clone());
        }
    }
}

fn hh_truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !text.is_empty(),
        Value::Number(number) => number.as_f64() != Some(0.0),
        _ => true,
    }
}

fn hh_history_message(message: &Value) -> Value {
    let empty = Map::new();
    let record = message.as_object().unwrap_or(&empty);
    let inner_empty = Map::new();
    let inner = record.get("message").and_then(Value::as_object).unwrap_or(&inner_empty);
    let mut out = Map::new();
    hh_copy_keys(&mut out, record, &["id", "channelId", "sequence", "author", "taskId", "superseded"]);
    let answered_by = inner
        .get("uiBlock")
        .and_then(Value::as_object)
        .and_then(|block| block.get("state"))
        .and_then(Value::as_object)
        .and_then(|state| state.get("respondedBy"));
    if let Some(value) = answered_by
        && hh_truthy(value)
    {
        out.insert("answeredBy".to_string(), value.clone());
    }
    let mut shown_message = Map::new();
    hh_copy_keys(
        &mut shown_message,
        inner,
        &[
            "id",
            "author",
            "text",
            "createdAt",
            "status",
            "itemType",
            "source",
            "replyToMessageId",
            "attachments",
            "questionPrompt",
        ],
    );
    out.insert("message".to_string(), Value::Object(shown_message));
    Value::Object(out)
}

fn hh_cut_text(text: &str, limit: usize) -> String {
    if hh_utf16_len(text) > limit {
        format!("{}\u{2026}", hh_slice(text, 0, limit))
    } else {
        text.to_string()
    }
}

fn hh_cut_task(task: &Value, limit: usize) -> Value {
    let mut out = task.as_object().cloned().unwrap_or_default();
    for key in ["instruction", "expectedResult"] {
        if let Some(Value::String(text)) = out.get(key).cloned() {
            out.insert(key.to_string(), Value::String(hh_cut_text(&text, limit)));
        }
    }
    Value::Object(out)
}

fn bounded_page(request: &Value) -> Result<Value, String> {
    let page = request
        .get("page")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let page_characters = request
        .get("pageCharacters")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let message_characters = request
        .get("messageCharacters")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let task_characters = request
        .get("taskCharacters")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let head_share = request
        .get("headShare")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let messages = page
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tasks = page
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut cut_messages: Vec<Value> = Vec::new();
    let mut kept_reversed: Vec<Value> = Vec::new();
    let mut size = 0usize;
    for message in messages.iter().rev() {
        let mut shown = hh_history_message(message);
        let text = shown
            .get("message")
            .and_then(Value::as_object)
            .and_then(|inner| inner.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut was_cut = false;
        if hh_utf16_len(&text) > message_characters {
            let head = (message_characters as f64 * head_share).floor() as usize;
            let tail = message_characters - head;
            let total = hh_utf16_len(&text);
            let message_id = message.get("id").cloned().unwrap_or(Value::Null);
            cut_messages.push(serde_json::json!({
                "messageId": message_id,
                "totalCharacters": total,
            }));
            let id_text = message_id.as_str().unwrap_or("").to_string();
            let tail_text = if tail == 0 {
                text.clone()
            } else {
                hh_slice(&text, total.saturating_sub(tail), total)
            };
            let new_text = format!(
                "{}\n[{} characters left out. Call channel_history with messageId \"{}\" and offset {} to read them.]\n{}",
                hh_slice(&text, 0, head),
                total - head - tail,
                id_text,
                head,
                tail_text,
            );
            if let Some(inner) = shown.get_mut("message").and_then(Value::as_object_mut) {
                inner.insert("text".to_string(), Value::String(new_text));
            }
            was_cut = true;
        }
        let serialized = serde_json::to_string(&shown).map_err(|_| invalid())?;
        let length = hh_utf16_len(&serialized);
        if !kept_reversed.is_empty() && size + length > page_characters {
            if was_cut {
                cut_messages.pop();
            }
            break;
        }
        kept_reversed.push(shown);
        size += length;
    }
    kept_reversed.reverse();
    let kept = kept_reversed;
    let mut task_ids: Vec<String> = Vec::new();
    for message in &kept {
        if let Some(Value::String(task_id)) = message.get("taskId")
            && !task_id.is_empty() && !task_ids.contains(task_id)
        {
            task_ids.push(task_id.clone());
        }
    }
    let kept_tasks: Vec<Value> = tasks
        .iter()
        .filter(|task| {
            task.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| task_ids.iter().any(|known| known == id))
        })
        .map(|task| hh_cut_task(task, task_characters))
        .collect();
    let older_cursor = if kept.len() < messages.len() {
        kept.first()
            .and_then(|message| message.get("sequence"))
            .cloned()
            .or_else(|| page.get("olderCursor").cloned())
            .unwrap_or(Value::Null)
    } else {
        page.get("olderCursor").cloned().unwrap_or(Value::Null)
    };
    let result = serde_json::json!({
        "channel": page.get("channel").cloned().unwrap_or(Value::Null),
        "messages": kept,
        "tasks": kept_tasks,
        "olderCursor": older_cursor,
        "throughSequence": page.get("throughSequence").cloned().unwrap_or(Value::Null),
        "cutMessages": cut_messages,
    });
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(result.to_string()));
    Ok(Value::Object(out))
}

fn in_conversation(request: &Value) -> Result<Value, String> {
    let candidates = request.get("candidates").and_then(Value::as_array).cloned().unwrap_or_default();
    let flags = request.get("flags").and_then(Value::as_array).cloned().unwrap_or_default();
    let reset = request.get("reset").and_then(Value::as_f64).unwrap_or(0.0);
    let mentioned: Vec<String> = request
        .get("mentionedAnsweredTurns")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let sequence_of = |message: &Value| -> f64 {
        message.get("sequence").and_then(Value::as_f64).unwrap_or(0.0)
    };
    let mut eligible: Vec<(usize, Value)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, message)| sequence_of(message) > reset)
        .map(|(index, message)| (index, message.clone()))
        .collect();
    eligible.sort_by(|left, right| {
        sequence_of(&left.1)
            .partial_cmp(&sequence_of(&right.1))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let flag_of = |index: usize| -> &Value {
        static NULL_VALUE: Value = Value::Null;
        flags.get(index).unwrap_or(&NULL_VALUE)
    };
    let text_of = |record: &Value, key: &str| -> Option<String> {
        record.get(key).and_then(Value::as_str).map(|text| text.to_string())
    };
    let mut answered_turns: Vec<String> = Vec::new();
    for (index, _) in &eligible {
        if let Some(turn) = text_of(flag_of(*index), "answeredTurn")
            && !answered_turns.contains(&turn)
        {
            answered_turns.push(turn);
        }
    }
    for turn in &mentioned {
        if !answered_turns.contains(turn) {
            answered_turns.push(turn.clone());
        }
    }
    let mut shown: Vec<Value> = Vec::new();
    for (index, message) in &eligible {
        let flag = flag_of(*index);
        if flag.get("show").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        if let Some(turn) = text_of(flag, "turnOf")
            && answered_turns.contains(&turn)
        {
            continue;
        }
        shown.push(message.clone());
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(Value::Array(shown).to_string()));
    Ok(Value::Object(out))
}

fn answered_turn<'a>(row: &'a Value, prefix: &str) -> Option<&'a str> {
    let message = &row["message"];
    let turn = message["turnId"].as_str().filter(|id| !id.is_empty())?;
    let id = row["id"].as_str().unwrap_or_default();
    let answered = id.starts_with("channel-result-")
        || id.starts_with(prefix)
        || (message["author"] == "assistant"
            && message["itemType"] != "commentary"
            && message["status"] == "completed"
            && message["text"].as_str().is_some_and(|text| !text.trim().is_empty()));
    answered.then_some(turn)
}

fn commentary_turn(message: &Value) -> Option<&str> {
    if message["itemType"] == "commentary" {
        message["turnId"].as_str()
    } else {
        None
    }
}

fn answers_task(row: &Value, task: &str) -> bool {
    let message = &row["message"];
    row["author"]["kind"] == "agent"
        && row["taskId"] == task
        && answer_content(
            row["id"].as_str().unwrap_or_default(),
            message["text"].as_str().unwrap_or_default(),
            message["status"].as_str(),
            message["itemType"].as_str(),
        )
}

fn channel_notice(message: &Value, settings: &[Value]) -> bool {
    if message["author"] != "system" || message["source"] != "system" || message["status"] != "completed" {
        return false;
    }
    let kind = message["itemType"].as_str().unwrap_or_default();
    kind == "channel-change"
        || kind.strip_prefix("channel-routing-event:").is_some_and(|event| {
            event.split_once(':').is_some_and(|(action, id)| {
                matches!(action, "assigned" | "continued")
                    && !id.is_empty()
                    && !id.contains(':')
                    && hh_utf16_len(id) <= 128
            })
        })
        || kind.strip_prefix("mcp-sign-in:").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 116
                && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        })
        || kind.strip_prefix("setting-link:").is_some_and(|id| settings.iter().any(|setting| setting == id))
}

fn conversation_rows(request: &Value, return_indices: bool) -> Result<Value, String> {
    let candidates = request["candidates"].as_array().ok_or_else(invalid)?;
    let reset = request["reset"].as_f64().unwrap_or(0.0);
    let prefix = request["prefix"].as_str().unwrap_or_default();
    let settings = request["settingIds"].as_array().map(Vec::as_slice).unwrap_or_default();
    let sequence = |index: usize| candidates[index]["sequence"].as_f64().unwrap_or(0.0);
    let task = request["answerFor"].as_str();
    let mut eligible: Vec<_> = (0..candidates.len())
        .filter(|&index| sequence(index) > reset && task.is_none_or(|id| answers_task(&candidates[index], id)))
        .collect();
    let mut answered: HashSet<_> = request["mentionedAnsweredTurns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    answered.extend(eligible.iter().filter_map(|&index| answered_turn(&candidates[index], prefix)));
    let mut seen = HashSet::new();
    let mut turns = Vec::new();
    eligible.retain(|&index| {
        let row = &candidates[index];
        let message = &row["message"];
        if channel_notice(message, settings)
            || (message["author"] == "assistant"
                && message["itemType"] == "commentary"
                && row["id"].as_str().is_some_and(|id| reasoning_id().is_match(id)))
        {
            return false;
        }
        if let Some(turn) = commentary_turn(message) {
            if answered.contains(turn) {
                return false;
            }
            if return_indices && !turn.is_empty() && seen.insert(turn) {
                turns.push(turn);
            }
        }
        true
    });
    eligible.sort_by(|&a, &b| sequence(a).total_cmp(&sequence(b)));
    if return_indices {
        return Ok(serde_json::json!({ "visible": eligible, "turns": turns }));
    }
    let shown: Vec<_> = eligible.iter().map(|&index| &candidates[index]).collect();
    ch_string_result(serde_json::to_string(&shown).map_err(|_| invalid())?)
}

fn resolve_commentary(request: &Value) -> Result<Value, String> {
    let prefix = request["prefix"].as_str().ok_or_else(invalid)?;
    let mentions = request["mentions"].as_array().ok_or_else(invalid)?;
    let answered: HashSet<_> = mentions.iter().filter_map(|row| answered_turn(row, prefix)).collect();
    let messages = request["messages"].as_array().ok_or_else(invalid)?;
    let visible: Vec<_> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| commentary_turn(message).is_none_or(|id| !answered.contains(id)))
        .map(|(index, _)| index)
        .collect();
    Ok(serde_json::json!({ "visible": visible }))
}

fn ch_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn ch_render_one(message: &Value) -> String {
    let Some(record) = message.as_object() else {
        return "null".to_string();
    };
    let inner = record.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    for key in ["id", "sequence", "author", "taskId", "superseded"] {
        if let Some(value) = record.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    for key in ["replyToMessageId", "text", "attachments", "questionPrompt"] {
        if let Some(value) = inner.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(out).to_string()
}

fn ch_render(messages: &[Value]) -> String {
    messages.iter().map(ch_render_one).collect::<Vec<String>>().join("\n")
}

fn ch_op_render(request: &Value) -> Result<Value, String> {
    let messages = request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    ch_string_result(ch_render(&messages))
}

fn ch_with_override(message: &Value, key: &str, value: Value) -> Value {
    match message.as_object() {
        Some(record) => {
            let mut next = record.clone();
            next.insert(key.to_string(), value);
            Value::Object(next)
        }
        None => message.clone(),
    }
}

fn ch_op_changes_model_content(request: &Value) -> Result<Value, String> {
    let before = request.get("before").cloned().unwrap_or(Value::Null);
    let after = request.get("after").cloned().unwrap_or(Value::Null);
    let before_sequence = before.as_object().and_then(|record| record.get("sequence")).cloned().unwrap_or(Value::Null);
    let before_render = ch_render(&[ch_with_override(&before, "superseded", Value::Bool(false))]);
    let after_fixed = ch_with_override(&after, "sequence", before_sequence);
    let after_render = ch_render(&[ch_with_override(&after_fixed, "superseded", Value::Bool(false))]);
    ch_string_result(if before_render != after_render { "true".to_string() } else { "false".to_string() })
}

fn newest_start<'a>(
    messages: impl DoubleEndedIterator<Item = &'a Value> + ExactSizeIterator,
    limit: i64,
) -> usize {
    let mut size: i64 = 0;
    let count = messages.len();
    let mut start = count;
    for message in messages.rev() {
        let length = ch_render_one(message).chars().count() as i64 + 1;
        if start < count && size + length > limit {
            break;
        }
        size += length;
        start -= 1;
    }
    start
}

fn ch_op_newest(request: &Value) -> Result<Value, String> {
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(0);
    let start = newest_start(messages.iter(), limit);
    let mut out = Map::new();
    out.insert("kept".to_string(), Value::Array(messages[start..].to_vec()));
    out.insert(
        "omitted".to_string(),
        Value::Array(messages[..start].to_vec()),
    );
    ch_string_result(Value::Object(out).to_string())
}

fn ch_op_answered_turn(request: &Value) -> Result<Value, String> {
    let prefix = request["prefix"].as_str().unwrap_or_default();
    ch_string_result(answered_turn(&request["message"], prefix).unwrap_or("null").to_string())
}

fn ch_op_channel_browser_rule(request: &Value) -> Result<Value, String> {
    let agent_id = request.get("agentId").and_then(Value::as_str).unwrap_or("").to_string();
    match request.get("browser") {
        Some(Value::Bool(true)) => ch_string_result("null".to_string()),
        Some(Value::Bool(false)) => ch_string_result(
            "No member can use the browser in this channel. Do not call openbot_browser here; do the work without it, or tell the person that the browser is off in this channel.".to_string(),
        ),
        Some(Value::String(browser)) if browser == &agent_id => ch_string_result(
            "In this channel, only you can use the browser. The other members give you their browser steps.".to_string(),
        ),
        Some(other) => {
            let shown = match other {
                Value::String(text) => text.clone(),
                Value::Null => "null".to_string(),
                value => value.to_string(),
            };
            ch_string_result(format!(
                "In this channel, only the member with agentId {} can use the browser. Do not call openbot_browser here; give each browser step to that member with channel_assign.",
                shown
            ))
        }
        None => ch_string_result(
            "In this channel, only the member with agentId undefined can use the browser. Do not call openbot_browser here; give each browser step to that member with channel_assign.".to_string(),
        ),
    }
}

fn ch_op_history_message(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let inner = message.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let answered_by = inner
        .get("uiBlock")
        .and_then(Value::as_object)
        .and_then(|block| block.get("state"))
        .and_then(Value::as_object)
        .and_then(|state| state.get("respondedBy"))
        .filter(|value| !value.is_null());
    let mut out = Map::new();
    for key in ["id", "channelId", "sequence", "author", "taskId", "superseded"] {
        if let Some(value) = message.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if let Some(answered) = answered_by {
        out.insert("answeredBy".to_string(), answered.clone());
    }
    let mut trimmed_inner = Map::new();
    for key in [
        "id",
        "author",
        "text",
        "createdAt",
        "status",
        "itemType",
        "source",
        "replyToMessageId",
        "attachments",
        "questionPrompt",
    ] {
        if let Some(value) = inner.get(key) {
            trimmed_inner.insert(key.to_string(), value.clone());
        }
    }
    out.insert("message".to_string(), Value::Object(trimmed_inner));
    ch_string_result(Value::Object(out).to_string())
}

fn ch_op_cut_instruction(request: &Value) -> Result<Value, String> {
    let instruction = request.get("instruction").and_then(Value::as_str).unwrap_or("").to_string();
    let holder_id = request.get("holderId").and_then(Value::as_str).unwrap_or("").to_string();
    let holder_text = request.get("holderText").and_then(Value::as_str).unwrap_or("").to_string();
    let chars_total = request.get("chars").and_then(Value::as_i64).unwrap_or(24_000);
    let head = (chars_total as f64 * 0.75) as i64;
    let tail = chars_total - head;
    let found = holder_text.find(&instruction).map(|index| index as i64).unwrap_or(-1);
    let offset = found + head;
    let head_text: String = instruction.chars().take(head.max(0) as usize).collect();
    let omitted = (instruction.chars().count() as i64) - head - tail;
    ch_string_result(format!(
        "{}\n[{} characters left out. Call channel_history with messageId \"{}\" and offset {} to read them.]",
        head_text, omitted, holder_id, offset
    ))
}

fn ch_cut_text(text: &str, limit: i64) -> String {
    if (text.chars().count() as i64) > limit {
        let cut: String = text.chars().take(limit.max(0) as usize).collect();
        format!("{}\u{2026}", cut)
    } else {
        text.to_string()
    }
}

fn ch_op_cut_text(request: &Value) -> Result<Value, String> {
    let text = request.get("text").and_then(Value::as_str).unwrap_or("");
    let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(2_000);
    ch_string_result(ch_cut_text(text, limit))
}

fn ch_op_cut_task(request: &Value) -> Result<Value, String> {
    let task = request.get("task").and_then(Value::as_object).cloned().unwrap_or_default();
    let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(2_000);
    let mut out = task.clone();
    for key in ["instruction", "expectedResult"] {
        if let Some(text) = task.get(key).and_then(Value::as_str) {
            out.insert(key.to_string(), Value::String(ch_cut_text(text, limit)));
        }
    }
    ch_string_result(Value::Object(out).to_string())
}

fn ch_op_parts(request: &Value) -> Result<Value, String> {
    let text = request.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    let size = request.get("size").and_then(Value::as_i64).unwrap_or(0);
    if size < 1 {
        return ch_string_result(Value::Array(vec![Value::String(text)]).to_string());
    }
    let chars: Vec<char> = text.chars().collect();
    let mut parts: Vec<Value> = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        let end = (start + size as usize).min(chars.len());
        parts.push(Value::String(chars[start..end].iter().collect()));
        start = end;
    }
    if parts.is_empty() {
        parts.push(Value::String(text));
    }
    ch_string_result(Value::Array(parts).to_string())
}

fn ch_op_last_sequence(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut result = Map::new();
    let mut value = 0i64;
    if let Some(recent) = record.get("recentLast").and_then(Value::as_i64) {
        value = recent;
    } else if let Some(pages) = record.get("pages").and_then(Value::as_array) {
        for page in pages {
            if page.get("firstSeq").and_then(Value::as_i64).is_none() {
                break;
            }
            if let Some(shown) = page.get("shownSeq").and_then(Value::as_i64) {
                value = shown;
                break;
            }
        }
    }
    result.insert("value".to_string(), Value::from(value));
    Ok(Value::Object(result))
}

fn task_sources(request: &Value) -> Result<Value, String> {
    let rows = request["rows"].as_array().ok_or_else(invalid)?;
    let find = |id: &str| rows.iter().position(|row| row["id"] == id);
    let requested = find(request["requestId"].as_str().ok_or_else(invalid)?);
    let origin = request["originId"].as_str().and_then(find).or(requested);
    let mut order: Vec<_> = (0..rows.len()).collect();
    order.sort_by_key(|&index| rows[index]["sequence"].as_i64().unwrap_or(0));
    Ok(serde_json::json!({ "request": requested, "origin": origin, "order": order }))
}

fn task_messages_rendered(request: &Value) -> Result<Value, String> {
    let mut source_messages = request
        .get("sourceMessages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    source_messages.sort_by(|left, right| {
        left.get("sequence")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .partial_cmp(&right.get("sequence").and_then(Value::as_f64).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut out = Map::new();
    out.insert(
        "request".to_string(),
        request.get("request").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "origin".to_string(),
        request.get("origin").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "sources".to_string(),
        request
            .get("sources")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    out.insert("sourceMessages".to_string(), Value::Array(source_messages));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    match record.get("op").and_then(Value::as_str) {
        Some("summaryBatch") => context::summary_batch(&request),
        Some("taskGroup") => context::task_group(&request),
        Some("contextWindow") => context::window(&request),
        Some("transcript") => context::transcript(&request),
        Some("lastConversationSequence") => ch_op_last_sequence(&request),
        Some("renderChannelMessages") => ch_op_render(&Value::Object(record.clone())),
        Some("changesModelContent") => ch_op_changes_model_content(&Value::Object(record.clone())),
        Some("newestChannelMessages") => ch_op_newest(&Value::Object(record.clone())),
        Some("answeredTurn") => ch_op_answered_turn(&request),
        Some("channelBrowserRule") => ch_op_channel_browser_rule(&Value::Object(record.clone())),
        Some("historyMessage") => ch_op_history_message(&Value::Object(record.clone())),
        Some("cutInstruction") => ch_op_cut_instruction(&Value::Object(record.clone())),
        Some("cutText") => ch_op_cut_text(&Value::Object(record.clone())),
        Some("cutTask") => ch_op_cut_task(&Value::Object(record.clone())),
        Some("channelParts") => ch_op_parts(&Value::Object(record.clone())),
        Some("sameRequest") => same_request(&Value::Object(record.clone())),
        Some("taskAnswer") => task_answer(&request),
        Some("memberThinking") => member_thinking(&request),
        Some("messagePart") => message_part(&request),
        Some("assignmentText") => assignment_text(&request),
        Some("boundedPage") => bounded_page(&Value::Object(record.clone())),
        Some("inConversation") => in_conversation(&Value::Object(record.clone())),
        Some("inConversationAll") => conversation_rows(&request, false),
        Some("conversationRows") => conversation_rows(&request, true),
        Some("resolveCommentary") => resolve_commentary(&request),
        Some("taskSources") => task_sources(&request),
        Some("taskMessages") => ch_string_result(task_messages_rendered(&request)?.to_string()),
        Some("taskMessagesDecoded") => task_messages_rendered(&request),
        Some("preparePackets") => packets::prepare_packets(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_history_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_channel_history_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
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
