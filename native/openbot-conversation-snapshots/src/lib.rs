use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}


fn field_str_value(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn text_of(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn is_claude_reasoning(record: &Map<String, Value>) -> bool {
    text_of(record, "author") == "assistant"
        && text_of(record, "itemType") == "commentary"
        && text_of(record, "id").ends_with(":reasoning")
}

fn is_claude_narration(record: &Map<String, Value>) -> bool {
    text_of(record, "author") == "assistant"
        && text_of(record, "itemType") == "commentary"
        && record.get("turnId").and_then(Value::as_str).is_some_and(|text| !text.is_empty())
        && !is_claude_reasoning(record)
}

fn is_claude_answer(record: &Map<String, Value>) -> bool {
    text_of(record, "author") == "assistant"
        && matches!(text_of(record, "itemType").as_str(), "agentMessage" | "routine_quiet_answer")
}

fn group_messages<'a>(messages: &'a [Value], keep: &dyn Fn(&Map<String, Value>) -> bool) -> Vec<(String, Vec<&'a Value>)> {
    let mut groups: Vec<(String, Vec<&Value>)> = Vec::new();
    for message in messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        if !keep(record) {
            continue;
        }
        let turn_id = text_of(record, "turnId");
        match groups.iter_mut().find(|(known, _)| known == &turn_id) {
            Some((_, parts)) => parts.push(message),
            None => groups.push((turn_id, vec![message])),
        }
    }
    groups
}

