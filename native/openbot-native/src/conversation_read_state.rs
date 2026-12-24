use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn string_list(record: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    let items = record.get(key)?.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str()?.to_string());
    }
    Some(out)
}

fn counts_as_unread(item_type: Option<&str>, excluded_types: &[String], excluded_prefixes: &[String]) -> bool {
    match item_type {
        None => true,
        Some(text) => {
            !excluded_types.iter().any(|excluded| excluded == text)
                && !excluded_prefixes
                    .iter()
                    .any(|prefix| text.starts_with(prefix.as_str()))
        }
    }
}

fn cursor_value(request: &Map<String, Value>, missing_as_value: bool) -> Option<Value> {
    let present = request.get("rowPresent")?.as_bool()?;
    if !present {
        let mut out = Map::new();
        out.insert(
            "state".to_string(),
            Value::String(if missing_as_value { "value" } else { "missing" }.to_string()),
        );
        out.insert("value".to_string(), Value::Null);
        return Some(Value::Object(out));
    }
    let row = request.get("row")?.as_object()?;
    let value = match row.get("through_message_id") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Null) => Value::Null,
        _ => return None,
    };
    let mut out = Map::new();
    out.insert("state".to_string(), Value::String("value".to_string()));
    out.insert("value".to_string(), value);
    Some(Value::Object(out))
}

fn order_key_value(request: &Map<String, Value>) -> Option<Value> {
    let present = request.get("rowPresent")?.as_bool()?;
    let mut out = Map::new();
    if !present {
        out.insert("state".to_string(), Value::String("missing".to_string()));
        return Some(Value::Object(out));
    }
    let row = request.get("row")?.as_object()?;
    let text = |key: &str| row.get(key).and_then(Value::as_str).map(|v| Value::String(v.to_string()));
    let number = |key: &str| match row.get(key) {
        Some(Value::Number(value)) => Some(Value::Number(value.clone())),
        _ => None,
    };
    let key = vec![
        text("group_start")?,
        number("group_first")?,
        text("group_id")?,
        number("turn_rank")?,
        text("created_at")?,
        number("ordinal")?,
        text("message_id")?,
    ];
    out.insert("state".to_string(), Value::String("value".to_string()));
    out.insert("key".to_string(), Value::Array(key));
    Some(Value::Object(out))
}

fn cursor(value: &Value) -> Option<Option<&str>> {
    match value {
        Value::String(text) => Some(Some(text.as_str())),
        Value::Null => Some(None),
        _ => None,
    }
}

fn state_from_snapshot(record: &Map<String, Value>, through: Option<&str>) -> Option<Value> {
    if through == Some("") {
        return None;
    }
    let messages = record.get("messages")?.as_array()?;
    let excluded_types = string_list(record, "excludedTypes")?;
    let excluded_prefixes = string_list(record, "excludedPrefixes")?;
    let through_index = through.and_then(|id| {
        messages.iter().position(|item| {
            item.as_object()
                .is_some_and(|object| object.get("id").and_then(Value::as_str) == Some(id))
        })
    });
    let start = through_index.map_or(0, |index| index + 1);
    let mut unread_count = 0u64;
    let mut first_unread: Option<String> = None;
    for item in messages.iter().skip(start) {
        let object = item.as_object()?;
        let id = object.get("id")?.as_str()?;
        let author = object.get("author")?.as_str()?;
        let item_type = match object.get("itemType") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.as_str()),
            Some(_) => return None,
        };
        if author != "user" && counts_as_unread(item_type, &excluded_types, &excluded_prefixes) {
            unread_count += 1;
            if first_unread.is_none() {
                first_unread = Some(id.to_string());
            }
        }
    }
    let mut out = Map::new();
    out.insert("unreadCount".to_string(), Value::from(unread_count));
    out.insert(
        "firstUnreadMessageId".to_string(),
        first_unread.map_or(Value::Null, Value::String),
    );
    out.insert(
        "throughMessageId".to_string(),
        json!(through),
    );
    Some(Value::Object(out))
}

