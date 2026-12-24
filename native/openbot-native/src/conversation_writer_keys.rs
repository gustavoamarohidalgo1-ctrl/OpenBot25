mod projection;

use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn nullable_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn is_turn_end(event_type: &str) -> bool {
    matches!(
        event_type,
        "turn.completed" | "turn.reconciled-after-restart" | "turn.interrupted-by-restart"
    )
}

fn cw_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn cw_present(record: &Map<String, Value>, key: &str) -> bool {
    record.contains_key(key) && !record.get(key).is_none_or(Value::is_null)
}

fn cw_without_queue_positions(request: &Value) -> Result<Value, String> {
    let message = request.get("message").ok_or_else(invalid)?;
    string_result(&without_queue_positions(message)?.to_string())
}

fn without_queue_positions(message: &Value) -> Result<Value, String> {
    let message = message.as_object().cloned().ok_or_else(invalid)?;
    let has_delivery = cw_present(&message, "delivery");
    let has_exchange = cw_present(&message, "exchange");
    if !has_delivery && !has_exchange {
        return Ok(Value::Object(message));
    }
    let mut out = message.clone();
    if has_delivery
        && let Some(delivery) = out.get("delivery").and_then(Value::as_object).cloned() {
            let mut next = delivery.clone();
            next.insert("position".to_string(), Value::Null);
            out.insert("delivery".to_string(), Value::Object(next));
        }
    if has_exchange
        && let Some(exchange) = out.get("exchange").and_then(Value::as_object).cloned() {
            let mut next = exchange.clone();
            if let Some(Value::Array(items)) = exchange.get("deliveries").cloned() {
                let cleared: Vec<Value> = items
                    .iter()
                    .map(|item| match item.as_object() {
                        Some(record) => {
                            let mut entry = record.clone();
                            entry.insert("position".to_string(), Value::Null);
                            Value::Object(entry)
                        }
                        None => item.clone(),
                    })
                    .collect();
                next.insert("deliveries".to_string(), Value::Array(cleared));
            }
            out.insert("exchange".to_string(), Value::Object(next));
        }
    Ok(Value::Object(out))
}

fn cw_pixel_size(value: Option<&Value>) -> bool {
    let Some(text) = value.and_then(Value::as_str) else {
        return false;
    };
    let trimmed = text.trim();
    let separator = trimmed.find(['\u{00d7}', 'x', 'X']);
    let Some(index) = separator else {
        return false;
    };
    let width_text = trimmed[..index].trim();
    let height_text = trimmed[index + trimmed[index..].chars().next().unwrap_or('x').len_utf8()..].trim();
    let valid = |part: &str| -> bool {
        !part.is_empty()
            && part.len() <= 5
            && part.chars().all(|ch| ch.is_ascii_digit())
            && part.parse::<i64>().is_ok_and(|number| number > 0)
    };
    valid(width_text) && valid(height_text)
}

fn cw_merge_image_info(
    stored: Option<&Map<String, Value>>,
    update: Option<&Map<String, Value>>,
) -> Option<Map<String, Value>> {
    match (stored, update) {
        (None, None) => None,
        (_, None) => stored.cloned(),
        (None, Some(update)) => Some(update.clone()),
        (Some(stored), Some(update)) => {
            let keep_size = cw_pixel_size(stored.get("resolution"))
                && !cw_pixel_size(update.get("resolution"));
            let mut out = update.clone();
            if !update.contains_key("prompt") && stored.contains_key("prompt") {
                out.insert("prompt".to_string(), stored.get("prompt").cloned().unwrap_or(Value::Null));
            }
            if keep_size {
                out.insert("resolution".to_string(), stored.get("resolution").cloned().unwrap_or(Value::Null));
                out.insert("aspectRatio".to_string(), stored.get("aspectRatio").cloned().unwrap_or(Value::Null));
            }
            Some(out)
        }
    }
}

