use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(|| "invalidRequest".to_string())
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn overlay(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
}

fn pin(target: &mut Map<String, Value>, source: &Map<String, Value>, key: &str) -> Result<(), String> {
    match source.get(key) {
        Some(value) => {
            target.insert(key.to_string(), value.clone());
            Ok(())
        }
        None => Err("invalidRequest".to_string()),
    }
}

fn pin_or_remove(target: &mut Map<String, Value>, source: &Map<String, Value>, key: &str) {
    match source.get(key) {
        Some(value) => {
            target.insert(key.to_string(), value.clone());
        }
        None => {
            target.remove(key);
        }
    }
}

fn computed_turn_id(
    primary: &Map<String, Value>,
    secondary: &Map<String, Value>,
) -> Option<Value> {
    match primary.get("turnId") {
        Some(value) if !value.is_null() => Some(value.clone()),
        _ => match secondary.get("turnId") {
            Some(value) if !value.is_null() => Some(value.clone()),
            _ => None,
        },
    }
}

fn merge_values(
    existing: Option<&Value>,
    imported: Option<&Value>,
    key_of: fn(&Value) -> Result<String, String>,
) -> Result<Option<Value>, String> {
    if existing.is_none() && imported.is_none() {
        return Ok(None);
    }
    let mut entries: Vec<(String, Value)> = Vec::new();
    for value in [existing, imported].into_iter().flatten() {
        let items = value.as_array().ok_or_else(|| "invalidRequest".to_string())?;
        for item in items {
            let key = key_of(item)?;
            match entries.iter_mut().find(|(entry_key, _)| *entry_key == key) {
                Some(slot) => slot.1 = item.clone(),
                None => entries.push((key, item.clone())),
            }
        }
    }
    Ok(Some(Value::Array(
        entries.into_iter().map(|(_, value)| value).collect(),
    )))
}

fn attachment_key(item: &Value) -> Result<String, String> {
    let object = object_of(item)?;
    Ok(match object.get("id") {
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
        None => String::new(),
    })
}

fn reaction_key(item: &Value) -> Result<String, String> {
    serde_json::to_string(item).map_err(|_| "invalidRequest".to_string())
}

fn pixel_size_valid(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let trimmed = text.trim();
    let mut chars = trimmed.chars().peekable();
    let width_digits = chars.by_ref().take_while(|c| c.is_ascii_digit()).count();
    if width_digits == 0 || width_digits > 5 {
        return false;
    }
    while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
        chars.next();
    }
    match chars.next() {
        Some('×' | 'x' | 'X') => {}
        _ => return false,
    }
    while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
        chars.next();
    }
    let height_digits = chars.by_ref().take_while(|c| c.is_ascii_digit()).count();
    if height_digits == 0 || height_digits > 5 {
        return false;
    }
    while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
        chars.next();
    }
    chars.next().is_none() && width_digits > 0 && height_digits > 0
}

fn merge_image_generation(
    stored: Option<&Value>,
    update: Option<&Value>,
) -> Result<Option<Value>, String> {
    let stored_truthy = stored.is_some_and(truthy);
    let update_truthy = update.is_some_and(truthy);
    if !stored_truthy || !update_truthy {
        return Ok(match update {
            Some(value) if !value.is_null() => Some(value.clone()),
            _ => stored.cloned(),
        });
    }
    let stored_object = object_of(stored.unwrap())?;
    let update_object = object_of(update.unwrap())?;
    let mut result = update_object.clone();
    if !update_object.contains_key("prompt")
        && let Some(prompt) = stored_object.get("prompt")
    {
        result.insert("prompt".to_string(), prompt.clone());
    }
    let keep_size = pixel_size_valid(stored_object.get("resolution"))
        && !pixel_size_valid(update_object.get("resolution"));
    if keep_size {
        pin_or_remove(&mut result, stored_object, "resolution");
        pin_or_remove(&mut result, stored_object, "aspectRatio");
    }
    Ok(Some(Value::Object(result)))
}

