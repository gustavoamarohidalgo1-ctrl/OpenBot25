use super::{
    PreparedMessage, content_blocks, emit_record_all, field_str, history_fragments,
    is_interrupt_marker_text, is_local_command_text, is_no_response_placeholder,
    is_task_notification_text, message_text_of, message_thinking_of, pick_field, required_number,
    required_string, string_or_null, timestamp_ms,
};
use serde_json::{Map, Value, json};

pub(super) fn parse(line: &str) -> Option<Value> {
    let mut value: Value = serde_json::from_str(line).ok()?;
    field_str(&value, "uuid")?;
    if !matches!(
        field_str(&value, "type"),
        Some("user" | "assistant" | "system" | "progress" | "attachment")
    ) {
        return None;
    }
    value.as_object_mut()?.retain(|key, _| {
        matches!(
            key.as_str(),
            "uuid"
                | "type"
                | "parentUuid"
                | "timestamp"
                | "parentToolUseId"
                | "parent_tool_use_id"
                | "parentAgentId"
                | "parent_agent_id"
                | "sessionId"
                | "session_id"
                | "isSidechain"
                | "isMeta"
                | "teamName"
                | "subtype"
                | "compactMetadata"
                | "origin"
                | "message"
        )
    });
    Some(value)
}

fn read_line(record: &Map<String, Value>) -> Result<Option<Value>, String> {
    let line = record
        .get("line")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    Ok(parse(line))
}

fn is_summary(text: &str) -> bool {
    text.starts_with(
        "This session is being continued from a previous conversation that ran out of context.",
    )
}

