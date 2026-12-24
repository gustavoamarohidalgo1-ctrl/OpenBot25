use crate::failure::{Failure, Outcome};
use crate::js_json::{self, JsonText, parse, repaired};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::{Map, Value};

pub const CONVERSATION_UPDATED: &str = "conversation.snapshot-updated";
const UNAVAILABLE: &str = "Native operation is unavailable.";

type Record = Map<String, Value>;

pub fn unavailable() -> Failure {
    Failure::message(UNAVAILABLE)
}

pub fn json_text(value: &impl Serialize) -> Outcome<JsonText> {
    Ok(js_json::text(value)?)
}

pub fn raw_json(value: &impl Serialize) -> Outcome<Box<RawValue>> {
    Ok(RawValue::from_string(js_json::marked_text(value)?)?)
}

pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn required<'a>(value: &'a Value, key: &str) -> Outcome<&'a str> {
    text(value, key).ok_or_else(unavailable)
}

pub fn optional_text<'a>(value: &'a Value, key: &str) -> Outcome<Option<&'a str>> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(unavailable()),
    }
}

pub fn current_messages(db: &Connection, messages: Vec<Value>) -> Outcome<Vec<Value>> {
    if messages.is_empty() {
        return Ok(messages);
    }
    let changed: Option<String> = db
        .prepare_cached("SELECT openbot_current_messages(?)")?
        .query_row([json_text(&messages)?], |row| row.get(0))?;
    match changed.map(|text| parse(&text)).transpose()? {
        None => Ok(messages),
        Some(Value::Array(current)) if current.len() == messages.len() => Ok(current),
        Some(_) => Err(unavailable()),
    }
}

pub fn stored_message(db: &Connection, json: &str) -> Outcome<Option<Value>> {
    let message = current_messages(db, vec![repaired(parse(json)?)])?.pop();
    Ok(message.filter(|message| !message.is_null()))
}

fn array_index(key: &str) -> Option<u32> {
    key.parse().ok().filter(|index: &u32| *index < u32::MAX && index.to_string() == key)
}

pub fn in_js_order(record: Record) -> Record {
    if !record.keys().any(|key| array_index(key).is_some()) {
        return record;
    }
    let mut fields: Vec<_> = record.into_iter().collect();
    fields.sort_by_key(|(key, _)| array_index(key).unwrap_or(u32::MAX));
    fields.into_iter().collect()
}

fn merged_message(record: Record) -> Value {
    repaired(Value::Object(in_js_order(record)))
}

fn present<'a>(record: &'a Record, key: &str) -> Option<&'a Value> {
    record.get(key).filter(|value| !value.is_null())
}

fn overlaid(existing: &Record, updated: &Record) -> Record {
    let mut merged = existing.clone();
    merged.extend(updated.iter().map(|(key, value)| (key.clone(), value.clone())));
    for key in ["id", "author"] {
        merged.insert(key.to_string(), existing.get(key).cloned().unwrap_or(Value::Null));
    }
    merged
}

fn set_or_remove(record: &mut Record, key: &str, value: Option<Value>) {
    match value {
        Some(value) => {
            record.insert(key.to_string(), value);
        }
        None => {
            record.shift_remove(key);
        }
    }
}

pub fn merge_live(existing: &Value, updated: &Value) -> Outcome<Value> {
    let (existing, updated) = (record(existing)?, record(updated)?);
    let mut merged = overlaid(existing, updated);
    let created = if present(updated, "delivery").is_some() { updated } else { existing };
    merged.insert("createdAt".to_string(), created.get("createdAt").cloned().unwrap_or(Value::Null));
    let turn = present(updated, "turnId").or_else(|| present(existing, "turnId")).cloned();
    set_or_remove(&mut merged, "turnId", turn);
    Ok(merged_message(merged))
}

fn record(value: &Value) -> Outcome<&Record> {
    value.as_object().ok_or_else(unavailable)
}

fn has_pixel_size(record: &Record) -> bool {
    let Some(size) = record.get("resolution").and_then(Value::as_str) else {
        return false;
    };
    let side = |part: &str| {
        let part = part.trim();
        !part.is_empty()
            && part.len() <= 5
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && part.bytes().any(|byte| byte != b'0')
    };
    size.split_once(['\u{00d7}', 'x', 'X']).is_some_and(|(width, height)| side(width) && side(height))
}

fn merge_image(stored: Option<&Record>, update: Option<&Record>) -> Option<Record> {
    let (Some(stored), Some(update)) = (stored, update) else {
        return update.or(stored).cloned();
    };
    let mut merged = update.clone();
    let mut keep = |key: &str| {
        merged.insert(key.to_string(), stored.get(key).cloned().unwrap_or(Value::Null));
    };
    if !update.contains_key("prompt") && stored.contains_key("prompt") {
        keep("prompt");
    }
    if has_pixel_size(stored) && !has_pixel_size(update) {
        keep("resolution");
        keep("aspectRatio");
    }
    Some(merged)
}

fn merge_lists(existing: &Record, imported: &Record, key: &str, id: fn(&Value) -> String) -> Option<Value> {
    if !existing.contains_key(key) && !imported.contains_key(key) {
        return None;
    }
    let mut merged: Vec<(String, Value)> = Vec::new();
    for item in [existing, imported].into_iter().filter_map(|side| side.get(key)?.as_array()).flatten() {
        let item_id = id(item);
        match merged.iter_mut().find(|(known, _)| *known == item_id) {
            Some((_, value)) => *value = item.clone(),
            None => merged.push((item_id, item.clone())),
        }
    }
    Some(Value::Array(merged.into_iter().map(|(_, value)| value).collect()))
}