fn cw_merge_image_info_op(request: &Value) -> Result<Value, String> {
    let stored = request.get("stored").and_then(Value::as_object);
    let update = request.get("update").and_then(Value::as_object);
    match cw_merge_image_info(stored, update) {
        Some(info) => string_result(&Value::Object(info).to_string()),
        None => string_result("null"),
    }
}

fn cw_kept_unsaved_image(
    existing: &Map<String, Value>,
    imported: &Map<String, Value>,
    image_generation: Option<&Map<String, Value>>,
) -> Map<String, Value> {
    let mut out = Map::new();
    let status = cw_text(existing, "status");
    let blocked = cw_text(existing, "itemType") != "image_generation"
        || (status != "failed" && status != "interrupted")
        || existing.get("attachments").and_then(Value::as_array).is_some_and(|items| !items.is_empty())
        || imported.get("attachments").and_then(Value::as_array).is_some_and(|items| !items.is_empty());
    if blocked {
        return out;
    }
    out.insert("status".to_string(), Value::String(status));
    let stored = existing.get("imageGeneration").and_then(Value::as_object);
    if let Some(stored) = stored
        && stored.contains_key("error") {
            let mut merged = image_generation.cloned().unwrap_or_else(|| stored.clone());
            merged.insert("error".to_string(), stored.get("error").cloned().unwrap_or(Value::Null));
            out.insert("imageGeneration".to_string(), Value::Object(merged));
        }
    out
}

fn cw_kept_unsaved_image_op(request: &Value) -> Result<Value, String> {
    let existing = request.get("existing").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let imported = request.get("imported").and_then(Value::as_object).cloned().unwrap_or_default();
    let image_generation = request.get("imageGeneration").and_then(Value::as_object);
    let partial = cw_kept_unsaved_image(&existing, &imported, image_generation);
    string_result(&Value::Object(partial).to_string())
}

fn cw_merge_values(
    existing: Option<&Value>,
    imported: Option<&Value>,
    key_of: &dyn Fn(&Value) -> String,
) -> Option<Vec<Value>> {
    if existing.is_none() && imported.is_none() {
        return None;
    }
    let mut keys: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    let mut put = |value: &Value| {
        let key = key_of(value);
        if let Some(index) = keys.iter().position(|known| *known == key) {
            values[index] = value.clone();
        } else {
            keys.push(key);
            values.push(value.clone());
        }
    };
    if let Some(Value::Array(items)) = existing {
        for item in items {
            put(item);
        }
    }
    if let Some(Value::Array(items)) = imported {
        for item in items {
            put(item);
        }
    }
    Some(values)
}

fn cw_merge_imported_message(request: &Value) -> Result<Value, String> {
    let existing = request.get("existing").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let imported = request.get("imported").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let mut out = existing.clone();
    for (key, value) in &imported {
        out.insert(key.clone(), value.clone());
    }
    out.insert("id".to_string(), existing.get("id").cloned().unwrap_or(Value::Null));
    out.insert("author".to_string(), existing.get("author").cloned().unwrap_or(Value::Null));
    out.insert("createdAt".to_string(), existing.get("createdAt").cloned().unwrap_or(Value::Null));
    let turn_id = existing.get("turnId").filter(|value| !value.is_null()).cloned()
        .or_else(|| imported.get("turnId").filter(|value| !value.is_null()).cloned());
    match &turn_id {
        Some(value) => {
            out.insert("turnId".to_string(), value.clone());
        }
        None => {
            out.shift_remove("turnId");
        }
    }
    let attachments = cw_merge_values(existing.get("attachments"), imported.get("attachments"), &|value: &Value| {
        value.as_object().and_then(|record| record.get("id")).and_then(Value::as_str).unwrap_or("").to_string()
    });
    match attachments {
        Some(values) => {
            out.insert("attachments".to_string(), Value::Array(values));
        }
        None => {
            out.shift_remove("attachments");
        }
    }
    let reactions = cw_merge_values(existing.get("reactions"), imported.get("reactions"), &|value: &Value| value.to_string());
    match reactions {
        Some(values) => {
            out.insert("reactions".to_string(), Value::Array(values));
        }
        None => {
            out.shift_remove("reactions");
        }
    }
    for key in ["delivery", "exchange", "senderMember"] {
        if (!imported.contains_key(key) || imported.get(key).is_some_and(Value::is_null))
            && let Some(value) = existing.get(key)
                && !value.is_null() {
                    out.insert(key.to_string(), value.clone());
                }
    }
    let existing_info = existing.get("imageGeneration").and_then(Value::as_object);
    let imported_info = imported.get("imageGeneration").and_then(Value::as_object);
    let merged_info = cw_merge_image_info(existing_info, imported_info);
    if let Some(info) = &merged_info {
        out.insert("imageGeneration".to_string(), Value::Object(info.clone()));
    }
    let kept = cw_kept_unsaved_image(&existing, &imported, merged_info.as_ref());
    for (key, value) in kept {
        out.insert(key, value);
    }
    string_result(&Value::Object(out).to_string())
}