fn marker_space(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

fn interrupted(text: &str) -> bool {
    is_interrupt_marker_text(text.trim_matches(marker_space))
}

fn ends_step(message: &Value) -> bool {
    content_blocks(message).is_some_and(|blocks| {
        blocks.iter().any(|block| {
            field_str(block, "type") == Some("tool_use")
                && field_str(block, "id").is_some_and(|id| !id.is_empty())
                && field_str(block, "name").is_some_and(|name| !name.is_empty())
        })
    })
}

pub(super) fn has_tool_result(message: &Value) -> bool {
    content_blocks(message).is_some_and(|blocks| {
        blocks
            .iter()
            .any(|block| field_str(block, "type") == Some("tool_result"))
    })
}

pub(super) fn before_thinking(message: &Value) -> String {
    let Some(blocks) = content_blocks(message) else {
        return String::new();
    };
    let Some(boundary) = blocks
        .iter()
        .position(|block| field_str(block, "type") == Some("thinking"))
    else {
        return String::new();
    };
    let text = |block: &Value| field_str(block, "type") == Some("text");
    let before: Vec<_> = blocks[..boundary]
        .iter()
        .filter(|block| text(block))
        .filter_map(|block| field_str(block, "text"))
        .collect();
    if before.is_empty() {
        return String::new();
    }
    let mut prefix = before.join("\n");
    if blocks[boundary + 1..]
        .iter()
        .any(|block| text(block) && field_str(block, "text").is_some())
    {
        prefix.push('\n');
    }
    prefix
}

fn prepare_message(
    entry: &Value,
    sequence: usize,
    no_response: &str,
) -> Result<PreparedMessage, String> {
    let object = entry
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let message = &entry["message"];
    let text = message_text_of(message);
    let thinking = message_thinking_of(message);
    let started_at = field_str(entry, "timestamp")
        .and_then(timestamp_ms)
        .map(|millis| Value::from(millis as f64 / 1000.0))
        .unwrap_or_else(|| Value::from(sequence));
    Ok(PreparedMessage {
        entry_type: required_string(object, "type")?,
        uuid: required_string(object, "uuid")?,
        started_at,
        before_thinking: if thinking.is_empty() {
            String::new()
        } else {
            before_thinking(message)
        },
        ends_step: ends_step(message),
        is_placeholder: is_no_response_placeholder(message, no_response),
        is_compaction: is_summary(&text),
        is_interrupt: interrupted(&text),
        is_task_notification: is_task_notification_text(&text),
        is_local_command: is_local_command_text(text.trim_start()),
        text,
        thinking,
    })
}

pub(super) fn session_history(record: &Map<String, Value>) -> Result<Value, String> {
    let messages = record
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let include_items = record
        .get("includeItems")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let no_response = required_string(record, "noResponseText")?;
    let prepared = messages
        .iter()
        .enumerate()
        .map(|(sequence, message)| prepare_message(message, sequence, &no_response))
        .collect::<Result<Vec<_>, _>>()?;
    history_fragments(&prepared, include_items)
}

pub(super) fn index_params(parsed: &Value, offset: Value, length: Value, visible: bool) -> Value {
    let text = |key: &str| string_or_null(parsed.get(key));
    let either = |first: &str, second: &str| {
        field_str(parsed, first)
            .or_else(|| field_str(parsed, second))
            .map_or(Value::Null, |s| Value::String(s.to_string()))
    };
    let metadata = parsed
        .get("compactMetadata")
        .filter(|value| value.is_object())
        .map_or(Value::Null, |value| Value::String(value.to_string()));
    json!([
        field_str(parsed, "uuid").unwrap_or(""),
        field_str(parsed, "type").unwrap_or(""),
        offset,
        length,
        text("parentUuid"),
        text("timestamp"),
        either("sessionId", "session_id"),
        either("parentToolUseId", "parent_tool_use_id"),
        text("parentAgentId"),
        i32::from(parsed["isSidechain"].as_bool() == Some(true)),
        i32::from(parsed["isMeta"].as_bool() == Some(true)),
        text("teamName"),
        text("subtype"),
        metadata,
        i32::from(visible)
    ])
}

pub(super) fn index_record(record: &Map<String, Value>) -> Result<Value, String> {
    let Some(parsed) = read_line(record)? else {
        return Ok(json!({"params": null}));
    };
    let visible = if field_str(&parsed, "type") == Some("user") {
        let message = &parsed["message"];
        let text = message_text_of(message);
        !text.is_empty() && !interrupted(&text) && !is_summary(&text) && !has_tool_result(message)
    } else {
        false
    };
    let params = index_params(
        &parsed,
        required_number(record, "offset")?,
        required_number(record, "byteLength")?,
        visible,
    );
    Ok(json!({"params": params}))
}

pub(super) fn final_answer(record: &Map<String, Value>) -> Result<Value, String> {
    let mut answer = string_or_null(record.get("finalAnswerUuid"));
    if let Some(entry) = read_line(record)?
        && field_str(&entry, "type") == Some("assistant")
        && !is_no_response_placeholder(
            &entry["message"],
            &required_string(record, "noResponseText")?,
        )
    {
        let message = &entry["message"];
        let text = message_text_of(message);
        let thinking = !message_thinking_of(message).is_empty();
        let prefix = if thinking {
            before_thinking(message)
        } else {
            String::new()
        };
        if ends_step(message) {
            answer = Value::Null;
        } else if text.encode_utf16().count() > prefix.encode_utf16().count() {
            answer = entry["uuid"].clone();
        } else if thinking {
            answer = Value::Null;
        }
    }
    Ok(json!({"finalAnswerUuid": answer}))
}

pub(super) fn emit(mut request: Value) -> Result<Value, String> {
    let record = request
        .as_object_mut()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let Some(mut entry) = read_line(record)? else {
        return Ok(json!({"plan": null}));
    };
    if !matches!(
        field_str(&entry, "type"),
        Some("user" | "assistant" | "system")
    ) {
        return Ok(json!({"plan": null}));
    }
    let object = entry
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let session = pick_field(object, "sessionId", "session_id")
        .and_then(Value::as_str)
        .or_else(|| record.get("rowSessionId").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let run_id = entry
        .get("origin")
        .filter(|origin| field_str(origin, "kind") == Some("task-notification"))
        .and_then(|origin| field_str(origin, "runId"))
        .filter(|id| !id.is_empty())
        .map_or(Value::Null, |id| Value::String(id.to_string()));
    let is_first = record.get("seq") == record.get("startSeq");
    let is_final = record.get("finalAnswerUuid") == entry.get("uuid");
    record.insert("isFirst".to_string(), Value::Bool(is_first));
    record.insert("isFinalAnswer".to_string(), Value::Bool(is_final));
    record.insert("sessionId".to_string(), Value::String(session));
    record.insert("taskRunId".to_string(), run_id);
    for key in ["type", "uuid", "message"] {
        record.insert(key.to_string(), entry[key].take());
    }
    Ok(json!({"plan": emit_record_all(record)?}))
}

fn preserved_ops(ids: &[&str], anchor: &str) -> Vec<Value> {
    if ids.is_empty() || anchor.is_empty() {
        return Vec::new();
    }
    let mut ops = Vec::with_capacity(ids.len() + 1);
    let mut parent = anchor;
    for &id in ids {
        ops.push(json!({"op": "setParent", "parent": parent, "id": id}));
        parent = id;
    }
    ops.push(json!({"op": "rewrite", "parent": parent, "anchor": anchor, "firstId": ids[0]}));
    ops
}

fn segment_ops(head: &str, anchor: &str, tail: &str) -> Vec<Value> {
    if head.is_empty() || anchor.is_empty() || tail.is_empty() {
        return Vec::new();
    }
    vec![
        json!({"op": "setParent", "parent": anchor, "id": head}),
        json!({"op": "rewrite", "parent": tail, "anchor": anchor, "firstId": head}),
    ]
}

pub(super) fn selection(record: &Map<String, Value>) -> Result<Value, String> {
    let metadata = required_string(record, "metadata")?;
    let Ok(metadata) = serde_json::from_str::<Value>(&metadata) else {
        return Ok(json!({"checks": [], "ops": []}));
    };
    let preserved = &metadata["preservedMessages"];
    if let Some(values) = preserved["uuids"].as_array() {
        let ids: Vec<_> = values.iter().filter_map(Value::as_str).collect();
        let ops = preserved_ops(&ids, field_str(preserved, "anchorUuid").unwrap_or(""));
        return Ok(json!({"checks": ids, "ops": ops}));
    }
    let segment = &metadata["preservedSegment"];
    let head = field_str(segment, "headUuid").unwrap_or("");
    let anchor = field_str(segment, "anchorUuid").unwrap_or("");
    let tail = field_str(segment, "tailUuid").unwrap_or("");
    let ops = segment_ops(head, anchor, tail);
    Ok(json!({"checks": [head], "ops": ops}))
}

pub(super) fn selected_ops(record: &Map<String, Value>) -> Vec<Value> {
    let text = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
    match text("kind") {
        "preserved" => {
            let ids: Vec<_> = record
                .get("ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if record
                .get("existsFlags")
                .and_then(Value::as_array)
                .is_some_and(|flags| {
                    flags.len() == ids.len()
                        && flags.iter().all(|flag| flag.as_bool() == Some(true))
                })
            {
                return preserved_ops(&ids, text("anchor"));
            }
            Vec::new()
        }
        "segment" if record.get("existsHead").and_then(Value::as_bool) == Some(true) => {
            segment_ops(text("head"), text("anchor"), text("tail"))
        }
        _ => Vec::new(),
    }
}