fn kept_unsaved_overlay(
    existing: &Map<String, Value>,
    imported: &Map<String, Value>,
    image_generation: &Option<Value>,
) -> Result<Vec<(String, Value)>, String> {
    if existing.get("itemType").and_then(Value::as_str) != Some("image_generation") {
        return Ok(Vec::new());
    }
    if !matches!(
        existing.get("status").and_then(Value::as_str),
        Some("failed" | "interrupted")
    ) {
        return Ok(Vec::new());
    }
    for side in [existing, imported] {
        if let Some(value) = side.get("attachments") {
            let items = value.as_array().ok_or_else(|| "invalidRequest".to_string())?;
            if !items.is_empty() {
                return Ok(Vec::new());
            }
        }
    }
    let status = existing
        .get("status")
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut overlay = vec![("status".to_string(), status)];
    if let Some(stored) = existing.get("imageGeneration")
        && let Some(stored_object) = stored.as_object()
        && let Some(error) = stored_object.get("error")
    {
        let base = match image_generation {
            Some(value) if !value.is_null() => value.clone(),
            _ => stored.clone(),
        };
        let mut merged = object_of(&base)?.clone();
        merged.insert("error".to_string(), error.clone());
        overlay.push(("imageGeneration".to_string(), Value::Object(merged)));
    }
    Ok(overlay)
}

fn merge_replayed(existing: &Value, imported: &Value) -> Result<Value, String> {
    let existing_object = object_of(existing)?;
    let imported_object = object_of(imported)?;
    let mut result = existing_object.clone();
    overlay(&mut result, imported_object);
    let attachments = merge_values(
        existing_object.get("attachments"),
        imported_object.get("attachments"),
        attachment_key,
    )?;
    match attachments {
        Some(value) => {
            result.insert("attachments".to_string(), value);
        }
        None => {
            result.remove("attachments");
        }
    }
    let reactions = merge_values(
        existing_object.get("reactions"),
        imported_object.get("reactions"),
        reaction_key,
    )?;
    match reactions {
        Some(value) => {
            result.insert("reactions".to_string(), value);
        }
        None => {
            result.remove("reactions");
        }
    }
    if let Some(turn_id) = computed_turn_id(imported_object, existing_object) {
        result.insert("turnId".to_string(), turn_id);
    }
    for key in ["delivery", "exchange", "senderMember"] {
        if !imported_object.contains_key(key)
            && let Some(value) = existing_object.get(key)
        {
            result.insert(key.to_string(), value.clone());
        }
    }
    let merged_image = merge_image_generation(
        existing_object.get("imageGeneration"),
        imported_object.get("imageGeneration"),
    )?;
    if let Some(value) = &merged_image
        && truthy(value)
    {
        result.insert("imageGeneration".to_string(), value.clone());
    }
    pin(&mut result, existing_object, "id")?;
    pin(&mut result, existing_object, "author")?;
    pin(&mut result, existing_object, "createdAt")?;
    for (key, value) in kept_unsaved_overlay(existing_object, imported_object, &merged_image)? {
        result.insert(key, value);
    }
    Ok(Value::Object(result))
}

fn merge_live(existing: &Value, updated: &Value) -> Result<Value, String> {
    let existing_object = object_of(existing)?;
    let updated_object = object_of(updated)?;
    let mut result = existing_object.clone();
    overlay(&mut result, updated_object);
    pin(&mut result, existing_object, "id")?;
    pin(&mut result, existing_object, "author")?;
    let delivery_truthy = updated_object.get("delivery").is_some_and(truthy);
    if delivery_truthy {
        pin_or_remove(&mut result, updated_object, "createdAt");
    } else {
        pin(&mut result, existing_object, "createdAt")?;
    }
    if let Some(turn_id) = computed_turn_id(updated_object, existing_object) {
        result.insert("turnId".to_string(), turn_id);
    }
    Ok(Value::Object(result))
}