fn reconcile_messages(stored: &[Value], imported: &[Value]) -> Vec<Value> {
    let stored_record = stored_record_of;
    let find_stored = |id: &str| -> Option<&Value> {
        stored.iter().find(|message| {
            stored_record(message).is_some_and(|record| text_of(record, "id") == id)
        })
    };
    let mut stored_narration_turns: Vec<String> = Vec::new();
    for message in stored {
        let Some(record) = stored_record(message) else {
            continue;
        };
        let turn_id = text_of(record, "turnId");
        if turn_id.is_empty() {
            continue;
        }
        let quiet_narration = text_of(record, "itemType") == "routine_quiet_answer"
            && text_of(record, "id").starts_with(&format!("{turn_id}:narration:"));
        if (is_claude_narration(record) || quiet_narration) && !stored_narration_turns.iter().any(|known| known == &turn_id) {
            stored_narration_turns.push(turn_id);
        }
    }
    let stored_reasoning: Vec<(String, Value)> = stored
        .iter()
        .filter_map(|message| {
            let record = stored_record(message)?;
            let turn_id = text_of(record, "turnId");
            if is_claude_reasoning(record) && !turn_id.is_empty() && text_of(record, "id") == format!("{turn_id}:reasoning") {
                Some((turn_id, message.clone()))
            } else {
                None
            }
        })
        .collect();
    let imported_reasoning = group_messages(imported, &|record: &Map<String, Value>| {
        is_claude_reasoning(record) && !text_of(record, "turnId").is_empty()
    });
    let imported_narration = group_messages(imported, &|record: &Map<String, Value>| {
        is_claude_narration(record) && !text_of(record, "turnId").is_empty()
    });
    let turns = group_messages(imported, &|record: &Map<String, Value>| {
        is_claude_answer(record) && !text_of(record, "turnId").is_empty()
    });
    let mut replacements: Vec<(String, Value)> = Vec::new();
    let mut omitted: Vec<String> = Vec::new();
    let mut appended: Vec<Value> = Vec::new();
    let set_replacement = |replacements: &mut Vec<(String, Value)>, id: String, value: Value| {
        if let Some(entry) = replacements.iter_mut().find(|(known, _)| known == &id) {
            entry.1 = value;
        } else {
            replacements.push((id, value));
        }
    };
    let omit_narration = |omitted: &mut Vec<String>, turn_id: &str, narration: &[&Value]| {
        if !stored_narration_turns.iter().any(|known| known == turn_id) {
            return;
        }
        for part in narration {
            if let Some(record) = part.as_object() {
                let id = text_of(record, "id");
                if find_stored(&id).is_none() && !omitted.iter().any(|known| known == &id) {
                    omitted.push(id);
                }
            }
        }
    };
    for (turn_id, parts) in &imported_reasoning {
        if let Some((_, existing)) = stored_reasoning.iter().find(|(known, _)| known == turn_id) {
            let existing_text = existing.as_object().map(|record| text_of(record, "text")).unwrap_or_default();
            let mut placed = false;
            for part in parts.iter() {
                let Some(record) = part.as_object() else {
                    continue;
                };
                if !existing_text.contains(&text_of(record, "text")) {
                    continue;
                }
                if !placed {
                    set_replacement(&mut replacements, text_of(record, "id"), existing.clone());
                    placed = true;
                } else {
                    omitted.push(text_of(record, "id"));
                }
            }
            if !placed {
                appended.push(existing.clone());
            }
        }
    }
    for (turn_id, parts) in &turns {
        let Some(answer) = find_stored(&format!("{turn_id}:assistant")) else {
            continue;
        };
        let Some(answer_record) = answer.as_object() else {
            continue;
        };
        if !is_claude_answer(answer_record) || text_of(answer_record, "turnId") != *turn_id {
            continue;
        }
        let answer_text = text_of(answer_record, "text");
        let all_text: String = parts
            .iter()
            .filter_map(|part| part.as_object())
            .map(|record| text_of(record, "text"))
            .collect::<Vec<String>>()
            .join("");
        let narration: Vec<&Value> = imported_narration
            .iter()
            .find(|(known, _)| known == turn_id)
            .map(|(_, found)| found.clone())
            .unwrap_or_default();
        let narration_joined: String = narration
            .iter()
            .filter_map(|part| part.as_object())
            .map(|record| text_of(record, "text"))
            .collect::<Vec<String>>()
            .join("");
        let aggregate = !narration.is_empty() && answer_text == format!("{narration_joined}{all_text}");
        let any_stored = parts.iter().any(|part| {
            part.as_object().is_some_and(|record| find_stored(&text_of(record, "id")).is_some())
        });
        if any_stored {
            for part in parts.iter() {
                let Some(record) = part.as_object() else {
                    continue;
                };
                let Some(existing) = find_stored(&text_of(record, "id")) else {
                    continue;
                };
                let Some(existing_record) = existing.as_object() else {
                    continue;
                };
                if !(aggregate || text_of(existing_record, "itemType") == "commentary") {
                    continue;
                }
                let mut merged = existing_record.clone();
                for (key, value) in record.iter() {
                    merged.insert(key.clone(), value.clone());
                }
                merged.insert("itemType".to_string(), Value::String("commentary".to_string()));
                set_replacement(&mut replacements, text_of(record, "id"), Value::Object(merged));
            }
            if aggregate && !answer_text.is_empty() {
                let mut updated = answer_record.clone();
                updated.insert("text".to_string(), Value::String(all_text.clone()));
                appended.push(Value::Object(updated));
            } else {
                omit_narration(&mut omitted, turn_id, &narration);
            }
            continue;
        }
        if answer_text.is_empty() || !(aggregate || all_text.starts_with(&answer_text)) {
            continue;
        }
        let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
            continue;
        };
        let mut updated = answer_record.clone();
        updated.insert("text".to_string(), Value::String(all_text.clone()));
        if let Some(last_record) = last.as_object() {
            updated.insert("status".to_string(), last_record.get("status").cloned().unwrap_or(Value::Null));
        }
        let first_id = first.as_object().map(|record| text_of(record, "id")).unwrap_or_default();
        set_replacement(&mut replacements, first_id, Value::Object(updated));
        for part in parts.iter().skip(1) {
            if let Some(record) = part.as_object() {
                omitted.push(text_of(record, "id"));
            }
        }
        omit_narration(&mut omitted, turn_id, &narration);
    }
    for (turn_id, narration) in &imported_narration {
        if turns.iter().any(|(known, _)| known == turn_id) {
            continue;
        }
        if stored_narration_turns.iter().any(|known| known == turn_id) {
            omit_narration(&mut omitted, turn_id, narration);
            continue;
        }
        let Some(answer) = find_stored(&format!("{turn_id}:assistant")) else {
            continue;
        };
        let Some(answer_record) = answer.as_object() else {
            continue;
        };
        if text_of(answer_record, "author") != "assistant"
            || text_of(answer_record, "itemType") != "agentMessage"
            || text_of(answer_record, "turnId") != *turn_id
        {
            continue;
        }
        if narration.iter().any(|part| {
            part.as_object().is_some_and(|record| find_stored(&text_of(record, "id")).is_some())
        }) {
            continue;
        }
        let text: String = narration
            .iter()
            .filter_map(|part| part.as_object())
            .map(|record| text_of(record, "text"))
            .collect::<Vec<String>>()
            .join("");
        let answer_text = text_of(answer_record, "text");
        if answer_text.is_empty() || answer_text != text {
            continue;
        }
        let (Some(first), Some(last)) = (narration.first(), narration.last()) else {
            continue;
        };
        let mut updated = answer_record.clone();
        updated.insert("itemType".to_string(), Value::String("commentary".to_string()));
        updated.insert("text".to_string(), Value::String(text.clone()));
        if let Some(last_record) = last.as_object() {
            updated.insert("status".to_string(), last_record.get("status").cloned().unwrap_or(Value::Null));
        }
        let first_id = first.as_object().map(|record| text_of(record, "id")).unwrap_or_default();
        set_replacement(&mut replacements, first_id, Value::Object(updated));
        for part in narration.iter().skip(1) {
            if let Some(record) = part.as_object() {
                omitted.push(text_of(record, "id"));
            }
        }
    }
    let mut result: Vec<Value> = Vec::new();
    for message in imported {
        let Some(record) = message.as_object() else {
            result.push(message.clone());
            continue;
        };
        let id = text_of(record, "id");
        if omitted.iter().any(|known| known == &id) {
            continue;
        }
        match replacements.iter().find(|(known, _)| known == &id) {
            Some((_, replacement)) => result.push(replacement.clone()),
            None => result.push(message.clone()),
        }
    }
    result.extend(appended);
    result
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn iso_from_epoch_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let remainder = ms.rem_euclid(86_400_000);
    let (hour, minute, second, milli) = (
        remainder / 3_600_000,
        (remainder % 3_600_000) / 60_000,
        (remainder % 60_000) / 1_000,
        remainder % 1_000,
    );
    let shifted = days + 719_468;
    let era = if shifted >= 0 { shifted } else { shifted - 146_096 } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year_base = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 { month_prime + 3 } else { month_prime - 9 };
    let year = if month <= 2 { year_base + 1 } else { year_base };
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z"
    )
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn stored_record_of<'a>(message: &'a Value) -> Option<&'a Map<String, Value>> {
    message.as_object()
}

