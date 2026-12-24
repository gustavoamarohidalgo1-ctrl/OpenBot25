use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn same_value(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| same_value(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter().zip(b.iter()).all(|((key_a, value_a), (key_b, value_b))| {
                    key_a == key_b && same_value(value_a, value_b)
                })
        }
        _ => false,
    }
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

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(|| "invalidRequest".to_string())
}

fn overlay(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
}

fn merge_live(existing: &Value, updated: &Value) -> Result<Value, String> {
    let existing_object = object_of(existing)?;
    let updated_object = object_of(updated)?;
    let mut result = existing_object.clone();
    overlay(&mut result, updated_object);
    for key in ["id", "author"] {
        match existing_object.get(key) {
            Some(value) => {
                result.insert(key.to_string(), value.clone());
            }
            None => return Err("invalidRequest".to_string()),
        }
    }
    let delivery_truthy = updated_object.get("delivery").is_some_and(truthy);
    if delivery_truthy {
        match updated_object.get("createdAt") {
            Some(value) => {
                result.insert("createdAt".to_string(), value.clone());
            }
            None => {
                result.remove("createdAt");
            }
        }
    } else {
        match existing_object.get("createdAt") {
            Some(value) => {
                result.insert("createdAt".to_string(), value.clone());
            }
            None => return Err("invalidRequest".to_string()),
        }
    }
    let turn_id = match updated_object.get("turnId") {
        Some(value) if !value.is_null() => Some(value.clone()),
        _ => match existing_object.get("turnId") {
            Some(value) if !value.is_null() => Some(value.clone()),
            _ => None,
        },
    };
    if let Some(value) = turn_id {
        result.insert("turnId".to_string(), value);
    }
    Ok(Value::Object(result))
}

