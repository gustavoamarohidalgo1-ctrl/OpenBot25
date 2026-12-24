use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

#[derive(Clone)]
struct Meta {
    id: String,
    turn_id: String,
    item_type: String,
    author: String,
    text: String,
    status: String,
    is_narration: bool,
    is_reasoning: bool,
    is_answer: bool,
}

fn meta_of(record: &Map<String, Value>) -> Result<Meta, String> {
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key).and_then(Value::as_bool) == Some(true);
    Ok(Meta {
        id: text_of("id"),
        turn_id: text_of("turnId"),
        item_type: text_of("itemType"),
        author: text_of("author"),
        text: text_of("text"),
        status: text_of("status"),
        is_narration: flag("isNarration"),
        is_reasoning: flag("isReasoning"),
        is_answer: flag("isAnswer"),
    })
}

fn replacement_value(kind: &str, source_id: &str, text_override: Option<&str>, item_type_override: Option<&str>, status_override: Option<&str>) -> Value {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert("sourceId".to_string(), Value::String(source_id.to_string()));
    if let Some(text) = text_override {
        out.insert("text".to_string(), Value::String(text.to_string()));
    }
    if let Some(item_type) = item_type_override {
        out.insert("itemType".to_string(), Value::String(item_type.to_string()));
    }
    if let Some(status) = status_override {
        out.insert("status".to_string(), Value::String(status.to_string()));
    }
    Value::Object(out)
}