fn cs_op_merge_snapshots(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let live = record.get("live").and_then(Value::as_object).cloned().unwrap_or_default();
    let thread_id = match live.get("threadId") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => record.get("storedThreadId").cloned().unwrap_or(Value::Null),
    };
    let mut out = Map::new();
    out.insert("agentId".to_string(), live.get("agentId").cloned().unwrap_or(Value::Null));
    out.insert("threadId".to_string(), thread_id);
    out.insert(
        "activeTurnId".to_string(),
        live.get("activeTurnId").cloned().unwrap_or(Value::Null),
    );
    out.insert("revision".to_string(), live.get("revision").cloned().unwrap_or(Value::Null));
    out.insert(
        "messages".to_string(),
        record.get("messages").cloned().unwrap_or(Value::Null),
    );
    string_result(Value::Object(out).to_string())
}

fn cs_op_provider_message_identity(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut identity: Vec<Value> = Vec::new();
    identity.push(record.get("turnId").cloned().unwrap_or(Value::Null));
    identity.push(match record.get("itemType") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    });
    identity.push(record.get("text").cloned().unwrap_or(Value::Null));
    match record.get("image").filter(|value| !value.is_null()) {
        Some(Value::Object(image)) => {
            let mut copy = image.clone();
            copy.insert("resolution".to_string(), Value::Null);
            copy.insert("aspectRatio".to_string(), Value::Null);
            identity.push(Value::Object(copy));
        }
        _ => identity.push(Value::Null),
    }
    if let Some(video) = record.get("video").filter(|value| !value.is_null()) {
        identity.push(video.clone());
    }
    string_result(Value::Array(identity).to_string())
}