fn cw_merge_live_message(request: &Value) -> Result<Value, String> {
    string_result(&merge_live(request)?.to_string())
}

fn merge_live(request: &Value) -> Result<Value, String> {
    let existing = request.get("existing").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let updated = request.get("updated").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let mut out = existing.clone();
    for (key, value) in &updated {
        out.insert(key.clone(), value.clone());
    }
    out.insert("id".to_string(), existing.get("id").cloned().unwrap_or(Value::Null));
    out.insert("author".to_string(), existing.get("author").cloned().unwrap_or(Value::Null));
    let created_at = if cw_present(&updated, "delivery") {
        updated.get("createdAt").cloned().unwrap_or(Value::Null)
    } else {
        existing.get("createdAt").cloned().unwrap_or(Value::Null)
    };
    out.insert("createdAt".to_string(), created_at);
    let turn_id = updated.get("turnId").filter(|value| !value.is_null()).cloned()
        .or_else(|| existing.get("turnId").filter(|value| !value.is_null()).cloned());
    match &turn_id {
        Some(value) => {
            out.insert("turnId".to_string(), value.clone());
        }
        None => {
            out.shift_remove("turnId");
        }
    }
    Ok(Value::Object(out))
}

fn covers_previous_fields(previous: &Map<String, Value>, next: &Map<String, Value>) -> bool {
    previous.iter().all(|(key, old)| {
        next.get(key).is_some_and(|new| !new.is_null() || old.is_null())
    })
}

fn cw_replaced_update(request: &Value) -> Result<Value, String> {
    let previous = request.get("previous").and_then(Value::as_object).cloned().unwrap_or_default();
    let active_turn_id = request.get("activeTurnId");
    let changed: Vec<Value> = match request.get("changedMessages") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let same_scalar = |a: Option<&Value>, b: Option<&Value>| -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(left), Some(right)) => left == right,
            _ => false,
        }
    };
    let matches = if !same_scalar(previous.get("activeTurnId"), active_turn_id)
        || previous.get("removedMessageIds").and_then(Value::as_array).is_none_or(|items| !items.is_empty())
    {
        false
    } else {
        match previous.get("changedMessages") {
            Some(Value::Array(messages)) if messages.len() <= changed.len() => messages
                .iter()
                .enumerate()
                .all(|(index, message)| {
                    let Some(message_record) = message.as_object() else {
                        return false;
                    };
                    let Some(next) = changed.get(index).and_then(Value::as_object) else {
                        return false;
                    };
                    if !same_scalar(message_record.get("id"), next.get("id")) {
                        return false;
                    }
                    if !same_scalar(message_record.get("author"), next.get("author")) {
                        return false;
                    }
                    if !next.contains_key("delivery") && !same_scalar(message_record.get("createdAt"), next.get("createdAt")) {
                        return false;
                    }
                    covers_previous_fields(message_record, next)
                }),
            _ => false,
        }
    };
    string_result(if matches { "true" } else { "false" })
}

