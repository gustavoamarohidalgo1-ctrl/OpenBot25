use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn overlay(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
}

fn pin(target: &mut Map<String, Value>, source: &Map<String, Value>, key: &str) -> Option<()> {
    target.insert(key.to_string(), source.get(key)?.clone());
    Some(())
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

fn computed_turn_id(primary: &Map<String, Value>, secondary: &Map<String, Value>) -> Option<Value> {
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
    key_of: fn(&Value) -> Option<String>,
) -> Option<Option<Value>> {
    if existing.is_none() && imported.is_none() {
        return Some(None);
    }
    let mut entries: Vec<(String, Value)> = Vec::new();
    for value in [existing, imported].into_iter().flatten() {
        let items = value.as_array()?;
        for item in items {
            let key = key_of(item)?;
            match entries.iter_mut().find(|(entry_key, _)| *entry_key == key) {
                Some(slot) => slot.1 = item.clone(),
                None => entries.push((key, item.clone())),
            }
        }
    }
    Some(Some(Value::Array(
        entries.into_iter().map(|(_, value)| value).collect(),
    )))
}

fn attachment_key(item: &Value) -> Option<String> {
    let object = item.as_object()?;
    Some(match object.get("id") {
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
        None => String::new(),
    })
}

fn reaction_key(item: &Value) -> Option<String> {
    serde_json::to_string(item).ok()
}

fn pixel_size_valid(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let trimmed = text.trim();
    let mut chars = trimmed.chars().peekable();
    let mut width_digits = 0usize;
    while matches!(chars.peek(), Some(c) if c.is_ascii_digit()) {
        chars.next();
        width_digits += 1;
    }
    if width_digits == 0 || width_digits > 5 {
        return false;
    }
    while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
        chars.next();
    }
    if !matches!(chars.next(), Some('×' | 'x' | 'X')) {
        return false;
    }
    while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
        chars.next();
    }
    let mut height_digits = 0usize;
    while matches!(chars.peek(), Some(c) if c.is_ascii_digit()) {
        chars.next();
        height_digits += 1;
    }
    if height_digits == 0 || height_digits > 5 {
        return false;
    }
    while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
        chars.next();
    }
    chars.next().is_none()
}

fn merge_image_generation(stored: Option<&Value>, update: Option<&Value>) -> Option<Option<Value>> {
    if !stored.is_some_and(truthy) || !update.is_some_and(truthy) {
        return Some(match update {
            Some(value) if !value.is_null() => Some(value.clone()),
            _ => stored.cloned(),
        });
    }
    let stored_object = stored?.as_object()?;
    let update_object = update?.as_object()?;
    let mut result = update_object.clone();
    if !update_object.contains_key("prompt")
        && let Some(prompt) = stored_object.get("prompt")
    {
        result.insert("prompt".to_string(), prompt.clone());
    }
    if pixel_size_valid(stored_object.get("resolution")) && !pixel_size_valid(update_object.get("resolution")) {
        pin_or_remove(&mut result, stored_object, "resolution");
        pin_or_remove(&mut result, stored_object, "aspectRatio");
    }
    Some(Some(Value::Object(result)))
}

fn kept_unsaved_overlay(
    existing: &Map<String, Value>,
    imported: &Map<String, Value>,
    image_generation: &Option<Value>,
) -> Option<Vec<(String, Value)>> {
    if existing.get("itemType").and_then(Value::as_str) != Some("image_generation") {
        return Some(Vec::new());
    }
    if !matches!(
        existing.get("status").and_then(Value::as_str),
        Some("failed" | "interrupted")
    ) {
        return Some(Vec::new());
    }
    for side in [existing, imported] {
        if let Some(value) = side.get("attachments")
            && !value.as_array()?.is_empty()
        {
            return Some(Vec::new());
        }
    }
    let status = existing.get("status")?.clone();
    let mut out = vec![("status".to_string(), status)];
    if let Some(stored) = existing.get("imageGeneration")
        && let Some(stored_object) = stored.as_object()
        && let Some(error) = stored_object.get("error")
    {
        let base = match image_generation {
            Some(value) if !value.is_null() => value,
            _ => stored,
        };
        let mut merged = base.as_object()?.clone();
        merged.insert("error".to_string(), error.clone());
        out.push(("imageGeneration".to_string(), Value::Object(merged)));
    }
    Some(out)
}