fn cs2_op_is_claude_narration(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let valid = record.get("author").and_then(Value::as_str) == Some("assistant")
        && record.get("itemType").and_then(Value::as_str) == Some("commentary")
        && flag("hasTurnId")
        && !flag("isReasoning");
    string_result(Value::Bool(valid).to_string())
}

fn cs2_op_is_claude_answer(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let quiet = record.get("quietItemType").and_then(Value::as_str).unwrap_or("");
    let item_type = record.get("itemType").and_then(Value::as_str).unwrap_or("");
    let matched = record.get("author").and_then(Value::as_str) == Some("assistant")
        && (item_type == "agentMessage" || item_type == quiet);
    string_result(Value::Bool(matched).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "isClaudeAnswer" => cs2_op_is_claude_answer(&request),
        "isClaudeNarration" => cs2_op_is_claude_narration(&request),
        "providerMessageIdentity" => cs_op_provider_message_identity(&request),
        "mergeSnapshots" => cs_op_merge_snapshots(&request),
        "teammateMessage" => {
            let recipient = field_str(&request, "recipientAgentId").ok_or_else(|| "invalidRequest".to_string())?;
            let teammate = request.get("teammate").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let row = request.get("row").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let item_type = field_str(&request, "itemType").ok_or_else(|| "invalidRequest".to_string())?;
            let mut message = row.clone();
            message.insert("author".to_string(), Value::String("agent".to_string()));
            message.insert("source".to_string(), Value::String("agent".to_string()));
            message.insert("senderAgentId".to_string(), teammate.get("senderAgentId").cloned().unwrap_or(Value::Null));
            message.insert("replyToMessageId".to_string(), teammate.get("replyToMessageId").cloned().unwrap_or(Value::Null));
            let mut exchange = serde_json::json!({
                "direction": "incoming",
                "messageId": teammate.get("messageId").cloned().unwrap_or(Value::Null),
                "senderAgentId": teammate.get("senderAgentId").cloned().unwrap_or(Value::Null),
                "recipientAgentIds": [recipient],
                "replyToMessageId": teammate.get("replyToMessageId").cloned().unwrap_or(Value::Null),
                "deliveries": [],
            });
            if teammate.get("expectsReply").and_then(Value::as_bool) != Some(true) {
                if let Some(record) = exchange.as_object_mut() {
                    record.insert("expectsReply".to_string(), Value::Bool(false));
                }
            }
            message.insert("exchange".to_string(), exchange);
            message.insert("text".to_string(), teammate.get("text").cloned().unwrap_or(Value::Null));
            message.insert("status".to_string(), Value::String("completed".to_string()));
            message.insert("itemType".to_string(), Value::String(item_type.to_string()));
            string_result(Value::Object(message).to_string())
        }
        "deliveryFields" => {
            let context = request.get("context").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let delivery = context.get("delivery").and_then(Value::as_object).cloned().unwrap_or_default();
            let sender = delivery.get("sender").and_then(Value::as_object).cloned().unwrap_or_default();
            let sender_agent = if sender.get("kind").and_then(Value::as_str) == Some("agent") {
                sender.get("agentId").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            let mut fields = serde_json::Map::new();
            for key in ["id", "recipientAgentId", "messageId", "replyToMessageId", "attachments", "text", "createdAt", "status", "position"] {
                fields.insert(key.to_string(), delivery.get(key).cloned().unwrap_or(Value::Null));
            }
            fields.insert("senderKind".to_string(), sender.get("kind").cloned().unwrap_or(Value::Null));
            fields.insert("senderAgentId".to_string(), sender_agent);
            fields.insert("expectsReply".to_string(), delivery.get("expectsReply").cloned().unwrap_or(Value::Null));
            fields.insert("senderTaskId".to_string(), context.get("senderTaskId").cloned().unwrap_or(Value::Null));
            fields.insert("position".to_string(), delivery.get("position").cloned().unwrap_or(Value::Null));
            string_result(Value::Object(fields).to_string())
        }
        "isStoredClaudeNotice" => {
            let author = field_str(&request, "author").ok_or_else(|| "invalidRequest".to_string())?;
            let has_delivery = field_bool(&request, "hasDelivery").ok_or_else(|| "invalidRequest".to_string())?;
            let any_marker = field_bool(&request, "taskNotification").ok_or_else(|| "invalidRequest".to_string())?
                || field_bool(&request, "localCommand").ok_or_else(|| "invalidRequest".to_string())?
                || field_bool(&request, "interruptMarker").ok_or_else(|| "invalidRequest".to_string())?
                || field_bool(&request, "compactionSummary").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(author == "user" && !has_delivery && any_marker)
        }
        "reconcile" => {
            let stored = request.get("stored").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let imported = request.get("imported").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            string_result(Value::Array(reconcile_messages(&stored, &imported)).to_string())
        }

        "resolvedThreadItems" => {
            let items = request.get("items").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let base_ms = field_number(&request, "baseMs").ok_or_else(|| "invalidRequest".to_string())? as i64;
            let realtime_prefix = field_str(&request, "realtimePrefix").ok_or_else(|| "invalidRequest".to_string())?.to_string();
            let mut result: Vec<Value> = Vec::new();
            for (index, entry) in items.iter().enumerate() {
                let Some(record) = entry.as_object() else {
                    continue;
                };
                let item = record.get("item").cloned().unwrap_or(Value::Null);
                let created_at = iso_from_epoch_ms(base_ms + index as i64);
                let mut delivery = record.get("delivery").cloned().unwrap_or(Value::Null);
                let mut teammates = record.get("teammates").cloned().unwrap_or(Value::Array(Vec::new()));
                let rebuild = record.get("rebuild").and_then(Value::as_bool) == Some(true);
                if rebuild {
                    let text = item
                        .as_object()
                        .and_then(|item_record| item_record.get("content"))
                        .and_then(Value::as_array)
                        .map(|parts| {
                            parts
                                .iter()
                                .filter_map(|part| part.as_object())
                                .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
                                .filter_map(|part| part.get("text").and_then(Value::as_str))
                                .collect::<Vec<&str>>()
                                .join("\n")
                        })
                        .unwrap_or_default();
                    if text.is_empty() {
                        delivery = Value::Null;
                        teammates = Value::Array(Vec::new());
                    } else if record.get("foundDelivery").is_some_and(|value| !value.is_null()) {
                        delivery = record.get("foundDelivery").cloned().unwrap_or(Value::Null);
                        teammates = Value::Array(Vec::new());
                    } else if text.trim_start().starts_with(&realtime_prefix) {
                        delivery = Value::Null;
                        teammates = Value::Array(Vec::new());
                    }
                }
                result.push(serde_json::json!({
                    "item": item,
                    "createdAt": created_at,
                    "delivery": delivery,
                    "teammates": teammates,
                }));
            }
            string_result(Value::Array(result).to_string())
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_snapshots_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_conversation_snapshots_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