fn reconcile(stored: &[Meta], imported: &[Meta]) -> Value {
    let stored_ids: Vec<String> = stored.iter().map(|message| message.id.clone()).collect();
    let stored_narration_turns: Vec<String> = stored
        .iter()
        .filter(|message| {
            !message.turn_id.is_empty()
                && (message.is_narration
                    || (message.item_type == "routineQuietAnswer"
                        && message.id.starts_with(&format!("{}:narration:", message.turn_id))))
        })
        .map(|message| message.turn_id.clone())
        .collect();
    let stored_reasoning: Vec<(String, usize)> = stored
        .iter()
        .enumerate()
        .filter(|(_, message)| message.is_reasoning && !message.turn_id.is_empty() && message.id == format!("{}:reasoning", message.turn_id))
        .map(|(index, message)| (message.turn_id.clone(), index))
        .collect();
    let mut imported_reasoning: Vec<(String, Vec<usize>)> = Vec::new();
    let mut imported_narration: Vec<(String, Vec<usize>)> = Vec::new();
    let mut turns: Vec<(String, Vec<usize>)> = Vec::new();
    for (index, message) in imported.iter().enumerate() {
        if message.is_reasoning && !message.turn_id.is_empty() {
            push_group(&mut imported_reasoning, &message.turn_id, index);
            continue;
        }
        if message.is_narration && !message.turn_id.is_empty() {
            push_group(&mut imported_narration, &message.turn_id, index);
        }
    }
    for (index, message) in imported.iter().enumerate() {
        if message.is_answer && !message.turn_id.is_empty() {
            push_group(&mut turns, &message.turn_id, index);
        }
    }
    let mut replacements: Vec<(String, Value)> = Vec::new();
    let mut omitted: Vec<String> = Vec::new();
    let mut appended: Vec<Value> = Vec::new();
    let narration_of = |turn_id: &str| -> Vec<usize> {
        imported_narration
            .iter()
            .find(|(entry, _)| entry == turn_id)
            .map(|(_, group)| group.clone())
            .unwrap_or_default()
    };
    for (turn_id, parts) in &imported_reasoning {
        if let Some((_, existing_index)) = stored_reasoning.iter().find(|(entry_turn, _)| entry_turn == turn_id) {
            let existing = &stored[*existing_index];
            let mut canonical_placed = false;
            for part_index in parts {
                let part = &imported[*part_index];
                if !existing.text.contains(&part.text) {
                    continue;
                }
                if !canonical_placed {
                    replacements.push((part.id.clone(), replacement_value("stored", &existing.id, None, None, None)));
                    canonical_placed = true;
                } else {
                    omitted.push(part.id.clone());
                }
            }
            if !canonical_placed {
                appended.push(replacement_value("stored", &existing.id, None, None, None));
            }
        }
    }
    for (turn_id, parts) in &turns {
        let Some(answer_index) = stored.iter().position(|message| message.id == format!("{turn_id}:assistant")) else {
            continue;
        };
        let answer = &stored[answer_index];
        if !answer.is_answer || answer.turn_id != *turn_id {
            continue;
        }
        let text: String = parts.iter().map(|index| imported[*index].text.clone()).collect();
        let narration = narration_of(turn_id);
        let narration_text: String = narration.iter().map(|index| imported[*index].text.clone()).collect();
        let aggregate = !narration.is_empty() && answer.text == format!("{narration_text}{text}");
        if parts.iter().any(|index| stored_ids.contains(&imported[*index].id)) {
            for part_index in parts {
                let part = &imported[*part_index];
                let Some(existing_index) = stored.iter().position(|message| message.id == part.id) else {
                    continue;
                };
                let existing = &stored[existing_index];
                if !(aggregate || existing.item_type == "commentary") {
                    continue;
                }
                replacements.push((
                    part.id.clone(),
                    replacement_value("imported", &part.id, None, Some("commentary"), None),
                ));
            }
            if aggregate && !answer.text.is_empty() {
                appended.push(replacement_value("stored", &answer.id, Some(&text), None, None));
            } else {
                omit_narration_shown_live(&stored_narration_turns, turn_id, &narration, imported, &mut omitted);
            }
            continue;
        }
        if answer.text.is_empty() || !(aggregate || text.starts_with(&answer.text)) {
            continue;
        }
        let (Some(first_index), Some(last_index)) = (parts.first(), parts.last()) else {
            continue;
        };
        let first = &imported[*first_index];
        let last = &imported[*last_index];
        replacements.push((
            first.id.clone(),
            replacement_value("stored", &answer.id, Some(&text), None, Some(&last.status)),
        ));
        for part_index in parts.iter().skip(1) {
            omitted.push(imported[*part_index].id.clone());
        }
        omit_narration_shown_live(&stored_narration_turns, turn_id, &narration, imported, &mut omitted);
    }
    for (turn_id, narration) in &imported_narration {
        if turns.iter().any(|(entry, _)| entry == turn_id) {
            continue;
        }
        if stored_narration_turns.contains(turn_id) {
            omit_narration_shown_live(&stored_narration_turns, turn_id, narration, imported, &mut omitted);
            continue;
        }
        let Some(answer_index) = stored.iter().position(|message| message.id == format!("{turn_id}:assistant")) else {
            continue;
        };
        let answer = &stored[answer_index];
        if answer.author != "assistant" || answer.item_type != "agentMessage" || answer.turn_id != *turn_id {
            continue;
        }
        if narration.iter().any(|index| stored_ids.contains(&imported[*index].id)) {
            continue;
        }
        let text: String = narration.iter().map(|index| imported[*index].text.clone()).collect();
        if answer.text.is_empty() || answer.text != text {
            continue;
        }
        let (Some(first_index), Some(last_index)) = (narration.first(), narration.last()) else {
            continue;
        };
        let first = &imported[*first_index];
        let last = &imported[*last_index];
        replacements.push((
            first.id.clone(),
            replacement_value("stored", &answer.id, Some(&text), Some("commentary"), Some(&last.status)),
        ));
        for part_index in narration.iter().skip(1) {
            omitted.push(imported[*part_index].id.clone());
        }
    }
    let mut replacement_entries: Vec<Value> = Vec::new();
    for (id, entry) in &replacements {
        let mut pair = Map::new();
        pair.insert("id".to_string(), Value::String(id.clone()));
        pair.insert("replacement".to_string(), entry.clone());
        replacement_entries.push(Value::Object(pair));
    }
    let mut out = Map::new();
    out.insert("replacements".to_string(), Value::Array(replacement_entries));
    out.insert(
        "omittedIds".to_string(),
        Value::Array(omitted.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert("appended".to_string(), Value::Array(appended));
    Value::Object(out)
}

fn push_group(groups: &mut Vec<(String, Vec<usize>)>, turn_id: &str, index: usize) {
    match groups.iter_mut().find(|(entry, _)| entry == turn_id) {
        Some((_, group)) => group.push(index),
        None => groups.push((turn_id.to_string(), vec![index])),
    }
}

fn omit_narration_shown_live(
    stored_narration_turns: &[String],
    turn_id: &str,
    narration: &[usize],
    imported: &[Meta],
    omitted: &mut Vec<String>,
) {
    if !stored_narration_turns.iter().any(|entry| entry == turn_id) {
        return;
    }
    for index in narration {
        omitted.push(imported[*index].id.clone());
    }
}


fn meta_from_message(record: &Map<String, Value>, quiet: &str) -> Meta {
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let id = text_of("id");
    let turn_id = text_of("turnId");
    let item_type = text_of("itemType");
    let author = text_of("author");
    let is_reasoning = author == "assistant" && item_type == "commentary" && id.ends_with(":reasoning");
    Meta {
        turn_id: turn_id.clone(),
        item_type: item_type.clone(),
        author: author.clone(),
        id,
        text: text_of("text"),
        status: text_of("status"),
        is_narration: author == "assistant" && item_type == "commentary" && !turn_id.is_empty() && !is_reasoning,
        is_reasoning,
        is_answer: author == "assistant" && (item_type == "agentMessage" || item_type == quiet),
    }
}

fn reconcile_messages(request: &Value) -> Result<Value, String> {
    fn collect(request: &Value, key: &str, messages_key: &str, quiet: &str) -> Result<Vec<Meta>, String> {
        let mut out: Vec<Meta> = Vec::new();
        if let Some(items) = request.get(key).and_then(Value::as_array) {
            for item in items {
                let Some(record) = item.as_object() else {
                    return Err("invalidRequest".to_string());
                };
                out.push(meta_of(record)?);
            }
            return Ok(out);
        }
        let items = request
            .get(messages_key)
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        for item in items {
            let Some(record) = item.as_object() else {
                return Err("invalidRequest".to_string());
            };
            out.push(meta_from_message(record, quiet));
        }
        Ok(out)
    }
    fn records(request: &Value, key: &str) -> Result<Vec<Value>, String> {
        let items = request
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let mut out: Vec<Value> = Vec::new();
        for item in items {
            if !item.is_object() {
                return Err("invalidRequest".to_string());
            }
            out.push(item.clone());
        }
        Ok(out)
    }
    let quiet = request
        .get("quietItemType")
        .and_then(Value::as_str)
        .unwrap_or("routine_quiet_answer");
    let stored_meta = collect(request, "storedMeta", "stored", quiet)?;
    let imported_meta = collect(request, "importedMeta", "imported", quiet)?;
    let stored = records(request, "stored")?;
    let imported = records(request, "imported")?;
    let plan = reconcile(&stored_meta, &imported_meta);
    let empty = Value::Array(Vec::new());
    let invalid = || value_result(Value::String(empty.to_string()));
    let plan_obj = plan.as_object().cloned().unwrap_or_default();
    let by_id = |list: &[Value]| -> std::collections::HashMap<String, Value> {
        let mut map = std::collections::HashMap::new();
        for record in list {
            if let Some(id) = record.get("id").and_then(Value::as_str) {
                map.insert(id.to_string(), record.clone());
            }
        }
        map
    };
    let stored_by_id = by_id(&stored);
    let imported_by_id = by_id(&imported);
    let text_of = |record: &Map<String, Value>, key: &str| {
        record.get(key).and_then(Value::as_str).map(|s| s.to_string())
    };
    let status_of = |record: &Map<String, Value>| -> Option<String> {
        match text_of(record, "status").as_deref() {
            Some("completed" | "failed" | "interrupted" | "streaming") => text_of(record, "status"),
            _ => None,
        }
    };
    let apply_overrides = |mut base: Map<String, Value>,
                           entry: &Map<String, Value>,
                           status: Option<String>|
     -> Value {
        if let Some(text) = entry.get("text").and_then(Value::as_str) {
            base.insert("text".to_string(), Value::String(text.to_string()));
        }
        if let Some(item_type) = entry.get("itemType").and_then(Value::as_str) {
            base.insert("itemType".to_string(), Value::String(item_type.to_string()));
        }
        if let Some(status) = status {
            base.insert("status".to_string(), Value::String(status));
        }
        Value::Object(base)
    };
    let mut replacements: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    let replacement_entries = plan_obj
        .get("replacements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for entry in &replacement_entries {
        let Some(entry_obj) = entry.as_object() else {
            return invalid();
        };
        let Some(id) = entry_obj.get("id").and_then(Value::as_str) else {
            return invalid();
        };
        let Some(replacement) = entry_obj.get("replacement").and_then(Value::as_object) else {
            return invalid();
        };
        let kind = text_of(replacement, "kind").unwrap_or_default();
        let source_id = text_of(replacement, "sourceId").unwrap_or_default();
        let source = if kind == "stored" {
            stored_by_id.get(&source_id)
        } else {
            imported_by_id.get(&source_id)
        };
        let Some(source) = source else {
            return invalid();
        };
        let Some(base_rec) = imported_by_id.get(id) else {
            return invalid();
        };
        let status = status_of(replacement);
        let merged: Value = if kind == "imported" {
            let mut obj = stored_by_id
                .get(id)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            for (key, value) in base_rec.as_object().cloned().unwrap_or_default() {
                obj.insert(key, value);
            }
            Value::Object(obj)
        } else {
            source.clone()
        };
        let merged_obj = merged.as_object().cloned().unwrap_or_default();
        replacements.insert(id.to_string(), apply_overrides(merged_obj, replacement, status));
    }
    let mut appended_built: Vec<Value> = Vec::new();
    let appended_entries = plan_obj
        .get("appended")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for entry in &appended_entries {
        let Some(entry_obj) = entry.as_object() else {
            return invalid();
        };
        let source_id = text_of(entry_obj, "sourceId").unwrap_or_default();
        let Some(source) = stored_by_id.get(&source_id) else {
            return invalid();
        };
        let status = status_of(entry_obj);
        appended_built.push(apply_overrides(
            source.as_object().cloned().unwrap_or_default(),
            entry_obj,
            status,
        ));
    }
    let omitted: Vec<String> = plan_obj
        .get("omittedIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for record in &imported {
        let id = record.get("id").and_then(Value::as_str).unwrap_or("");
        if omitted.iter().any(|entry| entry == id) {
            continue;
        }
        out.push(replacements.get(id).cloned().unwrap_or_else(|| record.clone()));
    }
    out.extend(appended_built);
    value_result(Value::String(Value::Array(out).to_string()))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "reconcileClaudeHistoryMessages" => reconcile_messages(&request),
        "reconcileClaudeHistoryAll" => {
            let collect = |key: &str| -> Result<Vec<Meta>, String> {
                let items = request
                    .get(key)
                    .and_then(Value::as_array)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let mut out: Vec<Meta> = Vec::new();
                for item in items {
                    let Some(record) = item.as_object() else {
                        return Err("invalidRequest".to_string());
                    };
                    out.push(meta_of(record)?);
                }
                Ok(out)
            };
            value_result(reconcile(&collect("stored")?, &collect("imported")?))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_reconcile_claude_history_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_reconcile_claude_history_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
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