fn id_of(message: &Value) -> Result<String, String> {
    match message.get("id") {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn count_ids(messages: &[Value]) -> Result<Vec<(String, u64)>, String> {
    let mut counts: Vec<(String, u64)> = Vec::new();
    for message in messages {
        let id = id_of(message)?;
        match counts.iter_mut().find(|(existing, _)| existing == &id) {
            Some(slot) => slot.1 += 1,
            None => counts.push((id, 1)),
        }
    }
    Ok(counts)
}

fn count_of(counts: &[(String, u64)], id: &str) -> u64 {
    counts
        .iter()
        .find(|(existing, _)| existing == id)
        .map_or(0, |(_, count)| *count)
}

fn kept_changed(request: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let latest = request.get("latest");
    let raw = request.get("recordChanged");
    let messages = request
        .get("messages")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let changed = messages
        .get("changedMessages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let Some(latest_object) = latest.and_then(Value::as_object) else {
        out.insert("kept".to_string(), Value::Null);
        return Ok(Value::Object(out));
    };
    let Some(raw_array) = raw.and_then(Value::as_array) else {
        out.insert("kept".to_string(), Value::Null);
        return Ok(Value::Object(out));
    };
    if changed.is_empty() {
        out.insert("kept".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let latest_messages = latest_object
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut shown = HashMap::new();
    let mut changed_by_id = HashMap::new();
    let mut repeated = HashSet::new();
    for (items, index) in [(latest_messages, &mut shown), (changed, &mut changed_by_id)] {
        for message in items {
            let id = id_of(message)?;
            if index.insert(id.clone(), message).is_some() {
                repeated.insert(id);
            }
        }
    }
    let removed_ids = string_list(messages, "removedMessageIds")?;
    let entries = messages
        .get("changedEntries")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let has_active_change = messages
        .get("hasActiveTurnChange")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut unneeded = HashSet::new();
    for (id, changed_message) in changed_by_id {
        let Some(existing) = shown.get(&id) else {
            continue;
        };
        if removed_ids.contains(&id) || repeated.contains(&id) {
            continue;
        }
        let merged = merge_live(existing, changed_message)?;
        if same_value(&merged, existing) {
            unneeded.insert(id);
        }
    }
    if unneeded.is_empty() {
        out.insert("kept".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let mut needed: Vec<bool> = Vec::new();
    for entry in entries {
        if entry.is_null() {
            needed.push(true);
        } else {
            let id = id_of(entry)?;
            needed.push(!unneeded.contains(&id));
        }
    }
    let keeps_message = entries
        .iter()
        .zip(needed.iter())
        .any(|(entry, needed_flag)| !entry.is_null() && *needed_flag);
    if !keeps_message
        && removed_ids.is_empty()
        && !has_active_change
        && let Some(position) = entries.iter().position(|entry| !entry.is_null())
    {
        needed[position] = true;
    }
    if needed.iter().all(|flag| *flag) {
        out.insert("kept".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let kept: Vec<Value> = raw_array
        .iter()
        .zip(needed.iter())
        .filter(|(_, needed_flag)| **needed_flag)
        .map(|(value, _)| value.clone())
        .collect();
    out.insert("kept".to_string(), Value::Array(kept));
    Ok(Value::Object(out))
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn track_superseded(request: &Map<String, Value>) -> Result<Value, String> {
    let branch = request
        .get("branch")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let sequence = request
        .get("sequence")
        .and_then(Value::as_i64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let deletable = request
        .get("deletable")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let messages = request
        .get("messages")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut last_update: Vec<(String, i64, Vec<String>)> = Vec::new();
    if let Some(entries) = request.get("lastUpdate").and_then(Value::as_array) {
        for entry in entries {
            let object = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
            let id = object
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?
                .to_string();
            let entry_sequence = object
                .get("sequence")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let keys = string_list(object, "keys")?;
            last_update.push((id, entry_sequence, keys));
        }
    }
    let mut open_items: Vec<(i64, i64)> = Vec::new();
    if let Some(entries) = request.get("openItems").and_then(Value::as_array) {
        for entry in entries {
            let pair = entry.as_array().ok_or_else(|| "invalidRequest".to_string())?;
            if pair.len() != 2 {
                return Err("invalidRequest".to_string());
            }
            let entry_sequence = pair[0].as_i64().ok_or_else(|| "invalidRequest".to_string())?;
            let count = pair[1].as_i64().ok_or_else(|| "invalidRequest".to_string())?;
            open_items.push((entry_sequence, count));
        }
    }
    let mut done: Vec<Value> = Vec::new();
    if branch == "snapshot" {
        last_update.clear();
    } else if branch != "changes" {
        for key in ["streamedMessage", "appendedMessage", "importedMessage"] {
            if let Some(message) = messages.get(key)
                && !message.is_null()
            {
                let id = id_of(message)?;
                last_update.retain(|(existing, _, _)| existing != &id);
                break;
            }
        }
    } else {
        let removed = string_list(messages, "removedMessageIds")?;
        last_update.retain(|(id, _, _)| !removed.contains(id));
        let latest_messages = request
            .get("latestMessages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let shown_times = count_ids(&latest_messages)?;
        let changed = messages
            .get("changedMessages")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let changed_entries = messages
            .get("changedEntries")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let changed_times = count_ids(changed)?;
        let single_update = |id: &str| {
            count_of(&changed_times, id) == 1 && count_of(&shown_times, id) == 1 && !removed.contains(&id.to_string())
        };
        let active_present = messages
            .get("activeTurnIdPresent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sets_active_turn = active_present
            && matches!(messages.get("activeTurnId"), Some(Value::String(_)) | Some(Value::Null));
        let tracked = deletable
            && removed.is_empty()
            && !changed.is_empty()
            && changed_entries.iter().all(|entry| !entry.is_null())
            && changed.iter().all(|message| {
                message
                    .as_object()
                    .and_then(|object| object.get("id"))
                    .and_then(Value::as_str)
                    .is_some_and(&single_update)
            });
        for message in changed {
            let id = id_of(message)?;
            let previous_position = last_update.iter().position(|(existing, _, _)| existing == &id);
            let previous = previous_position.map(|position| last_update.remove(position));
            if !single_update(&id) {
                continue;
            }
            let object = message.as_object().ok_or_else(|| "invalidRequest".to_string())?;
            let keys: Vec<String> = object.keys().cloned().collect();
            if let Some((_, previous_sequence, previous_keys)) = &previous
                && sets_active_turn
                && previous_keys.iter().all(|key| keys.contains(key))
            {
                    let open = open_items
                        .iter()
                        .find(|(existing_sequence, _)| existing_sequence == previous_sequence)
                        .map_or(0, |(_, count)| *count)
                        - 1;
                    if open > 0 {
                        match open_items
                            .iter_mut()
                            .find(|(existing_sequence, _)| existing_sequence == previous_sequence)
                        {
                            Some(slot) => slot.1 = open,
                            None => open_items.push((*previous_sequence, open)),
                        }
                    } else if let Some(position) = open_items
                        .iter()
                        .position(|(existing_sequence, _)| existing_sequence == previous_sequence)
                    {
                        open_items.remove(position);
                        done.push(Value::Number((*previous_sequence).into()));
                    }
            }
            if tracked {
                last_update.push((id, sequence, keys));
            }
        }
        if tracked {
            match open_items.iter_mut().find(|(existing_sequence, _)| existing_sequence == &sequence) {
                Some(slot) => slot.1 = changed.len() as i64,
                None => open_items.push((sequence, changed.len() as i64)),
            }
        }
    }
    let last_entries: Vec<Value> = last_update
        .iter()
        .map(|(id, entry_sequence, keys)| {
            let mut entry = Map::new();
            entry.insert("id".to_string(), Value::String(id.clone()));
            entry.insert(
                "sequence".to_string(),
                Value::Number((*entry_sequence).into()),
            );
            entry.insert(
                "keys".to_string(),
                Value::Array(keys.iter().cloned().map(Value::String).collect()),
            );
            Value::Object(entry)
        })
        .collect();
    let open_entries: Vec<Value> = open_items
        .iter()
        .map(|(entry_sequence, count)| {
            Value::Array(vec![
                Value::Number((*entry_sequence).into()),
                Value::Number((*count).into()),
            ])
        })
        .collect();
    let mut out = Map::new();
    out.insert("done".to_string(), Value::Array(done));
    out.insert("lastUpdate".to_string(), Value::Array(last_entries));
    out.insert("openItems".to_string(), Value::Array(open_entries));
    Ok(Value::Object(out))
}

fn tec_op_compact_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let present = record.get("currentPresent") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("currentPresent".to_string(), Value::Bool(present));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn tec_op_compact_batch_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let restarts = record.get("restarts").and_then(Value::as_f64).unwrap_or(0.0);
    let max_restarts = record.get("maxRestarts").and_then(Value::as_f64).unwrap_or(0.0);
    let code = if !flag("threadFound") {
        "noThread"
    } else if !flag("earlierUnchanged") && restarts >= max_restarts {
        "restartLimit"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn tec_op_batch_limit(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let events = number("events");
    let stop = events >= number("batchEvents")
        || number("bytes") >= number("batchBytes")
        || (events > 0.0 && number("elapsedMs") >= number("batchMilliseconds"));
    let mut out = Map::new();
    out.insert("stop".to_string(), Value::Bool(stop));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn tec_op_compact_row_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let deletable = flag("eventTypeIsConversationUpdated") && flag("generatedCommandMatches");
    let compact_changes = flag("hasRecord") && flag("branchIsChanges");
    let mut out = Map::new();
    out.insert("deletable".to_string(), Value::Bool(deletable));
    out.insert(
        "compactChanges".to_string(),
        Value::Bool(compact_changes),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn tec_op_batch_completion_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let reached = record.get("reachedEnd") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("recordCompletion".to_string(), Value::Bool(reached));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("compactCurrentGuard") => tec_op_compact_guard(&request),
        Some("compactBatchGuard") => tec_op_compact_batch_guard(&request),
        Some("batchLimit") => tec_op_batch_limit(&request),
        Some("compactRowDecision") => tec_op_compact_row_decision(&request),
        Some("batchCompletionGuard") => tec_op_batch_completion_guard(&request),
        Some("compactStep") => {
            let result = record.get("result").and_then(Value::as_object).cloned().unwrap_or_default();
            let batch = record.get("batch").and_then(Value::as_object).cloned().unwrap_or_default();
            if batch.get("done").and_then(Value::as_bool) == Some(true) {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::Null);
                return Ok(Value::Object(out));
            }
            let add_count = |object: &Map<String, Value>, key: &str| -> i64 {
                object.get(key).and_then(Value::as_i64).unwrap_or(0)
            };
            let mut next = result.clone();
            let bump = |next: &mut Map<String, Value>, key: &str, amount: i64| {
                let current = next.get(key).and_then(Value::as_i64).unwrap_or(0);
                next.insert(key.to_string(), Value::from(current + amount));
            };
            bump(&mut next, "batches", 1);
            bump(&mut next, "events", add_count(&batch, "events"));
            bump(&mut next, "rewritten", add_count(&batch, "rewritten"));
            bump(&mut next, "deleted", add_count(&batch, "deleted"));
            bump(&mut next, "bytesBefore", add_count(&batch, "bytesBefore"));
            bump(&mut next, "bytesAfter", add_count(&batch, "bytesAfter"));
            if batch.get("completedThread").and_then(Value::as_bool) == Some(true) {
                bump(&mut next, "threads", 1);
            }
            if let Some(failed_thread) = batch.get("failedThread").and_then(Value::as_str)
                && !failed_thread.is_empty()
            {
                let mut failed_threads = next
                    .get("failedThreads")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let current = failed_threads
                    .get(failed_thread)
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                failed_threads.insert(failed_thread.to_string(), Value::from(current + 1));
                next.insert("failedThreads".to_string(), Value::Object(failed_threads));
            }
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(Value::Object(next).to_string()));
            Ok(Value::Object(out))
        }
        Some("sameValue") => {
            let left = record.get("left").ok_or_else(|| "invalidRequest".to_string())?;
            let right = record.get("right").ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Bool(same_value(left, right)));
            Ok(Value::Object(out))
        }
        Some("definedKeys") => {
            let message = record
                .get("message")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert(
                "keys".to_string(),
                Value::Array(message.keys().cloned().map(Value::String).collect()),
            );
            Ok(Value::Object(out))
        }
        Some("countIds") => {
            let messages = record
                .get("messages")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let counts = count_ids(messages)?;
            let mut out = Map::new();
            out.insert(
                "counts".to_string(),
                Value::Array(
                    counts
                        .into_iter()
                        .map(|(id, count)| {
                            Value::Array(vec![
                                Value::String(id),
                                Value::Number(count.into()),
                            ])
                        })
                        .collect(),
                ),
            );
            Ok(Value::Object(out))
        }
        Some("keptChanged") => kept_changed(record),
        Some("trackSuperseded") => track_superseded(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_event_compaction_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_event_compaction_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