fn run_merge_replayed(request: &Value) -> Option<Value> {
    let existing_object = request.get("existing")?.as_object()?;
    let imported_object = request.get("imported")?.as_object()?;
    let mut result = existing_object.clone();
    overlay(&mut result, imported_object);
    match merge_values(
        existing_object.get("attachments"),
        imported_object.get("attachments"),
        attachment_key,
    )? {
        Some(value) => {
            result.insert("attachments".to_string(), value);
        }
        None => {
            result.remove("attachments");
        }
    }
    match merge_values(
        existing_object.get("reactions"),
        imported_object.get("reactions"),
        reaction_key,
    )? {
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
    Some(json!({ "message": Value::Object(result) }))
}

fn run_merge_live(request: &Value) -> Option<Value> {
    let existing_object = request.get("existing")?.as_object()?;
    let updated_object = request.get("updated")?.as_object()?;
    let mut result = existing_object.clone();
    overlay(&mut result, updated_object);
    pin(&mut result, existing_object, "id")?;
    pin(&mut result, existing_object, "author")?;
    if updated_object.get("delivery").is_some_and(truthy) {
        pin_or_remove(&mut result, updated_object, "createdAt");
    } else {
        pin(&mut result, existing_object, "createdAt")?;
    }
    if let Some(turn_id) = computed_turn_id(updated_object, existing_object) {
        result.insert("turnId".to_string(), turn_id);
    }
    Some(json!({ "message": Value::Object(result) }))
}

fn run_branch(record: &Map<String, Value>) -> Option<Value> {
    let has_latest = record.get("hasLatest")?.as_bool()?;
    let branch = if record.get("hasSnapshot")?.as_bool()? {
        "snapshot"
    } else if has_latest && record.get("hasStreamed")?.as_bool()? {
        "streamed"
    } else if record.get("hasAppended")?.as_bool()? || record.get("hasImported")?.as_bool()? {
        "message"
    } else if record.get("changedCount")?.as_u64()? > 0
        || record.get("removedCount")?.as_u64()? > 0
        || record.get("hasActiveTurnChange")?.as_bool()?
    {
        "changes"
    } else {
        "none"
    };
    Some(json!({ "branch": branch }))
}

fn run_snapshot_value(record: &Map<String, Value>) -> Option<Value> {
    let null_snapshot = || json!({ "snapshot": null });
    if !record.get("agentIdPresent")?.as_bool()? {
        return Some(null_snapshot());
    }
    let Some(Value::String(agent_id)) = record.get("agentId") else {
        return Some(null_snapshot());
    };
    if !record.get("threadIdPresent")?.as_bool()? {
        return Some(null_snapshot());
    }
    let Some(thread_id @ (Value::String(_) | Value::Null)) = record.get("threadId") else {
        return Some(null_snapshot());
    };
    if !record.get("activeTurnIdPresent")?.as_bool()? {
        return Some(null_snapshot());
    }
    let Some(active_turn_id @ (Value::String(_) | Value::Null)) = record.get("activeTurnId") else {
        return Some(null_snapshot());
    };
    if !record.get("revisionPresent")?.as_bool()? {
        return Some(null_snapshot());
    }
    let Some(revision) = record.get("revision").filter(|value| value.as_f64().is_some()) else {
        return Some(null_snapshot());
    };
    if !record.get("messagesPresent")?.as_bool()? {
        return Some(null_snapshot());
    }
    let messages = record.get("messages")?;
    let items = messages.as_array()?;
    if items.len() as u64 != record.get("messageCount")?.as_u64()?
        || items.iter().any(|item| !item.is_object())
    {
        return Some(null_snapshot());
    }
    Some(json!({
        "snapshot": {
            "agentId": agent_id,
            "threadId": thread_id,
            "activeTurnId": active_turn_id,
            "revision": revision,
            "messages": messages
        }
    }))
}

fn run_assemble_event(record: &Map<String, Value>) -> Option<Value> {
    let record_present = record.get("recordPresent")?.as_bool()?;
    let active_present = record.get("activeTurnIdPresent")?.as_bool()?;
    let changed_entries = record.get("changedEntries")?;
    let entries = changed_entries.as_array()?;
    let changed_messages: Vec<Value> = entries.iter().filter(|item| !item.is_null()).cloned().collect();
    let removed_present = record.get("removedRawPresent")?.as_bool()?;
    let removed_ids: Vec<Value> = if removed_present {
        match record.get("removedRaw") {
            Some(Value::Array(items)) => items.iter().filter(|item| item.is_string()).cloned().collect(),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let mut out = Map::new();
    for key in ["snapshot", "appendedMessage", "streamedMessage", "importedMessage"] {
        out.insert(key.to_string(), record.get(key)?.clone());
    }
    out.insert("changedEntries".to_string(), changed_entries.clone());
    out.insert("changedMessages".to_string(), Value::Array(changed_messages));
    out.insert("removedMessageIds".to_string(), Value::Array(removed_ids));
    if active_present {
        out.insert("activeTurnId".to_string(), record.get("activeTurnId")?.clone());
    }
    out.insert(
        "hasActiveTurnChange".to_string(),
        Value::Bool(record_present && active_present),
    );
    Some(Value::Object(out))
}

fn handle(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    match record.get("op")?.as_str()? {
        "branch" => run_branch(record),
        "mergeReplayed" => run_merge_replayed(request),
        "mergeLive" => run_merge_live(request),
        "snapshotValue" => run_snapshot_value(record),
        "assembleEvent" => run_assemble_event(record),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_thread_message_fold_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_fold_branch_in_priority_order() {
        assert_eq!(
            handle(&json!({
                "op": "branch",
                "hasLatest": true,
                "hasSnapshot": false,
                "hasStreamed": true,
                "hasAppended": true,
                "hasImported": false,
                "changedCount": 0,
                "removedCount": 0,
                "hasActiveTurnChange": false
            }))
            .unwrap(),
            json!({ "branch": "streamed" })
        );
    }

    #[test]
    fn merges_replayed_messages_keeping_pinned_fields_and_image_resolution() {
        let merged = handle(&json!({
            "op": "mergeReplayed",
            "existing": {
                "id": "m1",
                "author": "assistant",
                "createdAt": "2026-01-01T00:00:00Z",
                "delivery": { "id": "d1" },
                "imageGeneration": { "prompt": "cat", "resolution": "1024×1024" }
            },
            "imported": {
                "id": "m2",
                "author": "user",
                "createdAt": "2026-01-02T00:00:00Z",
                "text": "updated",
                "imageGeneration": { "status": "done" }
            }
        }))
        .unwrap();
        assert_eq!(merged["message"]["id"], "m1");
        assert_eq!(merged["message"]["delivery"]["id"], "d1");
        assert_eq!(merged["message"]["imageGeneration"]["resolution"], "1024×1024");
    }

    #[test]
    fn validates_snapshot_value_and_assembles_event() {
        let snap = handle(&json!({
            "op": "snapshotValue",
            "agentIdPresent": true,
            "agentId": "a1",
            "threadIdPresent": true,
            "threadId": "th1",
            "activeTurnIdPresent": true,
            "activeTurnId": null,
            "revisionPresent": true,
            "revision": 3,
            "messagesPresent": true,
            "messages": [{ "id": "m1" }],
            "messageCount": 1
        }))
        .unwrap();
        assert_eq!(snap["snapshot"]["agentId"], "a1");

        let assembled = handle(&json!({
            "op": "assembleEvent",
            "recordPresent": true,
            "snapshot": null,
            "appendedMessage": null,
            "streamedMessage": null,
            "importedMessage": null,
            "changedEntries": [null, { "id": "m1" }],
            "removedRawPresent": true,
            "removedRaw": ["m2", 123],
            "activeTurnIdPresent": true,
            "activeTurnId": "t1"
        }))
        .unwrap();
        assert_eq!(assembled["changedMessages"].as_array().unwrap().len(), 1);
        assert_eq!(assembled["removedMessageIds"], json!(["m2"]));
        assert_eq!(assembled["hasActiveTurnChange"], true);
    }
}