fn transition(record: &Map<String, Value>) -> Option<Value> {
    let stored = cursor(record.get("stored").unwrap_or(&Value::Null))?;
    let requested = cursor(record.get("throughMessageId")?)?;
    let messages = record.get("messages")?.as_array()?;
    let position = |id: &str| messages.iter().position(|row| row.get("id").and_then(Value::as_str) == Some(id));
    let initializing = !record.contains_key("stored");
    let (through, event) = match record.get("action")?.as_str()? {
        "load" => {
            let candidate = if initializing { cursor(record.get("baseline")?)? } else { stored };
            let stale = candidate.is_some_and(|id| (!initializing || !id.is_empty()) && position(id).is_none());
            let through = if stale {
                messages.last().and_then(|message| message.get("id")?.as_str())
            } else {
                candidate
            };
            (through, "initialized")
        }
        "read" => {
            let target = requested.filter(|id| !id.is_empty());
            let boundary = target.and_then(position);
            if target.is_some() && boundary.is_none() {
                return Some(json!({"missingBoundary": true}));
            }
            let prior = stored.filter(|id| !id.is_empty()).and_then(position);
            (if prior > boundary { stored } else { requested }, "marked")
        }
        "unread" => (None, "marked"),
        _ => return None,
    };
    Some(json!({
        "missingBoundary": false,
        "throughMessageId": through,
        "event": (initializing || through != stored).then_some(event),
        "state": state_from_snapshot(record, through),
    }))
}

fn unread_row(record: &Map<String, Value>) -> Option<Value> {
    let through = cursor(record.get("throughMessageId")?)?;
    let (first, count) = if let Some(row) = record.get("row") {
        match (row.get("message_id").and_then(Value::as_str), row.get("unread_count").and_then(Value::as_u64)) {
            (Some(first), Some(count)) => (Some(first), count),
            _ => return Some(json!({"state": null})),
        }
    } else {
        (None, 0)
    };
    Some(json!({"state": {
        "unreadCount": count,
        "firstUnreadMessageId": first,
        "throughMessageId": through,
    }}))
}

fn unread_memo(record: &Map<String, Value>) -> Option<Value> {
    let current = record.get("sequence")?;
    let reset = record.get("previousSequence") != Some(current);
    let hit = if reset { None } else { record.get("known") };
    Some(json!({
        "hit": hit,
        "reset": reset,
        "clearThreads": reset && record.get("threadCount")?.as_u64()? >= 4096,
        "clearCursors": !reset && hit.is_none() && record.get("cursorCount")?.as_u64()? >= 64,
    }))
}

fn snapshot_messages(snapshot: &Value) -> Option<Value> {
    let messages = snapshot.get("messages")?.as_array()?;
    let mut projected = Vec::with_capacity(messages.len());
    for message in messages {
        let object = message.as_object()?;
        let mut entry = Map::new();
        if let Some(id) = object.get("id") {
            entry.insert("id".to_string(), id.clone());
        }
        if let Some(author) = object.get("author") {
            entry.insert("author".to_string(), author.clone());
        }
        if let Some(Value::String(item_type)) = object.get("itemType") {
            entry.insert("itemType".to_string(), Value::String(item_type.clone()));
        }
        projected.push(Value::Object(entry));
    }
    Some(Value::Array(projected))
}

fn snapshot_document_record(record: &Map<String, Value>) -> Option<Map<String, Value>> {
    let mut mapped = record.clone();
    mapped.insert("messages".to_string(), snapshot_messages(record.get("snapshot")?)?);
    Some(mapped)
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    match record.get("op")?.as_str()? {
        "storedCursor" => cursor_value(record, false),
        "migrationCursor" => cursor_value(record, true),
        "migrationCursorValue" => cursor_value(record, true)?.get("value").cloned(),
        "messageOrderKey" => order_key_value(record),
        "stateFromSnapshot" => state_from_snapshot(record, cursor(record.get("throughMessageId")?)?),
        "stateFromSnapshotDocument" => {
            let mapped = snapshot_document_record(record)?;
            state_from_snapshot(&mapped, cursor(record.get("throughMessageId")?)?)
        }
        "snapshotTransition" => transition(record),
        "snapshotTransitionDocument" => transition(&snapshot_document_record(record)?),
        "unreadRow" => unread_row(record),
        "unreadMemo" => unread_memo(record),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_conversation_read_state_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_unread_state_and_cursors() {
        let state = dispatch(&serde_json::json!({
            "op": "stateFromSnapshot",
            "throughMessageId": "m1",
            "excludedTypes": ["status"],
            "excludedPrefixes": ["internal_"],
            "messages": [
                { "id": "m1", "author": "assistant" },
                { "id": "m2", "author": "user" },
                { "id": "m3", "author": "assistant", "itemType": "internal_note" },
                { "id": "m4", "author": "assistant" }
            ]
        }))
        .unwrap();
        assert_eq!(state["unreadCount"], 1);
        assert_eq!(state["firstUnreadMessageId"], "m4");

        let cursor = dispatch(&serde_json::json!({
            "op": "storedCursor",
            "rowPresent": false,
            "row": null
        }))
        .unwrap();
        assert_eq!(cursor["state"], "missing");
    }
}