fn cw_op_next_ordinal(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let value = record
        .get("rowFound")
        .and_then(|found| {
            if found == &Value::Bool(true) {
                record.get("ordinal").and_then(Value::as_f64)
            } else {
                None
            }
        })
        .unwrap_or(0.0);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "writePlan" => projection::write_plan(&request),
        "prepareChanges" => projection::prepare_changes(&request),
        "changedIndices" => projection::changed_indices(&request),
        "nextOrdinal" => cw_op_next_ordinal(&request),
        "withoutQueuePositions" => cw_without_queue_positions(&request),
        "keptUnsavedImage" => cw_kept_unsaved_image_op(&request),
        "mergeImageGenerationInfo" => cw_merge_image_info_op(&request),
        "mergeImportedMessage" => cw_merge_imported_message(&request),
        "mergeLiveMessage" => cw_merge_live_message(&request),
        "replacedUpdate" => cw_replaced_update(&request),
        "supersedeStreamed" => {
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            match request.get("previous") {
                Some(previous) if !previous.is_null() => finish(serde_json::json!({
                    "action": "delete",
                    "sequence": request.get("previousSequence").and_then(Value::as_f64).map(Value::from),
                    "commandId": request.get("previousCommandId").and_then(Value::as_str).unwrap_or(""),
                })),
                _ => finish(serde_json::json!({ "action": "noop" })),
            }
        }
        "supersedeUpdate" => {
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            let noop = || finish(serde_json::json!({ "action": "noop" }));
            if request.get("eventType").and_then(Value::as_str) != Some(request.get("updatedConstant").and_then(Value::as_str).unwrap_or("")) {
                return noop();
            }
            let command_id = request.get("commandId").and_then(Value::as_str).unwrap_or("").to_string();
            let generated_ok = {
                let rest = command_id.strip_prefix("conversation:conversation.snapshot-updated:");
                match rest {
                    Some(rest) => {
                        let parts: Vec<&str> = rest.split('-').collect();
                        parts.len() == 5
                            && parts.iter().enumerate().all(|(index, part)| {
                                part.len() == [8, 4, 4, 4, 12][index]
                                    && part.chars().all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
                            })
                    }
                    None => false,
                }
            };
            if !generated_ok {
                return noop();
            }
            let previous = request.get("payload").and_then(Value::as_object).cloned();
            let changed = request.get("changedMessages").and_then(Value::as_array).cloned().unwrap_or_default();
            let active_turn = request.get("activeTurnId").cloned().unwrap_or(Value::Null);
            let replaced = previous.is_some_and(|previous_record| {
                previous_record.get("activeTurnId") == Some(&active_turn)
                    && previous_record
                        .get("removedMessageIds")
                        .and_then(Value::as_array)
                        .is_some_and(|items| items.is_empty())
                    && previous_record
                        .get("changedMessages")
                        .and_then(Value::as_array)
                        .is_some_and(|messages| {
                            messages.len() <= changed.len()
                                && messages.iter().enumerate().all(|(index, message_value)| {
                                    let Some(message) = message_value.as_object() else {
                                        return false;
                                    };
                                    let Some(next) = changed.get(index).and_then(Value::as_object) else {
                                        return false;
                                    };
                                    if message.get("id") != next.get("id") || message.get("author") != next.get("author") {
                                        return false;
                                    }
                                    if next.get("delivery").is_none()
                                        && message.get("createdAt") != next.get("createdAt")
                                    {
                                        return false;
                                    }
                                    covers_previous_fields(message, next)
                                })
                        })
            });
            if !replaced {
                return noop();
            }
            finish(serde_json::json!({
                "action": "delete",
                "sequence": request.get("sequence").and_then(Value::as_f64).map(Value::from),
                "commandId": command_id,
            }))
        }
        "recoveryState" => {
            let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut turn_sessions: Map<String, Value> = Map::new();
            for row_value in &rows {
                let Some(row) = row_value.as_object() else {
                    continue;
                };
                let turn_id = row.get("turn_id").and_then(Value::as_str).unwrap_or("").to_string();
                let session_id = row
                    .get("provider_session_id")
                    .and_then(Value::as_str)
                    .map(|text| Value::String(text.to_string()))
                    .unwrap_or(Value::Null);
                turn_sessions.insert(turn_id, session_id);
            }
            let active_turn = request.get("activeTurnId").and_then(Value::as_str).unwrap_or("").to_string();
            if !active_turn.is_empty() && !turn_sessions.contains_key(&active_turn) {
                let active_session = request
                    .get("activeSessionId")
                    .and_then(Value::as_str)
                    .map(|text| Value::String(text.to_string()))
                    .unwrap_or(Value::Null);
                turn_sessions.insert(active_turn, active_session);
            }
            let rendered = serde_json::json!({ "turnProviderSessionIds": Value::Object(turn_sessions) });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "isTurnEndEvent" => {
            let event_type = field_str(&request, "eventType").unwrap_or("");
            bool_result(is_turn_end(event_type))
        }
        "activityTurnId" => {
            let event_type = field_str(&request, "eventType").unwrap_or("");
            let detail_turn_id = field_str(&request, "detailTurnId");
            let active = field_str(&request, "activeTurnId");
            let value = if is_turn_end(event_type) && detail_turn_id.is_some() {
                detail_turn_id.map(str::to_string)
            } else {
                active.map(str::to_string)
            };
            nullable_result(value)
        }
        "hasStoredKey" => {
            let stored_turn = request.get("storedTurnId").and_then(Value::as_str);
            let turn_id = request.get("turnId").and_then(Value::as_str);
            let stored_author = request.get("storedAuthor").and_then(Value::as_str);
            let author = request.get("author").and_then(Value::as_str);
            let stored_item = request.get("storedItemType").and_then(Value::as_str);
            let item_type = request.get("itemType").and_then(Value::as_str);
            let stored_created = request.get("storedCreatedAt").and_then(Value::as_str);
            let created = request.get("createdAt").and_then(Value::as_str);
            bool_result(
                stored_turn == turn_id
                    && stored_author == author
                    && stored_item == item_type
                    && stored_created == created
                    && stored_created.is_some(),
            )
        }
        "mergeValueKeys" => {
            let existing = request
                .get("existingKeys")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let imported = request
                .get("importedKeys")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut merged: Vec<String> = Vec::new();
            for key in existing.iter().chain(imported.iter()) {
                let text = key.as_str().ok_or_else(invalid)?;
                if !merged.iter().any(|existing_key| existing_key == text) {
                    merged.push(text.to_string());
                }
            }
            let mut result = Map::new();
            result.insert(
                "keys".to_string(),
                Value::Array(merged.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "streamedEventKey" => {
            let thread_id = field_str(&request, "threadId").ok_or_else(invalid)?;
            let event_type = field_str(&request, "eventType").ok_or_else(invalid)?;
            let message_id = field_str(&request, "messageId").ok_or_else(invalid)?;
            let values = vec![
                Value::String(thread_id.to_string()),
                Value::String(event_type.to_string()),
                Value::String(message_id.to_string()),
            ];
            string_result(&serde_json::to_string(&values).map_err(|_| invalid())?)
        }
        "updateActivityId" => {
            let sequence_text = field_str(&request, "sequenceText").ok_or_else(invalid)?;
            string_result(&format!("conversation.snapshot-updated:{sequence_text}"))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_conversation_writer_keys_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn handles_conversation_writer_keys_ops() {
        let next = run(json!({ "op": "nextOrdinal", "current": 4 })).expect("nextOrdinal");
        assert!(next.get("value").is_some());

        let turn_end = run(json!({ "op": "isTurnEndEvent", "eventType": "turn.completed" })).expect("isTurnEndEvent");
        assert!(turn_end.get("value").is_some());
    }
}