fn bool_field(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match record.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("invalidRequest".to_string()),
    }
}

fn count_field(record: &Map<String, Value>, key: &str) -> Result<u64, String> {
    match record.get(key) {
        Some(Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| "invalidRequest".to_string()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn branch(record: &Map<String, Value>) -> Result<Value, String> {
    let has_latest = bool_field(record, "hasLatest")?;
    let branch = if bool_field(record, "hasSnapshot")? {
        "snapshot"
    } else if has_latest && bool_field(record, "hasStreamed")? {
        "streamed"
    } else if bool_field(record, "hasAppended")? || bool_field(record, "hasImported")? {
        "message"
    } else if count_field(record, "changedCount")? > 0
        || count_field(record, "removedCount")? > 0
        || bool_field(record, "hasActiveTurnChange")?
    {
        "changes"
    } else {
        "none"
    };
    let mut out = Map::new();
    out.insert("branch".to_string(), Value::String(branch.to_string()));
    Ok(Value::Object(out))
}

fn null_snapshot_result() -> Value {
    let mut out = Map::new();
    out.insert("snapshot".to_string(), Value::Null);
    Value::Object(out)
}

fn snapshot_value(record: &Map<String, Value>) -> Result<Value, String> {
    if !bool_field(record, "agentIdPresent")? {
        return Ok(null_snapshot_result());
    }
    let agent_id = match record.get("agentId") {
        Some(Value::String(text)) => text.clone(),
        _ => return Ok(null_snapshot_result()),
    };
    if !bool_field(record, "threadIdPresent")? {
        return Ok(null_snapshot_result());
    }
    let thread_id = match record.get("threadId") {
        Some(value @ (Value::String(_) | Value::Null)) => value.clone(),
        _ => return Ok(null_snapshot_result()),
    };
    if !bool_field(record, "activeTurnIdPresent")? {
        return Ok(null_snapshot_result());
    }
    let active_turn_id = match record.get("activeTurnId") {
        Some(value @ (Value::String(_) | Value::Null)) => value.clone(),
        _ => return Ok(null_snapshot_result()),
    };
    if !bool_field(record, "revisionPresent")? {
        return Ok(null_snapshot_result());
    }
    let revision = match record.get("revision") {
        Some(value) if value.as_f64().is_some() => value.clone(),
        _ => return Ok(null_snapshot_result()),
    };
    if !bool_field(record, "messagesPresent")? {
        return Ok(null_snapshot_result());
    }
    let messages = record
        .get("messages")
        .ok_or_else(|| "invalidRequest".to_string())?;
    let items = messages.as_array().ok_or_else(|| "invalidRequest".to_string())?;
    if items.len() as u64 != count_field(record, "messageCount")? {
        return Ok(null_snapshot_result());
    }
    if items.iter().any(|item| item.is_null() || !item.is_object()) {
        return Ok(null_snapshot_result());
    }
    let mut snapshot = Map::new();
    snapshot.insert("agentId".to_string(), Value::String(agent_id));
    snapshot.insert("threadId".to_string(), thread_id);
    snapshot.insert("activeTurnId".to_string(), active_turn_id);
    snapshot.insert("revision".to_string(), revision);
    snapshot.insert("messages".to_string(), messages.clone());
    let mut out = Map::new();
    out.insert("snapshot".to_string(), Value::Object(snapshot));
    Ok(Value::Object(out))
}

fn assemble_event(record: &Map<String, Value>) -> Result<Value, String> {
    let record_present = bool_field(record, "recordPresent")?;
    let active_present = bool_field(record, "activeTurnIdPresent")?;
    let changed_entries = record
        .get("changedEntries")
        .ok_or_else(|| "invalidRequest".to_string())?;
    let entries = changed_entries
        .as_array()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let changed_messages: Vec<Value> = entries
        .iter()
        .filter(|item| !item.is_null())
        .cloned()
        .collect();
    let removed_present = bool_field(record, "removedRawPresent")?;
    let removed_ids: Vec<Value> = if removed_present {
        match record.get("removedRaw") {
            Some(Value::Array(items)) => items
                .iter()
                .filter(|item| item.is_string())
                .cloned()
                .collect(),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let mut out = Map::new();
    for key in ["snapshot", "appendedMessage", "streamedMessage", "importedMessage"] {
        let value = record
            .get(key)
            .ok_or_else(|| "invalidRequest".to_string())?
            .clone();
        out.insert(key.to_string(), value);
    }
    out.insert("changedEntries".to_string(), changed_entries.clone());
    out.insert(
        "changedMessages".to_string(),
        Value::Array(changed_messages),
    );
    out.insert("removedMessageIds".to_string(), Value::Array(removed_ids));
    if active_present {
        let active = record
            .get("activeTurnId")
            .ok_or_else(|| "invalidRequest".to_string())?
            .clone();
        out.insert("activeTurnId".to_string(), active);
    }
    out.insert(
        "hasActiveTurnChange".to_string(),
        Value::Bool(record_present && active_present),
    );
    Ok(Value::Object(out))
}

fn branch_event(record: &Map<String, Value>) -> Result<Value, String> {
    let has_latest = bool_field(record, "hasLatest")?;
    let event = record
        .get("event")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let present = |key: &str| !matches!(event.get(key), Some(Value::Null));
    let changed_count = event
        .get("changedMessages")
        .and_then(Value::as_array)
        .map(|items| items.len() as u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let removed_count = event
        .get("removedMessageIds")
        .and_then(Value::as_array)
        .map(|items| items.len() as u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut fields = Map::new();
    fields.insert("hasLatest".to_string(), Value::Bool(has_latest));
    fields.insert("hasSnapshot".to_string(), Value::Bool(present("snapshot")));
    fields.insert("hasStreamed".to_string(), Value::Bool(present("streamedMessage")));
    fields.insert("hasAppended".to_string(), Value::Bool(present("appendedMessage")));
    fields.insert("hasImported".to_string(), Value::Bool(present("importedMessage")));
    fields.insert("changedCount".to_string(), Value::from(changed_count));
    fields.insert("removedCount".to_string(), Value::from(removed_count));
    fields.insert(
        "hasActiveTurnChange".to_string(),
        Value::Bool(bool_field(event, "hasActiveTurnChange")?),
    );
    branch(&fields)
}

fn valid_fold_snapshot(value: &Value) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(record) = value.as_object() else {
        return false;
    };
    matches!(record.get("agentId"), Some(Value::String(_)))
        && matches!(
            record.get("threadId"),
            Some(Value::String(_)) | Some(Value::Null)
        )
        && matches!(
            record.get("activeTurnId"),
            Some(Value::String(_)) | Some(Value::Null)
        )
        && matches!(record.get("revision"), Some(Value::Number(_)))
        && record.get("messages").and_then(Value::as_array).is_some()
}

fn apply_merged_fold_event(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let branch_name = record
        .get("branch")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    let latest = record.get("latest").cloned().unwrap_or(Value::Null);
    let event = record
        .get("event")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let (active_present, active_turn_id) = match event.get("activeTurnId") {
        Some(Value::String(text)) => (true, Value::String(text.clone())),
        Some(Value::Null) => (true, Value::Null),
        _ => (false, Value::Null),
    };
    let nullable = |key: &str| match event.get(key) {
        Some(Value::Null) | None => Value::Null,
        Some(value) => value.clone(),
    };
    let mut fields = Map::new();
    fields.insert("branch".to_string(), Value::String(branch_name));
    fields.insert("latest".to_string(), latest);
    fields.insert("activeTurnPresent".to_string(), Value::Bool(active_present));
    fields.insert("activeTurnId".to_string(), active_turn_id);
    for key in [
        "snapshot",
        "streamedMessage",
        "appendedMessage",
        "importedMessage",
    ] {
        fields.insert(key.to_string(), nullable(key));
    }
    fields.insert(
        "removedIds".to_string(),
        event
            .get("removedMessageIds")
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert(
        "changedMessages".to_string(),
        event.get("changedMessages").cloned().unwrap_or(Value::Null),
    );
    let folded = tf_op_apply_fold(Value::Object(fields), FoldMerge::Compute)?;
    let mut outer = folded.as_object().cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let value = outer.remove("value").ok_or_else(|| "invalidRequest".to_string())?;
    let inner = value.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if !valid_fold_snapshot(inner.get("latest").unwrap_or(&Value::Null)) {
        return Err("invalidRequest".to_string());
    }
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn snapshot_value_record(request: &Value) -> Result<Value, String> {
    let record = request
        .get("value")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let agent_candidate = match record.get("agentId") {
        Some(value) if !value.is_null() => Some(value.clone()),
        _ => record.get("botId").cloned(),
    };
    let messages_present = record.get("messages").and_then(Value::as_array).is_some();
    let messages = if messages_present {
        request
            .get("messages")
            .cloned()
            .filter(|value| value.is_array())
            .unwrap_or_else(|| Value::Array(Vec::new()))
    } else {
        Value::Array(Vec::new())
    };
    let message_count = messages
        .as_array()
        .map(|items| items.len() as u64)
        .unwrap_or(0);
    let or_null = |key: &str| {
        record
            .get(key)
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null)
    };
    let mut fields = Map::new();
    fields.insert(
        "agentIdPresent".to_string(),
        Value::Bool(agent_candidate.is_some()),
    );
    fields.insert(
        "agentId".to_string(),
        agent_candidate.unwrap_or(Value::Null),
    );
    fields.insert(
        "threadIdPresent".to_string(),
        Value::Bool(record.contains_key("threadId")),
    );
    fields.insert("threadId".to_string(), or_null("threadId"));
    fields.insert(
        "activeTurnIdPresent".to_string(),
        Value::Bool(record.contains_key("activeTurnId")),
    );
    fields.insert("activeTurnId".to_string(), or_null("activeTurnId"));
    fields.insert(
        "revisionPresent".to_string(),
        Value::Bool(record.contains_key("revision")),
    );
    fields.insert("revision".to_string(), or_null("revision"));
    fields.insert("messagesPresent".to_string(), Value::Bool(messages_present));
    fields.insert("messages".to_string(), messages);
    fields.insert("messageCount".to_string(), Value::from(message_count));
    snapshot_value(&fields)
}

fn assemble_event_from_record(request: &Value) -> Result<Value, String> {
    let record_value = request.get("record").cloned().unwrap_or(Value::Null);
    let record_present = !record_value.is_null();
    let record_object = record_value.as_object();
    let active_present = record_present
        && record_object.is_some_and(|object| object.contains_key("activeTurnId"));
    let active_turn_id = record_object
        .and_then(|object| object.get("activeTurnId"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let removed_raw = record_object
        .and_then(|object| object.get("removedMessageIds"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let changed_entries = request
        .get("changedEntries")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let entries = changed_entries
        .as_array()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let changed_messages: Vec<Value> = entries
        .iter()
        .filter(|item| !item.is_null())
        .cloned()
        .collect();
    let removed_ids: Vec<Value> = match &removed_raw {
        Value::Array(items) => items.iter().filter(|item| item.is_string()).cloned().collect(),
        _ => Vec::new(),
    };
    let mut out = Map::new();
    for key in [
        "snapshot",
        "appendedMessage",
        "streamedMessage",
        "importedMessage",
    ] {
        let value = request
            .get(key)
            .cloned()
            .ok_or_else(|| "invalidRequest".to_string())?;
        out.insert(key.to_string(), value);
    }
    out.insert("changedEntries".to_string(), changed_entries);
    out.insert("changedMessages".to_string(), Value::Array(changed_messages));
    out.insert("removedMessageIds".to_string(), Value::Array(removed_ids));
    if active_present {
        out.insert("activeTurnId".to_string(), active_turn_id);
    }
    out.insert(
        "hasActiveTurnChange".to_string(),
        Value::Bool(record_present && active_present),
    );
    Ok(Value::Object(out))
}

fn tf_op_merge_replay_values(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let both_undefined = record.get("existingUndefined") == Some(&Value::Bool(true))
        && record.get("importedUndefined") == Some(&Value::Bool(true));
    let mut result = Map::new();
    if both_undefined {
        result.insert("value".to_string(), Value::String("undefined".to_string()));
        return Ok(Value::Object(result));
    }
    let mut keys: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    for group in ["existing", "imported"] {
        if let Some(items) = record.get(group).and_then(Value::as_array) {
            for item in items {
                let Some(pair) = item.as_array() else {
                    continue;
                };
                if pair.len() != 2 {
                    continue;
                }
                let key = pair[0].as_str().unwrap_or("").to_string();
                match keys.iter().position(|known| *known == key) {
                    Some(at) => values[at] = pair[1].clone(),
                    None => {
                        keys.push(key);
                        values.push(pair[1].clone());
                    }
                }
            }
        }
    }
    result.insert("value".to_string(), Value::Array(values));
    Ok(Value::Object(result))
}

enum FoldMerge {
    Supplied,
    Compute,
}

fn message_id(message: &Value) -> &str {
    message.get("id").and_then(Value::as_str).unwrap_or("")
}

fn apply_fold_message(
    record: &Map<String, Value>,
    messages: &mut Vec<Value>,
    message: &Value,
    mode: FoldMerge,
) -> Result<(), String> {
    let id = message_id(message);
    let Some(at) = messages.iter().position(|current| message_id(current) == id) else {
        messages.push(message.clone());
        return Ok(());
    };
    let Some(imported) = record.get("importedMessage").filter(|entry| !entry.is_null()) else {
        return Ok(());
    };
    match mode {
        FoldMerge::Supplied => {
            if let Some(merged) = record.get("mergedImported").filter(|entry| !entry.is_null()) {
                messages[at] = merged.clone();
            }
        }
        FoldMerge::Compute => {
            let imported_id = message_id(imported);
            let existing = if id == imported_id {
                Some(&messages[at])
            } else {
                messages.iter().find(|current| message_id(current) == imported_id)
            };
            if let Some(existing) = existing {
                messages[at] = merge_replayed(existing, imported)?;
            }
        }
    }
    Ok(())
}

fn apply_fold_changes(
    record: &Map<String, Value>,
    messages: &mut Vec<Value>,
    mode: FoldMerge,
) -> Result<(), String> {
    let items = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let removed: HashSet<_> = items("removedIds").iter().filter_map(Value::as_str).collect();
    if !removed.is_empty() {
        messages.retain(|message| !removed.contains(message_id(message)));
    }
    let changed = items("changedMessages");
    if changed.is_empty() {
        return Ok(());
    }
    let supplied = items("mergedChanged");
    let mut changes: HashMap<&str, (usize, Option<usize>)> = HashMap::with_capacity(changed.len());
    for (at, update) in changed.iter().enumerate() {
        changes.entry(message_id(update)).or_insert((at, None));
    }
    for index in 0..messages.len() {
        let Some((at, first_existing)) = changes.get_mut(message_id(&messages[index])) else {
            continue;
        };
        match mode {
            FoldMerge::Supplied => {
                if let Some(merged) = supplied.get(*at).filter(|entry| !entry.is_null()) {
                    messages[index] = merged.clone();
                }
            }
            FoldMerge::Compute => {
                messages[index] = match *first_existing {
                    Some(first) => messages[first].clone(),
                    None => {
                        *first_existing = Some(index);
                        merge_live(&messages[index], &changed[*at])?
                    }
                };
            }
        }
    }
    for message in messages.iter() {
        changes.remove(message_id(message));
    }
    for message in changed {
        if changes.remove(message_id(message)).is_some() {
            messages.push(message.clone());
        }
    }
    Ok(())
}

fn tf_op_apply_fold(mut request: Value, mode: FoldMerge) -> Result<Value, String> {
    let record = request.as_object_mut().ok_or_else(|| "invalidRequest".to_string())?;
    let mut latest = record.remove("latest").unwrap_or(Value::Null);
    let branch = record.get("branch").and_then(Value::as_str).unwrap_or("");
    let mut applied = false;
    let set_active_turn = |latest: &mut Value| {
        if record.get("activeTurnPresent") == Some(&Value::Bool(true))
            && let Value::Object(info) = latest
        {
            info.insert(
                "activeTurnId".to_string(),
                record.get("activeTurnId").cloned().unwrap_or(Value::Null),
            );
        }
    };
    match branch {
        "snapshot" => {
            if let Some(snapshot) = record.get("snapshot").filter(|entry| !entry.is_null()) {
                latest = snapshot.clone();
                applied = true;
            }
        }
        "streamed" if latest.is_object() => {
            if let Some(streamed) = record.get("streamedMessage").filter(|entry| !entry.is_null()) {
                let streamed_id = message_id(streamed);
                if let Some(messages) = latest.get_mut("messages").and_then(Value::as_array_mut) {
                    match messages.iter().position(|message| message_id(message) == streamed_id) {
                        Some(index) => messages[index] = streamed.clone(),
                        None => messages.push(streamed.clone()),
                    }
                }
                set_active_turn(&mut latest);
                applied = true;
            }
        }
        "message" => {
            let message = record
                .get("appendedMessage")
                .filter(|entry| !entry.is_null())
                .or_else(|| record.get("importedMessage").filter(|entry| !entry.is_null()));
            if let Some(message) = message {
                if let Some(messages) = latest.get_mut("messages").and_then(Value::as_array_mut) {
                    apply_fold_message(record, messages, message, mode)?;
                }
                set_active_turn(&mut latest);
                applied = true;
            }
        }
        "changes" if latest.is_object() => {
            if let Some(messages) = latest.get_mut("messages").and_then(Value::as_array_mut) {
                apply_fold_changes(record, messages, mode)?;
            }
            set_active_turn(&mut latest);
            applied = true;
        }
        _ => {}
    }
    let mut out = Map::new();
    out.insert("latest".to_string(), latest);
    out.insert("applied".to_string(), Value::Bool(applied));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("applyFold") => tf_op_apply_fold(request, FoldMerge::Supplied),
        Some("applyMergedFold") => tf_op_apply_fold(request, FoldMerge::Compute),
        Some("applyMergedFoldEvent") => apply_merged_fold_event(&request),
        Some("branch") => branch(record),
        Some("branchEvent") => branch_event(record),
        Some("snapshotValue") => snapshot_value(record),
        Some("snapshotValueRecord") => snapshot_value_record(&request),
        Some("assembleEvent") => assemble_event(record),
        Some("assembleEventFromRecord") => assemble_event_from_record(&request),
        Some("mergeReplayValues") => tf_op_merge_replay_values(&request),
        Some("mergeReplayed") => {
            let existing = record
                .get("existing")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let imported = record
                .get("imported")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert("message".to_string(), merge_replayed(existing, imported)?);
            Ok(Value::Object(out))
        }
        Some("mergeLive") => {
            let existing = record
                .get("existing")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let updated = record
                .get("updated")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert("message".to_string(), merge_live(existing, updated)?);
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_message_fold_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_message_fold_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