fn has_attachments(record: &Record) -> bool {
    record.get("attachments").and_then(Value::as_array).is_some_and(|items| !items.is_empty())
}

fn keep_unsaved_image(merged: &mut Record, existing: &Record, imported: &Record) {
    let status = existing.get("status").and_then(Value::as_str);
    if existing.get("itemType").and_then(Value::as_str) != Some("image_generation")
        || !matches!(status, Some("failed" | "interrupted"))
        || has_attachments(existing)
        || has_attachments(imported)
    {
        return;
    }
    merged.insert("status".to_string(), existing["status"].clone());
    let Some(stored) = existing.get("imageGeneration").and_then(Value::as_object) else {
        return;
    };
    if let Some(error) = stored.get("error") {
        let image = merged.entry("imageGeneration").or_insert_with(|| Value::Object(stored.clone()));
        image["error"] = error.clone();
    }
}

pub fn merge_imported(existing: &Value, imported: &Value) -> Outcome<Value> {
    let (existing, imported) = (record(existing)?, record(imported)?);
    let mut merged = overlaid(existing, imported);
    merged.insert("createdAt".to_string(), existing.get("createdAt").cloned().unwrap_or(Value::Null));
    let turn = present(existing, "turnId").or_else(|| present(imported, "turnId")).cloned();
    set_or_remove(&mut merged, "turnId", turn);
    let by_id = |item: &Value| text(item, "id").unwrap_or_default().to_string();
    set_or_remove(&mut merged, "attachments", merge_lists(existing, imported, "attachments", by_id));
    set_or_remove(&mut merged, "reactions", merge_lists(existing, imported, "reactions", Value::to_string));
    for key in ["delivery", "exchange", "senderMember"] {
        if let (None, Some(value)) = (present(imported, key), present(existing, key)) {
            merged.insert(key.to_string(), value.clone());
        }
    }
    let image = |side: &Record| side.get("imageGeneration").and_then(Value::as_object).cloned();
    if let Some(image) = merge_image(image(existing).as_ref(), image(imported).as_ref()) {
        merged.insert("imageGeneration".to_string(), Value::Object(image));
    }
    keep_unsaved_image(&mut merged, existing, imported);
    Ok(merged_message(merged))
}

pub fn without_queue_positions(message: &Value) -> Value {
    let mut message = message.clone();
    if let Some(delivery) = message.get_mut("delivery").and_then(Value::as_object_mut) {
        delivery.insert("position".to_string(), Value::Null);
    }
    let deliveries = message.get_mut("exchange").and_then(|exchange| exchange.get_mut("deliveries"));
    for delivery in deliveries.and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(delivery) = delivery.as_object_mut() {
            delivery.insert("position".to_string(), Value::Null);
        }
    }
    message
}

pub fn is_generated_update_command(command_id: &str) -> bool {
    let Some(id) = command_id.strip_prefix("conversation:conversation.snapshot-updated:") else {
        return false;
    };
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}

fn covers_previous_fields(previous: &Record, next: &Record) -> bool {
    previous.iter().all(|(key, old)| next.get(key).is_some_and(|new| !new.is_null() || old.is_null()))
}

fn replaces_message(previous: &Value, next: &Value) -> bool {
    let (Some(old), Some(new)) = (previous.as_object(), next.as_object()) else {
        return false;
    };
    old.get("id") == new.get("id")
        && old.get("author") == new.get("author")
        && (new.contains_key("delivery") || old.get("createdAt") == new.get("createdAt"))
        && covers_previous_fields(old, new)
}

pub fn replaces_update(previous: &Value, changed: &[Value], active_turn: Option<&str>) -> bool {
    let list = |key: &str| previous.get(key).and_then(Value::as_array);
    previous
        .get("activeTurnId")
        .is_some_and(|turn| turn.as_str() == active_turn && (turn.is_null() || turn.is_string()))
        && list("removedMessageIds").is_some_and(Vec::is_empty)
        && list("changedMessages").is_some_and(|messages| {
            messages.len() <= changed.len() && messages.iter().zip(changed).all(|(old, new)| replaces_message(old, new))
        })
}

fn without_messages(payload: &Value, deleted: &impl Fn(&Value) -> bool) -> Option<Value> {
    let messages = payload.as_array().filter(|messages| messages.iter().any(deleted))?;
    Some(Value::Array(messages.iter().filter(|message| !deleted(message)).cloned().collect()))
}

pub fn scrubbed_payload(mut payload: Value, deleted: impl Fn(&Value) -> bool) -> Option<Value> {
    let mut changed = false;
    if let Some(messages) = payload.get_mut("snapshot").and_then(|snapshot| snapshot.get_mut("messages"))
        && let Some(kept) = without_messages(messages, &deleted)
    {
        *messages = kept;
        changed = true;
    }
    if let Some(messages) = payload.get_mut("changedMessages")
        && let Some(kept) = without_messages(messages, &deleted)
    {
        *messages = kept;
        changed = true;
    }
    let record = payload.as_object_mut()?;
    for key in ["appendedMessage", "streamedMessage", "importedMessage"] {
        if !record.get(key).is_some_and(&deleted) {
            continue;
        }
        record.shift_remove(key);
        if !record.get("changedMessages").is_some_and(Value::is_array) {
            record.insert("changedMessages".to_string(), Value::Array(Vec::new()));
        }
        changed = true;
    }
    changed.then(|| repaired(payload))
}
