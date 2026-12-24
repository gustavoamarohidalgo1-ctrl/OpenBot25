use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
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

const CHANNEL_LANE_PREFIX: &str = "\u{1}channel:";

fn rm_flag_list(request: &Value, key: &str, expected: usize) -> Result<Vec<bool>, String> {
    let flags: Vec<bool> = request
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
        .unwrap_or_default();
    if flags.len() != expected {
        return Err(invalid());
    }
    Ok(flags)
}

fn rm_stored_id(row: &Value) -> Value {
    let Some(record) = row.as_object() else {
        return Value::Null;
    };
    if let Some(Value::String(id)) = record.get("id") {
        return Value::String(id.clone());
    }
    match record.get("messageId") {
        Some(Value::String(id)) => Value::String(id.clone()),
        _ => Value::Null,
    }
}

fn rm_filter_rows(rows: &[Value], flags: &[bool], kind: &str, skipped_rows: &mut Vec<Value>) -> Vec<Value> {
    let mut kept: Vec<Value> = Vec::new();
    for (row, readable) in rows.iter().zip(flags.iter()) {
        if *readable {
            kept.push(row.clone());
        } else {
            skipped_rows.push(serde_json::json!({ "kind": kind, "id": rm_stored_id(row) }));
        }
    }
    kept
}

fn read_stored_mailbox_op(request: &Value) -> Result<Value, String> {
    let value = request.get("value").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let version = value.get("version").and_then(Value::as_i64).unwrap_or(-1);
    if !matches!(version, 1 | 2 | 3) {
        return Err(invalid());
    }
    let rows_of = |key: &str| -> Result<Vec<Value>, String> {
        match value.get(key) {
            Some(Value::Array(items)) => Ok(items.clone()),
            _ => Err(invalid()),
        }
    };
    let messages = rows_of("messages")?;
    let deliveries = rows_of("deliveries")?;
    let drafts = rows_of("drafts")?;
    let paused = rows_of("pausedAgentIds")?;
    let reactions = rows_of("reactions")?;
    let generated = match value.get("generatedAttachments") {
        None => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(_) => return Err(invalid()),
    };
    if !value.get("idempotency").is_some_and(Value::is_object) {
        return Err(invalid());
    }
    let idempotency_entries: Vec<Value> = request
        .get("idempotencyEntries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let messages_flags = rm_flag_list(request, "messagesReadable", messages.len())?;
    let deliveries_flags = rm_flag_list(request, "deliveriesReadable", deliveries.len())?;
    let drafts_flags = rm_flag_list(request, "draftsReadable", drafts.len())?;
    let generated_flags = rm_flag_list(request, "generatedReadable", generated.len())?;
    let paused_flags = rm_flag_list(request, "pausedReadable", paused.len())?;
    let reactions_flags = rm_flag_list(request, "reactionsReadable", reactions.len())?;
    let idempotency_flags = rm_flag_list(request, "idempotencyReadable", idempotency_entries.len())?;
    let mut skipped_rows: Vec<Value> = Vec::new();
    let kept_messages = rm_filter_rows(&messages, &messages_flags, "message", &mut skipped_rows);
    let kept_deliveries = rm_filter_rows(&deliveries, &deliveries_flags, "delivery", &mut skipped_rows);
    let kept_drafts = rm_filter_rows(&drafts, &drafts_flags, "draft", &mut skipped_rows);
    let kept_generated = rm_filter_rows(&generated, &generated_flags, "generated-attachment", &mut skipped_rows);
    let kept_paused = rm_filter_rows(&paused, &paused_flags, "paused-agent", &mut skipped_rows);
    let mut kept_idempotency = Map::new();
    for (entry, readable) in idempotency_entries.iter().zip(idempotency_flags.iter()) {
        let pair = entry.as_array();
        let key = pair.and_then(|items| items.first()).and_then(Value::as_str).unwrap_or("").to_string();
        let id_value = pair.and_then(|items| items.get(1)).cloned().unwrap_or(Value::Null);
        if *readable {
            kept_idempotency.insert(key, id_value);
        } else {
            skipped_rows.push(serde_json::json!({ "kind": "idempotency", "id": id_value }));
        }
    }
    let kept_reactions = rm_filter_rows(&reactions, &reactions_flags, "reaction", &mut skipped_rows);
    let mut state = value.clone();
    state.insert("version".to_string(), serde_json::json!(3));
    state.insert("messages".to_string(), Value::Array(kept_messages));
    state.insert("deliveries".to_string(), Value::Array(kept_deliveries));
    state.insert("drafts".to_string(), Value::Array(kept_drafts));
    state.insert("generatedAttachments".to_string(), Value::Array(kept_generated));
    state.insert("pausedAgentIds".to_string(), Value::Array(kept_paused));
    state.insert("idempotency".to_string(), Value::Object(kept_idempotency));
    state.insert("reactions".to_string(), Value::Array(kept_reactions));
    let rendered = serde_json::json!({
        "state": Value::Object(state),
        "skippedRows": skipped_rows,
    });
    string_result(&rendered.to_string())
}

fn mv_record(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn mv_string(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).is_some_and(Value::is_string)
}

fn mv_opt_string(record: &Map<String, Value>, key: &str) -> bool {
    match record.get(key) {
        None => true,
        Some(Value::String(_)) => true,
        Some(_) => false,
    }
}

fn mv_string_array(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().all(Value::is_string))
}

fn mv_is_attachment(value: Option<&Value>) -> bool {
    let Some(record) = mv_record(value) else {
        return false;
    };
    mv_string(record, "id")
        && mv_string(record, "name")
        && record.get("size").and_then(Value::as_f64).is_some_and(f64::is_finite)
        && matches!(record.get("kind").and_then(Value::as_str), Some("image") | Some("file"))
        && mv_string(record, "mimeType")
        && matches!(
            record.get("previewKind").and_then(Value::as_str),
            Some("image") | Some("pdf") | Some("text") | Some("none")
        )
        && mv_opt_string(record, "previewUrl")
        && mv_string(record, "path")
        && mv_string(record, "sha256")
        && mv_opt_string(record, "deletedAt")
}

trait MvDraft {
    fn then_some_maybe_draft(self, request: &Value) -> bool;
}

impl MvDraft for bool {
    fn then_some_maybe_draft(self, request: &Value) -> bool {
        if !self {
            return false;
        }
        let Some(record) = mv_record(request.get("value")) else {
            return false;
        };
        mv_string(record, "createdAt")
            && mv_opt_string(record, "ownerEditId")
            && record
                .get("preserveOnRestart")
                .is_none_or(|value| value.is_boolean())
    }
}

fn mv_is_origin(value: Option<&Value>) -> bool {
    let Some(record) = mv_record(value) else {
        return false;
    };
    mv_string(record, "linkId")
        && mv_string(record, "authorId")
        && mv_string(record, "authorName")
        && mv_string(record, "platformMessageId")
        && record.get("mentioned").is_none_or(|value| value.is_boolean())
        && match record.get("replyTo") {
            None => true,
            Some(reply) => {
                mv_record(Some(reply)).is_some_and(|reply_record| {
                    mv_string(reply_record, "authorName")
                        && mv_string(reply_record, "text")
                        && mv_string(reply_record, "sentAt")
                })
            }
        }
}

fn mv_message_record(record: &Map<String, Value>, sender_member_ok: bool) -> bool {
    let sender_ok = mv_record(record.get("sender")).is_some_and(|sender| {
        let kind = sender.get("kind").and_then(Value::as_str);
        kind == Some("user")
            || (kind == Some("agent") && mv_string(sender, "agentId"))
            || (kind == Some("routine")
                && mv_string(sender, "routineId")
                && mv_string(sender, "runId")
                && mv_string(sender, "routineName")
                && mv_string(sender, "scheduledFor"))
    });
    mv_opt_string(record, "channelId")
        && record.get("messaging").is_none_or(|value| mv_is_origin(Some(value)))
        && record.get("messagingReturn").is_none_or(|value| mv_is_origin(Some(value)))
        && mv_opt_string(record, "taskId")
        && mv_opt_string(record, "senderTaskId")
        && record.get("heldRequestIds").is_none_or(|value| mv_string_array(Some(value)))
        && mv_string(record, "id")
        && sender_ok
        && (record.get("senderMember").is_none() || sender_member_ok)
        && record.get("requesterIds").is_none_or(|value| mv_string_array(Some(value)))
        && mv_string(record, "text")
        && record
            .get("attachments")
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().all(|item| mv_is_attachment(Some(item))))
        && record.get("voiceRecording").is_none_or(|value| mv_is_attachment(Some(value)))
        && matches!(record.get("replyToMessageId"), Some(Value::String(_)) | Some(Value::Null))
        && record.get("expectsReply").is_none_or(|value| value.is_boolean())
        && record.get("expectsReply").is_none_or(|value| value == &Value::Bool(false))
        && record.get("welcome").is_none_or(|value| value == &Value::Bool(true))
        && record.get("agentSetup").is_none_or(|value| value == &Value::Bool(true))
        && mv_string(record, "createdAt")
}

fn mv_is_stored_message(request: &Value) -> bool {
    let sender_member_ok = request.get("senderMemberOk").and_then(Value::as_bool) == Some(true);
    mv_record(request.get("value")).is_some_and(|record| mv_message_record(record, sender_member_ok))
}

fn mv_is_finished_outcomes(value: Option<&Value>) -> bool {
    let Some(record) = mv_record(value) else {
        return false;
    };
    record.values().all(|item| {
        mv_record(Some(item)).is_some_and(|entry| {
            matches!(entry.get("action").and_then(Value::as_str), Some("save") | Some("cancel"))
                && mv_opt_string(entry, "saveHash")
        })
    })
}

fn mv_is_stored_delivery(request: &Value) -> bool {
    let Some(record) = mv_record(request.get("value")) else {
        return false;
    };
    let fallbacks: Vec<String> = request
        .get("steerFallbacks")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let steered_valid = request.get("steeredAtValid").and_then(Value::as_bool) == Some(true);
    mv_string(record, "id")
        && mv_string(record, "messageId")
        && mv_string(record, "recipientAgentId")
        && mv_opt_string(record, "editId")
        && record.get("finishedEditOutcomes").is_none_or(|value| mv_is_finished_outcomes(Some(value)))
        && record
            .get("queueOrder")
            .is_none_or(|value| value.as_f64().is_some_and(f64::is_finite))
        && matches!(
            record.get("status").and_then(Value::as_str),
            Some("queued")
                | Some("starting")
                | Some("running")
                | Some("completed")
                | Some("failed")
                | Some("interrupted")
                | Some("cancelled")
        )
        && matches!(record.get("turnId"), Some(Value::String(_)) | Some(Value::Null))
        && matches!(record.get("error"), Some(Value::String(_)) | Some(Value::Null))
        && mv_string(record, "createdAt")
        && match record.get("steeredAt") {
            None => true,
            Some(Value::String(_)) => steered_valid,
            Some(_) => false,
        }
        && record.get("steerFallback").is_none_or(|value| {
            value.as_str().is_some_and(|text| fallbacks.iter().any(|known| known == text))
        })
        && record.get("resumeAfterUsageLimit").is_none_or(|value| {
            mv_record(Some(value)).is_some_and(|resume| {
                mv_string(resume, "turnId")
                    && mv_string(resume, "workSteps")
                    && mv_string_array(resume.get("previousTurnIds"))
            })
        })
        && record.get("planContinuation").is_none_or(|value| {
            mv_record(Some(value)).is_some_and(|plan| {
                mv_string_array(plan.get("turnIds"))
                    && plan.get("queued").is_none_or(|queued| queued == &Value::Bool(true))
            })
        })
}

fn mv_is_stored_generated(request: &Value) -> bool {
    let value = request.get("value");
    let Some(record) = mv_record(value) else {
        return false;
    };
    mv_is_attachment(value)
        && mv_opt_string(record, "ownerAgentId")
        && match record.get("ownerThreadId") {
            None | Some(Value::Null) => true,
            Some(Value::String(_)) => true,
            Some(_) => false,
        }
}

fn mv_is_stored_reaction(request: &Value) -> bool {
    let Some(record) = mv_record(request.get("value")) else {
        return false;
    };
    let emoji_valid = request.get("emojiValid").and_then(Value::as_bool) == Some(true);
    let actor_ok = match record.get("actor") {
        None => true,
        Some(actor) => mv_record(Some(actor)).is_some_and(|actor_record| {
            actor_record.get("kind").and_then(Value::as_str) == Some("user")
                || (actor_record.get("kind").and_then(Value::as_str) == Some("agent")
                    && actor_record
                        .get("agentId")
                        .and_then(Value::as_str)
                        .is_some_and(|text| !text.is_empty()))
        }),
    };
    mv_string(record, "agentId") && mv_string(record, "messageId") && emoji_valid && actor_ok && mv_string(record, "updatedAt")
}

fn mv_is_stored_state(request: &Value) -> bool {
    let Some(record) = mv_record(request.get("value")) else {
        return false;
    };
    let version_ok = matches!(record.get("version").and_then(Value::as_i64), Some(1) | Some(2) | Some(3));
    let sender_flags: Vec<bool> = request
        .get("senderMemberFlags")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
        .unwrap_or_default();
    let messages_ok = record.get("messages").and_then(Value::as_array).is_some_and(|items| {
        items.iter().enumerate().all(|(index, item)| {
            mv_record(Some(item)).is_some_and(|message_record| {
                mv_message_record(message_record, sender_flags.get(index).copied().unwrap_or(false))
            })
        })
    });
    let deliveries: Vec<Value> = record.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let fallbacks: Vec<String> = request
        .get("steerFallbacks")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let steered_flags: Vec<bool> = request
        .get("steeredAtFlags")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
        .unwrap_or_default();
    let deliveries_ok = record.get("deliveries").and_then(Value::as_array).is_some_and(|items| {
        items.iter().enumerate().all(|(index, _)| {
            let sub_request = serde_json::json!({
                "value": deliveries.get(index).cloned().unwrap_or(Value::Null),
                "steerFallbacks": fallbacks,
                "steeredAtValid": steered_flags.get(index).copied().unwrap_or(false),
            });
            mv_is_stored_delivery(&sub_request)
        })
    });
    let drafts_ok = record.get("drafts").and_then(Value::as_array).is_some_and(|items| {
        items.iter().all(|item| {
            mv_is_attachment(Some(item))
                && mv_record(Some(item)).is_some_and(|draft| {
                    mv_string(draft, "createdAt")
                        && mv_opt_string(draft, "ownerEditId")
                        && draft.get("preserveOnRestart").is_none_or(|value| value.is_boolean())
                })
        })
    });
    let generated_ok = match record.get("generatedAttachments") {
        None => true,
        Some(Value::Array(items)) => items.iter().all(|item| {
            let sub_request = serde_json::json!({ "value": item });
            mv_is_stored_generated(&sub_request)
        }),
        Some(_) => false,
    };
    let paused_ok = record
        .get("pausedAgentIds")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().all(Value::is_string));
    let idempotency_ok = mv_record(record.get("idempotency"))
        .is_some_and(|entries| entries.values().all(Value::is_string));
    let emoji_flags: Vec<bool> = request
        .get("emojiFlags")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
        .unwrap_or_default();
    let reactions_ok = record.get("reactions").and_then(Value::as_array).is_some_and(|items| {
        items.iter().enumerate().all(|(index, item)| {
            let sub_request = serde_json::json!({
                "value": item,
                "emojiValid": emoji_flags.get(index).copied().unwrap_or(false),
            });
            mv_is_stored_reaction(&sub_request)
        })
    });
    version_ok && messages_ok && deliveries_ok && drafts_ok && generated_ok && paused_ok && idempotency_ok && reactions_ok
}

fn mb_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn mb_is_string(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::String(_)))
}

fn mb_with_current_agent_keys(value: &Map<String, Value>, renames: &[(&str, &str)]) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, entry) in value {
        match renames.iter().find(|(from, _)| *from == key.as_str()) {
            None => {
                out.insert(key.clone(), entry.clone());
            }
            Some((_, current)) => {
                if !value.contains_key(*current) {
                    out.insert(current.to_string(), entry.clone());
                }
            }
        }
    }
    out
}

fn mb_routine_name_in_limit(name: &str, limit: i64) -> String {
    let count = name.chars().count() as i64;
    if count <= limit {
        return name.to_string();
    }
    if limit < 0 {
        return String::new();
    }
    name.chars().take(limit as usize).collect()
}

fn mb_is_sender(value: &Value, account_limit: i64, identifier_limit: i64) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let id_ok = record.get("id").and_then(Value::as_str).map_or(false, |id| {
        !id.is_empty() && (id.chars().count() as i64) <= identifier_limit
    });
    let name_ok = record
        .get("name")
        .and_then(Value::as_str)
        .map_or(false, |name| (name.chars().count() as i64) <= account_limit);
    id_ok && name_ok
}

fn mb_to_current_actor(value: &Value) -> Value {
    let Some(record) = value.as_object() else {
        return Value::Null;
    };
    let mut actor = mb_with_current_agent_keys(record, &[("botId", "agentId")]);
    if actor.get("kind") == Some(&Value::String("bot".to_string())) {
        actor.insert("kind".to_string(), Value::String("agent".to_string()));
    }
    Value::Object(actor)
}

fn mb_to_current_message(value: &Value, routine_limit: i64, account_limit: i64, identifier_limit: i64) -> Value {
    let Some(record) = value.as_object() else {
        return Value::Null;
    };
    let sender_member = record.get("senderMember").cloned();
    let mut out: Map<String, Value> = record
        .iter()
        .filter(|(key, _)| key.as_str() != "senderMember")
        .map(|(key, entry)| (key.clone(), entry.clone()))
        .collect();
    let sender_value = record.get("sender").cloned().unwrap_or(Value::Null);
    let mut sender = mb_to_current_actor(&sender_value);
    if let Some(sender_record) = sender.as_object().cloned() {
        if sender_record.get("kind") == Some(&Value::String("routine".to_string())) {
            if let Some(routine_name) = sender_record.get("routineName").and_then(Value::as_str) {
                let mut next = sender_record.clone();
                next.insert(
                    "routineName".to_string(),
                    Value::String(mb_routine_name_in_limit(routine_name, routine_limit)),
                );
                sender = Value::Object(next);
            }
        }
    }
    out.insert("sender".to_string(), sender);
    if let Some(member) = &sender_member {
        if mb_is_sender(member, account_limit, identifier_limit) {
            out.insert("senderMember".to_string(), member.clone());
        }
    }
    if record.get("replyToMessageId") == Some(&Value::String(String::new())) {
        out.insert("replyToMessageId".to_string(), Value::Null);
    }
    Value::Object(out)
}

fn mb_to_current_reaction(value: &Value) -> Value {
    let Some(record) = value.as_object() else {
        return Value::Null;
    };
    let reaction = mb_with_current_agent_keys(record, &[("botId", "agentId")]);
    match reaction.get("actor") {
        None => Value::Object(reaction),
        Some(actor) => {
            let mut out = reaction.clone();
            out.insert("actor".to_string(), mb_to_current_actor(actor));
            Value::Object(out)
        }
    }
}

fn mb_op_to_current_mailbox_state(request: &Value) -> Result<Value, String> {
    let routine_limit = request.get("routineLimit").and_then(Value::as_i64).unwrap_or(80);
    let account_limit = request.get("accountLimit").and_then(Value::as_i64).unwrap_or(120);
    let identifier_limit = request.get("identifierLimit").and_then(Value::as_i64).unwrap_or(200);
    let Some(value) = request.get("value").and_then(Value::as_object) else {
        return string_result("null");
    };
    let state = mb_with_current_agent_keys(value, &[("pausedBotIds", "pausedAgentIds")]);
    let mut out = state.clone();
    if let Some(Value::Array(messages)) = state.get("messages") {
        let mapped: Vec<Value> = messages
            .iter()
            .map(|message| mb_to_current_message(message, routine_limit, account_limit, identifier_limit))
            .collect();
        out.insert("messages".to_string(), Value::Array(mapped));
    }
    if let Some(Value::Array(deliveries)) = state.get("deliveries") {
        let mapped: Vec<Value> = deliveries
            .iter()
            .map(|delivery| match delivery.as_object() {
                Some(record) => Value::Object(mb_with_current_agent_keys(record, &[("recipientBotId", "recipientAgentId")])),
                None => Value::Null,
            })
            .collect();
        out.insert("deliveries".to_string(), Value::Array(mapped));
    }
    if let Some(Value::Array(attachments)) = state.get("generatedAttachments") {
        let mapped: Vec<Value> = attachments
            .iter()
            .map(|attachment| match attachment.as_object() {
                Some(record) => Value::Object(mb_with_current_agent_keys(record, &[("ownerBotId", "ownerAgentId")])),
                None => Value::Null,
            })
            .collect();
        out.insert("generatedAttachments".to_string(), Value::Array(mapped));
    }
    if let Some(Value::Array(reactions)) = state.get("reactions") {
        let mapped: Vec<Value> = reactions.iter().map(mb_to_current_reaction).collect();
        out.insert("reactions".to_string(), Value::Array(mapped));
    }
    string_result(&Value::Object(out).to_string())
}

fn mb_op_normalize_stored_state(request: &Value) -> Result<Value, String> {
    let value = request.get("value").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let mut next_order: Vec<(String, f64)> = Vec::new();
    let deliveries_in = value.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut deliveries: Vec<Value> = Vec::new();
    for delivery in &deliveries_in {
        let Some(record) = delivery.as_object() else {
            continue;
        };
        let agent_id = mb_text(record, "recipientAgentId");
        let fallback = next_order
            .iter()
            .find(|(known, _)| *known == agent_id)
            .map_or(0.0, |(_, order)| *order);
        let queue_order = match record.get("queueOrder").and_then(Value::as_f64) {
            Some(number) if number.is_finite() => number,
            _ => fallback,
        };
        match next_order.iter_mut().find(|(known, _)| *known == agent_id) {
            Some((_, order)) => {
                *order = order.max(queue_order + 1.0);
            }
            None => next_order.push((agent_id, queue_order + 1.0)),
        }
        let mut next = record.clone();
        next.insert(
            "queueOrder".to_string(),
            if queue_order.fract() == 0.0 && queue_order.abs() < 9.0e15 {
                Value::from(queue_order as i64)
            } else {
                serde_json::Number::from_f64(queue_order).map_or(Value::Null, Value::Number)
            },
        );
        deliveries.push(Value::Object(next));
    }
    let mut out = value.clone();
    out.insert("version".to_string(), Value::from(3));
    if !out.contains_key("generatedAttachments") || out.get("generatedAttachments").map_or(false, Value::is_null) {
        out.insert("generatedAttachments".to_string(), Value::Array(Vec::new()));
    }
    out.insert("deliveries".to_string(), Value::Array(deliveries));
    let reactions_in = value.get("reactions").and_then(Value::as_array).cloned().unwrap_or_default();
    let reactions: Vec<Value> = reactions_in
        .iter()
        .map(|reaction| match reaction.as_object() {
            Some(record) => {
                let mut next = record.clone();
                if !next.contains_key("actor") || next.get("actor").map_or(false, Value::is_null) {
                    let mut actor = Map::new();
                    actor.insert("kind".to_string(), Value::String("user".to_string()));
                    next.insert("actor".to_string(), Value::Object(actor));
                }
                Value::Object(next)
            }
            None => reaction.clone(),
        })
        .collect();
    out.insert("reactions".to_string(), Value::Array(reactions));
    string_result(&Value::Object(out).to_string())
}

fn mb_is_stored_attachment(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    mb_is_string(record.get("id"))
        && mb_is_string(record.get("name"))
        && record.get("size").map_or(false, Value::is_number)
        && ["image", "file"].contains(&mb_text(record, "kind").as_str())
        && mb_is_string(record.get("mimeType"))
        && ["image", "pdf", "text", "none"].contains(&mb_text(record, "previewKind").as_str())
        && (mb_is_string(record.get("previewUrl")) || !record.contains_key("previewUrl"))
        && mb_is_string(record.get("path"))
        && mb_is_string(record.get("sha256"))
        && (!record.contains_key("deletedAt") || mb_is_string(record.get("deletedAt")))
}

fn mb_op_is_stored_attachment(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    string_result(if mb_is_stored_attachment(&value) { "true" } else { "false" })
}

fn mb_op_is_messaging_origin(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = match value.as_object() {
        Some(record) => {
            mb_is_string(record.get("linkId"))
                && mb_is_string(record.get("authorId"))
                && mb_is_string(record.get("authorName"))
                && mb_is_string(record.get("platformMessageId"))
                && (!record.contains_key("mentioned") || record.get("mentioned").map_or(false, Value::is_boolean))
                && match record.get("replyTo") {
                    None => true,
                    Some(reply) => match reply.as_object() {
                        Some(reply_record) => {
                            mb_is_string(reply_record.get("authorName"))
                                && mb_is_string(reply_record.get("text"))
                                && mb_is_string(reply_record.get("sentAt"))
                        }
                        None => false,
                    },
                }
        }
        None => false,
    };
    string_result(if ok { "true" } else { "false" })
}

fn mb_op_is_stored_reaction_actor(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = match value.as_object() {
        Some(record) => {
            let kind = mb_text(record, "kind");
            kind == "user"
                || (kind == "agent"
                    && record.get("agentId").and_then(Value::as_str).map_or(false, |id| !id.is_empty()))
        }
        None => false,
    };
    string_result(if ok { "true" } else { "false" })
}

fn mb_op_reaction_actors_equal(request: &Value) -> Result<Value, String> {
    let left = request.get("left").and_then(Value::as_object).cloned().unwrap_or_default();
    let right = request.get("right").and_then(Value::as_object).cloned().unwrap_or_default();
    let left_kind = mb_text(&left, "kind");
    let equal = left_kind == mb_text(&right, "kind")
        && (left_kind == "user"
            || (mb_text(&right, "kind") == "agent" && mb_text(&left, "agentId") == mb_text(&right, "agentId")));
    string_result(if equal { "true" } else { "false" })
}

fn mb_op_compare_reaction_actors(request: &Value) -> Result<Value, String> {
    let left = request
        .get("left")
        .and_then(Value::as_object)
        .and_then(|reaction| reaction.get("actor"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let right = request
        .get("right")
        .and_then(Value::as_object)
        .and_then(|reaction| reaction.get("actor"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let left_kind = mb_text(&left, "kind");
    let right_kind = mb_text(&right, "kind");
    let result = if left_kind != right_kind {
        if left_kind == "user" { "-1" } else { "1" }
    } else if left_kind == "user" || right_kind == "user" {
        "0"
    } else {
        match mb_text(&left, "agentId").cmp(&mb_text(&right, "agentId")) {
            std::cmp::Ordering::Less => "-1",
            std::cmp::Ordering::Equal => "0",
            std::cmp::Ordering::Greater => "1",
        }
    };
    string_result(result)
}

fn mb_op_queue_save_hash(request: &Value) -> Result<Value, String> {
    let payload = serde_json::json!([
        request.get("text").cloned().unwrap_or(Value::Null),
        request.get("keepAttachmentIds").cloned().unwrap_or(Value::Null),
        request.get("attachmentDraftIds").cloned().unwrap_or(Value::Null),
    ]);
    let digest = ring::digest::digest(&ring::digest::SHA256, payload.to_string().as_bytes());
    let hex: String = digest.as_ref().iter().map(|byte| format!("{:02x}", byte)).collect();
    string_result(&hex)
}

fn mb_op_is_chat_message_from_person(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let sender_kind = message
        .get("sender")
        .and_then(Value::as_object)
        .and_then(|sender| sender.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let ok = sender_kind == "user"
        && message.get("welcome") != Some(&Value::Bool(true))
        && !message.contains_key("channelId")
        && !message.contains_key("messaging")
        && !message.contains_key("messagingReturn");
    string_result(if ok { "true" } else { "false" })
}

fn mb_is_teammate_reply(message: &Map<String, Value>) -> bool {
    let sender_kind = message
        .get("sender")
        .and_then(Value::as_object)
        .and_then(|sender| sender.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    sender_kind == "agent"
        && message.get("replyToMessageId") != Some(&Value::Null)
}

fn mb_op_is_teammate_reply(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    string_result(if mb_is_teammate_reply(&message) { "true" } else { "false" })
}

fn mb_op_is_answer(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let ok = mb_is_teammate_reply(&message) && message.get("expectsReply") == Some(&Value::Bool(false));
    string_result(if ok { "true" } else { "false" })
}

fn mb_op_answers_same_request(request: &Value) -> Result<Value, String> {
    let agent_id = |record: &Map<String, Value>| -> String {
        record
            .get("sender")
            .and_then(Value::as_object)
            .and_then(|sender| sender.get("agentId"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let first = request.get("first").and_then(Value::as_object).cloned().unwrap_or_default();
    let second = request.get("second").and_then(Value::as_object).cloned().unwrap_or_default();
    let ok = agent_id(&first) == agent_id(&second)
        && first.get("replyToMessageId") == second.get("replyToMessageId");
    string_result(if ok { "true" } else { "false" })
}

fn mb_days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = if adjusted_year >= 0 { adjusted_year } else { adjusted_year - 399 } / 400;
    let year_of_era = adjusted_year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn mb_parse_iso_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let digits = |start: usize, len: usize, source: &[u8]| -> Option<i64> {
        let part = source.get(start..start + len)?;
        if !part.iter().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        std::str::from_utf8(part).ok()?.parse::<i64>().ok()
    };
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') || bytes.get(10) != Some(&b'T') || bytes.get(13) != Some(&b':') || bytes.get(16) != Some(&b':') {
        return None;
    }
    let year = digits(0, 4, bytes)?;
    let month = digits(5, 2, bytes)?;
    let day = digits(8, 2, bytes)?;
    let hour = digits(11, 2, bytes)?;
    let minute = digits(14, 2, bytes)?;
    let second = digits(17, 2, bytes)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut cursor = 19usize;
    let mut millis: i64 = 0;
    if bytes.get(cursor) == Some(&b'.') {
        cursor += 1;
        let start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor == start {
            return None;
        }
        let fraction = std::str::from_utf8(&bytes[start..cursor]).ok()?;
        let padded = format!("{:0<3}", &fraction[..fraction.len().min(3)]);
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_ms: i64 = match bytes.get(cursor) {
        Some(b'Z') => 0,
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[cursor] == b'-' { -1 } else { 1 };
            cursor += 1;
            let off_hour = digits(cursor, 2, bytes)?;
            cursor += 2;
            if bytes.get(cursor) == Some(&b':') {
                cursor += 1;
            }
            let off_minute = digits(cursor, 2, bytes).unwrap_or(0);
            sign * (off_hour * 60 + off_minute) * 60_000
        }
        _ => return None,
    };
    let days = mb_days_from_civil(year, month, day);
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis - offset_ms)
}

fn mb_op_kept_draft_expired(request: &Value) -> Result<Value, String> {
    let created_at = request.get("createdAt").and_then(Value::as_str).unwrap_or("").to_string();
    let now_ms = request.get("nowMs").and_then(Value::as_i64).unwrap_or(0);
    let max_age = request.get("maxAgeMs").and_then(Value::as_i64).unwrap_or(0);
    let expired = match mb_parse_iso_ms(&created_at) {
        Some(parsed) => now_ms - parsed > max_age,
        None => false,
    };
    string_result(if expired { "true" } else { "false" })
}

fn mb_op_is_finished_edit_outcomes(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let ok = match value.as_object() {
        Some(record) => record.values().all(|item| {
            let Some(entry) = item.as_object() else {
                return false;
            };
            ["save", "cancel"].contains(&mb_text(entry, "action").as_str())
                && (!entry.contains_key("saveHash") || mb_is_string(entry.get("saveHash")))
        }),
        None => false,
    };
    string_result(if ok { "true" } else { "false" })
}

fn mb_op_message_files(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut files = message.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(voice) = message.get("voiceRecording").filter(|value| !value.is_null()) {
        files.push(voice.clone());
    }
    string_result(&Value::Array(files).to_string())
}

fn mb_op_conversation_entry(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let agent_id = request.get("agentId").and_then(Value::as_str).unwrap_or("").to_string();
    let channel_truthy = message
        .get("channelId")
        .map_or(false, |value| match value {
            Value::String(text) => !text.is_empty(),
            Value::Null => false,
            _ => true,
        });
    if channel_truthy {
        return string_result("null");
    }
    if message.get("messaging").map_or(false, |value| !value.is_null()) {
        return string_result("null");
    }
    let sender = message.get("sender").and_then(Value::as_object).cloned().unwrap_or_default();
    let own_message = mb_text(&sender, "kind") == "agent" && mb_text(&sender, "agentId") == agent_id;
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let has_task = message.get("taskId").map_or(false, |value| {
        !value.is_null() && value.as_str().map_or(true, |text| !text.is_empty())
    });
    if has_task
        && (!own_message
            || !deliveries.iter().any(|delivery| {
                delivery
                    .as_object()
                    .map_or(false, |record| mb_text(record, "recipientAgentId") != agent_id)
            }))
    {
        return string_result("null");
    }
    let has_return_or_sender_task = message.get("messagingReturn").map_or(false, |value| !value.is_null())
        || message.get("senderTaskId").map_or(false, |value| !value.is_null());
    if has_return_or_sender_task && own_message {
        return string_result("null");
    }
    let counted: Vec<Value> = if own_message {
        deliveries.clone()
    } else {
        deliveries
            .iter()
            .filter(|delivery| delivery.as_object().map_or(false, |record| mb_text(record, "recipientAgentId") == agent_id))
            .cloned()
            .collect()
    };
    if !own_message && counted.is_empty() {
        return string_result("null");
    }
    let mut out = Map::new();
    out.insert("message".to_string(), Value::Object(message));
    out.insert("ownMessage".to_string(), Value::Bool(own_message));
    out.insert("counted".to_string(), Value::Array(counted));
    string_result(&Value::Object(out).to_string())
}

fn mb_op_stored_row_id(request: &Value) -> Result<Value, String> {
    let row = request.get("row").cloned().unwrap_or(Value::Null);
    let result = match row.as_object() {
        Some(record) => match record.get("id").and_then(Value::as_str) {
            Some(id) => Some(id.to_string()),
            None => record.get("messageId").and_then(Value::as_str).map(|text| text.to_string()),
        },
        None => None,
    };
    match result {
        Some(text) => string_result(&text),
        None => string_result("null"),
    }
}

fn mb_js_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => {
            if value.is_none() {
                "undefined".to_string()
            } else {
                "null".to_string()
            }
        }
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    mb_js_string(Some(item))
                }
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn mb_raw_string(value: Option<&Value>) -> Value {
    match value {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(other) => Value::String(mb_js_string(Some(other))),
        None => Value::Null,
    }
}

fn mb_op_attachment_rows(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let generated_at = record.get("generatedAt").and_then(Value::as_str).unwrap_or("").to_string();
    let mut rows: Vec<Value> = Vec::new();
    let push_row = |rows: &mut Vec<Value>, id: &Value, kind: &str, owner: &Value, source: &Value, created_at: String| {
        let source_record = source.as_object();
        let field = |key: &str| -> String {
            source_record.map_or_else(String::new, |entry| mb_js_string(entry.get(key)))
        };
        rows.push(Value::Array(vec![
            Value::String(field("id")),
            Value::String(kind.to_string()),
            Value::String(mb_js_string(Some(owner))),
            Value::String(field("name")),
            Value::String(field("path")),
            Value::String(source.to_string()),
            Value::String(created_at),
        ]));
        let _ = id;
    };
    if let Some(messages) = record.get("messages").and_then(Value::as_array) {
        for message in messages {
            let attachments = message.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
            for attachment in &attachments {
                push_row(
                    &mut rows,
                    &Value::Null,
                    "mailbox-message",
                    message.get("id").unwrap_or(&Value::Null),
                    attachment,
                    mb_js_string(message.get("createdAt")),
                );
            }
        }
    }
    if let Some(drafts) = record.get("drafts").and_then(Value::as_array) {
        for draft in drafts {
            push_row(
                &mut rows,
                &Value::Null,
                "draft",
                draft.get("id").unwrap_or(&Value::Null),
                draft,
                mb_js_string(draft.get("createdAt")),
            );
        }
    }
    if let Some(generated) = record.get("generated").and_then(Value::as_array) {
        for attachment in generated {
            push_row(
                &mut rows,
                &Value::Null,
                "generated",
                attachment.get("id").unwrap_or(&Value::Null),
                attachment,
                generated_at.clone(),
            );
        }
    }
    string_result(&Value::Array(rows).to_string())
}

fn mb_op_message_params(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = record.get("message").cloned().unwrap_or(Value::Null);
    let sender = message.get("sender").and_then(Value::as_object).cloned().unwrap_or_default();
    let params = vec![
        Value::String(mb_js_string(message.get("id"))),
        mb_raw_string(sender.get("kind")),
        match sender.get("agentId") {
            None | Some(Value::Null) => Value::Null,
            Some(other) => mb_raw_string(Some(other)),
        },
        Value::String(mb_js_string(message.get("text"))),
        match message.get("replyToMessageId") {
            Some(Value::String(text)) => Value::String(text.clone()),
            _ => Value::Null,
        },
        Value::String(mb_js_string(message.get("createdAt"))),
        Value::String(message.to_string()),
        record.get("sequence").cloned().unwrap_or(Value::from(0)),
    ];
    string_result(&Value::Array(params).to_string())
}

fn mb_op_delivery_params(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let delivery = record.get("delivery").cloned().unwrap_or(Value::Null);
    let text_or_null = |key: &str| match delivery.get(key) {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    let params = vec![
        Value::String(mb_js_string(delivery.get("id"))),
        Value::String(mb_js_string(delivery.get("messageId"))),
        Value::String(mb_js_string(delivery.get("recipientAgentId"))),
        Value::String(mb_js_string(delivery.get("status"))),
        text_or_null("turnId"),
        text_or_null("error"),
        Value::String(mb_js_string(delivery.get("createdAt"))),
        Value::String(delivery.to_string()),
        record.get("sequence").cloned().unwrap_or(Value::from(0)),
    ];
    string_result(&Value::Array(params).to_string())
}

fn mb_op_reaction_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let reaction = record.get("reaction").cloned().unwrap_or(Value::Null);
    let actor = reaction.get("actor").and_then(Value::as_object).cloned().unwrap_or_default();
    let kind = actor.get("kind").and_then(Value::as_str).unwrap_or("");
    let actor_kind = if kind == "agent" {
        "agent".to_string()
    } else {
        kind.to_string()
    };
    let actor_agent = if kind == "agent" {
        mb_js_string(actor.get("agentId"))
    } else {
        String::new()
    };
    let key = vec![
        Value::String(mb_js_string(reaction.get("agentId"))),
        Value::String(mb_js_string(reaction.get("messageId"))),
        Value::String(actor_kind),
        Value::String(actor_agent),
    ];
    string_result(&Value::Array(key).to_string())
}

fn mb_op_stored_attachment_ids(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = record.get("message").cloned().unwrap_or(Value::Null);
    let attachments = message
        .as_object()
        .and_then(|entry| entry.get("attachments"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let ids: Vec<Value> = attachments
        .iter()
        .filter_map(|attachment| {
            let entry = attachment.as_object()?;
            let id = entry.get("id")?.as_str()?;
            Some(Value::String(id.to_string()))
        })
        .collect();
    string_result(&Value::Array(ids).to_string())
}

fn mb_renamed_keys(record: &Map<String, Value>, renames: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, entry) in record.iter() {
        let current = renames.get(key).and_then(Value::as_str);
        match current {
            None => {
                out.insert(key.clone(), entry.clone());
            }
            Some(current_name) => {
                if !record.contains_key(current_name) {
                    out.insert(current_name.to_string(), entry.clone());
                }
            }
        }
    }
    out
}

fn mb_op_with_current_agent_keys(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let value = record.get("value").and_then(Value::as_object).cloned().unwrap_or_default();
    let renames = record.get("renames").and_then(Value::as_object).cloned().unwrap_or_default();
    let renamed = mb_renamed_keys(&value, &renames);
    string_result(&Value::Object(renamed).to_string())
}

fn mb_op_to_current_actor(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let Some(value) = record.get("value").filter(|entry| entry.is_object()) else {
        return string_result("null");
    };
    let object = value.as_object().cloned().unwrap_or_default();
    let renames = record.get("renames").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut renamed = mb_renamed_keys(&object, &renames);
    if renamed.get("kind").and_then(Value::as_str) == Some("bot") {
        renamed.insert("kind".to_string(), Value::String("agent".to_string()));
    }
    string_result(&Value::Object(renamed).to_string())
}

fn mb_op_to_current_reaction(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let Some(value) = record.get("value").filter(|entry| entry.is_object()) else {
        return string_result("null");
    };
    let object = value.as_object().cloned().unwrap_or_default();
    let renames = record.get("renames").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut reaction = mb_renamed_keys(&object, &renames);
    if let Some(actor) = reaction.get("actor").cloned() {
        let actor_object = actor.as_object().cloned();
        let new_actor = match actor_object {
            Some(actor_record) => {
                let mut renamed_actor = mb_renamed_keys(&actor_record, &renames);
                if renamed_actor.get("kind").and_then(Value::as_str) == Some("bot") {
                    renamed_actor.insert("kind".to_string(), Value::String("agent".to_string()));
                }
                Value::Object(renamed_actor)
            }
            None => Value::Null,
        };
        reaction.insert("actor".to_string(), new_actor);
    }
    string_result(&Value::Object(reaction).to_string())
}

fn mb_op_to_current_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let Some(value) = record.get("value").filter(|entry| entry.is_object()) else {
        return string_result("null");
    };
    let object = value.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    for (key, entry) in object.iter() {
        if key != "senderMember" {
            out.insert(key.clone(), entry.clone());
        }
    }
    out.insert(
        "sender".to_string(),
        record.get("sender").cloned().unwrap_or(Value::Null),
    );
    if record.get("hasSenderMember") == Some(&Value::Bool(true)) {
        out.insert(
            "senderMember".to_string(),
            record.get("senderMember").cloned().unwrap_or(Value::Null),
        );
    }
    if record.get("replyToEmpty") == Some(&Value::Bool(true)) {
        out.insert("replyToMessageId".to_string(), Value::Null);
    }
    string_result(&Value::Object(out).to_string())
}

fn mb_op_reaction_params(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let reaction = record.get("reaction").cloned().unwrap_or(Value::Null);
    let key_value = {
        let key_request = serde_json::json!({ "reaction": reaction.clone() });
        mb_op_reaction_key(&key_request)?
    };
    let key_text = key_value
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or("[]")
        .to_string();
    let key_parts: Vec<Value> = serde_json::from_str::<Vec<Value>>(&key_text).unwrap_or_default();
    let mut params: Vec<Value> = key_parts;
    params.push(Value::String(mb_js_string(reaction.get("emoji"))));
    params.push(Value::String(mb_js_string(reaction.get("updatedAt"))));
    params.push(record.get("sequence").cloned().unwrap_or(Value::from(0)));
    string_result(&Value::Array(params).to_string())
}

fn mb_op_append_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let num = |key: &str| record.get(key).and_then(Value::as_i64).unwrap_or(0);
    let messages_length = num("messagesLength");
    let deliveries_length = num("deliveriesLength");
    let structure_messages = num("structureMessagesLength");
    let structure_deliveries = num("structureDeliveriesLength");
    let mut out = Map::new();
    if messages_length < structure_messages || deliveries_length < structure_deliveries {
        out.insert("append".to_string(), Value::Bool(false));
        out.insert("addedDeliveryIndexes".to_string(), Value::Array(Vec::new()));
        return string_result(&Value::Object(out).to_string());
    }
    if messages_length == structure_messages && deliveries_length == structure_deliveries {
        out.insert("append".to_string(), Value::Bool(true));
        out.insert("addedDeliveryIndexes".to_string(), Value::Array(Vec::new()));
        return string_result(&Value::Object(out).to_string());
    }
    let added_message_ids: Vec<String> = record
        .get("addedMessageIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let added_delivery_message_ids: Vec<String> = record
        .get("addedDeliveryMessageIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    if added_delivery_message_ids
        .iter()
        .any(|message_id| !added_message_ids.contains(message_id))
    {
        out.insert("append".to_string(), Value::Bool(false));
        out.insert("addedDeliveryIndexes".to_string(), Value::Array(Vec::new()));
        return string_result(&Value::Object(out).to_string());
    }
    let indexes: Vec<Value> = (0..added_delivery_message_ids.len())
        .map(|index| Value::from(index as i64))
        .collect();
    out.insert("append".to_string(), Value::Bool(true));
    out.insert("addedDeliveryIndexes".to_string(), Value::Array(indexes));
    string_result(&Value::Object(out).to_string())
}

fn mb_op_place_open_delivery_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let open_action = if flag("isActive") {
        if flag("hasOpen") { "add" } else { "create" }
    } else if flag("hasOpen") {
        "delete"
    } else {
        "none"
    };
    let failed_turn_id: Option<String> = if record.get("status").and_then(Value::as_str) == Some("failed") {
        record.get("turnId").and_then(Value::as_str).map(|text| text.to_string())
    } else {
        None
    };
    let previous: Option<String> = if flag("hasPrevious") {
        record.get("previousTurnId").and_then(Value::as_str).map(|text| text.to_string())
    } else {
        None
    };
    let failed_action = if previous == failed_turn_id && (previous.is_some() || !flag("hasPrevious")) {
        if previous.is_none() && failed_turn_id.is_none() {
            "clear-set"
        } else {
            "noop"
        }
    } else if previous.is_some() {
        if failed_turn_id.is_some() {
            "clear-set"
        } else {
            "clear"
        }
    } else {
        "set"
    };
    let mut out = Map::new();
    out.insert("openAction".to_string(), Value::String(open_action.to_string()));
    out.insert("failedAction".to_string(), Value::String(failed_action.to_string()));
    out.insert(
        "failedTurnId".to_string(),
        failed_turn_id.map(Value::String).unwrap_or(Value::Null),
    );
    string_result(&Value::Object(out).to_string())
}

fn mb_op_extend_kept_index_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let same_source = record.get("sameSource") == Some(&Value::Bool(true));
    let kept_length = record.get("keptLength").and_then(Value::as_i64);
    let source_length = record.get("sourceLength").and_then(Value::as_i64).unwrap_or(0);
    let (mode, start_index) = if same_source && kept_length == Some(source_length) {
        ("return", source_length)
    } else if same_source && kept_length.map_or(false, |length| length < source_length) {
        ("reuse", kept_length.unwrap_or(0))
    } else {
        ("create", 0)
    };
    let mut out = Map::new();
    out.insert("mode".to_string(), Value::String(mode.to_string()));
    out.insert("startIndex".to_string(), Value::from(start_index));
    string_result(&Value::Object(out).to_string())
}

fn mb_op_task_work_groups(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let deliveries = record.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let text_of = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut queued: Vec<Value> = Vec::new();
    let mut active: Vec<Value> = Vec::new();
    for delivery in &deliveries {
        let status = text_of(delivery, "status");
        if status == "queued" {
            if delivery.get("waitsPlan") != Some(&Value::Bool(true)) {
                queued.push(delivery.clone());
            }
        } else if status == "starting" || status == "running" {
            active.push(delivery.clone());
        }
    }
    let mut groups: Vec<(String, bool, Vec<Value>, Vec<Value>)> = Vec::new();
    let group_index = |groups: &mut Vec<(String, bool, Vec<Value>, Vec<Value>)>, task_id: &str| -> usize {
        match groups.iter().position(|(known, _, _, _)| known == task_id) {
            Some(index) => index,
            None => {
                groups.push((task_id.to_string(), false, Vec::new(), Vec::new()));
                groups.len() - 1
            }
        }
    };
    for delivery in &active {
        let task_id = delivery.get("taskId").and_then(Value::as_str).unwrap_or("");
        if !task_id.is_empty() {
            let at = group_index(&mut groups, task_id);
            groups[at].1 = true;
        }
    }
    queued.sort_by(|left, right| {
        let left_order = left.get("queueOrder").and_then(Value::as_f64).unwrap_or(0.0);
        let right_order = right.get("queueOrder").and_then(Value::as_f64).unwrap_or(0.0);
        left_order
            .partial_cmp(&right_order)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| text_of(left, "createdAt").cmp(&text_of(right, "createdAt")))
            .then_with(|| text_of(left, "id").cmp(&text_of(right, "id")))
    });
    let mut queued_by_task: Vec<(String, Vec<Value>)> = Vec::new();
    for delivery in &queued {
        let Some(task_id) = delivery.get("messageTaskId").and_then(Value::as_str) else {
            continue;
        };
        match queued_by_task.iter_mut().find(|(known, _)| known == task_id) {
            Some((_, items)) => items.push(delivery.clone()),
            None => queued_by_task.push((task_id.to_string(), vec![delivery.clone()])),
        }
    }
    for (task_id, items) in &queued_by_task {
        let at = group_index(&mut groups, task_id);
        for (index, delivery) in items.iter().enumerate() {
            let mut queued_message = Map::new();
            queued_message.insert("deliveryId".to_string(), Value::String(text_of(delivery, "id")));
            queued_message.insert("text".to_string(), Value::String(text_of(delivery, "messageText")));
            queued_message.insert(
                "createdAt".to_string(),
                Value::String(text_of(delivery, "messageCreatedAt")),
            );
            groups[at].2.push(Value::Object(queued_message));
            groups[at]
                .3
                .push(Value::Array(vec![Value::String(text_of(delivery, "id")), Value::from(index as i64 + 1)]));
        }
    }
    let rendered: Vec<Value> = groups
        .into_iter()
        .map(|(task_id, active_flag, queued_messages, queue)| {
            let mut out = Map::new();
            out.insert("taskId".to_string(), Value::String(task_id));
            out.insert("active".to_string(), Value::Bool(active_flag));
            out.insert("queuedMessages".to_string(), Value::Array(queued_messages));
            out.insert("queue".to_string(), Value::Array(queue));
            Value::Object(out)
        })
        .collect();
    string_result(&Value::Array(rendered).to_string())
}

fn mb_utf16_slice(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let end = limit.min(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn mb_op_runtime_work_select(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let candidates = record.get("candidates").and_then(Value::as_array).cloned().unwrap_or_default();
    let attention_limit = record.get("attentionLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let working_limit = record.get("workingLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let text_limit = record.get("textLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let mut failed: Vec<Value> = Vec::new();
    let mut working: Vec<Value> = Vec::new();
    let mut seen_failed: Vec<String> = Vec::new();
    let mut seen_working: Vec<String> = Vec::new();
    for candidate in &candidates {
        let flag = |key: &str| candidate.get(key) == Some(&Value::Bool(true));
        if !flag("listedPresent") || flag("welcome") {
            continue;
        }
        let agent_id = candidate.get("agentId").and_then(Value::as_str).unwrap_or("").to_string();
        let seen = if flag("isCurrentFailure") {
            &mut seen_failed
        } else {
            &mut seen_working
        };
        if seen.contains(&agent_id) {
            continue;
        }
        seen.push(agent_id);
        if flag("isCurrentFailure") {
            failed.push(candidate.clone());
        } else {
            working.push(candidate.clone());
        }
    }
    let mut selected: Vec<Value> = Vec::new();
    selected.extend(failed.into_iter().take(attention_limit));
    selected.extend(working.into_iter().take(working_limit));
    let mut rendered: Vec<Value> = Vec::new();
    for candidate in &selected {
        let delivery_id = candidate.get("id").and_then(Value::as_str).unwrap_or("");
        let message_id = candidate.get("messageId").and_then(Value::as_str).unwrap_or("");
        if candidate.get("messagePresent") != Some(&Value::Bool(true)) {
            return string_result(&format!("error:Mailbox message is missing: {}", message_id));
        }
        let status = candidate.get("status").and_then(Value::as_str).unwrap_or("");
        if status != "starting" && status != "running" && status != "failed" {
            return string_result(&format!(
                "error:Mailbox runtime delivery has an invalid status: {}",
                status
            ));
        }
        let text = mb_utf16_slice(candidate.get("messageText").and_then(Value::as_str).unwrap_or(""), text_limit);
        let error = candidate
            .get("error")
            .and_then(Value::as_str)
            .map(|value| Value::String(mb_utf16_slice(value, text_limit)));
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(delivery_id.to_string()));
        out.insert(
            "agentId".to_string(),
            Value::String(candidate.get("agentId").and_then(Value::as_str).unwrap_or("").to_string()),
        );
        out.insert("turnId".to_string(), candidate.get("turnId").cloned().unwrap_or(Value::Null));
        out.insert("status".to_string(), Value::String(status.to_string()));
        out.insert("text".to_string(), Value::String(text));
        out.insert("error".to_string(), error.unwrap_or(Value::Null));
        rendered.push(Value::Object(out));
    }
    string_result(&Value::Array(rendered).to_string())
}

fn mb_op_add_conversation_entries(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent_ids: Vec<String> = record
        .get("agentIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let entries = record.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for (index, agent_id) in agent_ids.iter().enumerate() {
        match entries.get(index) {
            Some(entry) if !entry.is_null() => {
                out.push(Value::Array(vec![Value::String(agent_id.clone()), entry.clone()]));
            }
            _ => {}
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn mb_serves_external(
    agent: &str,
    turn: &str,
    active_only: bool,
    seen: &mut std::collections::HashSet<String>,
    deliveries: &[Value],
    messages_by_id: &std::collections::HashMap<String, Value>,
    source_turns: &std::collections::HashMap<String, String>,
) -> bool {
    let key = format!("{agent}:{turn}");
    if seen.contains(&key) {
        return false;
    }
    seen.insert(key);
    for delivery in deliveries {
        let recipient = delivery
            .get("recipientAgentId")
            .and_then(Value::as_str)
            .unwrap_or("");
        if recipient != agent {
            continue;
        }
        let delivery_turn = delivery.get("turnId").and_then(Value::as_str);
        let status = delivery
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("");
        let turn_matches = if active_only {
            delivery_turn == Some(turn) && (status == "starting" || status == "running")
        } else {
            let previous: Vec<&str> = delivery
                .get("previousTurnIds")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let continuation: Vec<&str> = delivery
                .get("continuationTurnIds")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            delivery_turn == Some(turn) || previous.contains(&turn) || continuation.contains(&turn)
        };
        if !turn_matches {
            continue;
        }
        let message_id = delivery
            .get("messageId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(message) = messages_by_id.get(message_id) else {
            continue;
        };
        let flag_of = |item: &Value, field: &str| item.get(field) == Some(&Value::Bool(true));
        if flag_of(message, "messaging") || flag_of(message, "messagingReturn") {
            return true;
        }
        let sender_kind = message
            .get("senderKind")
            .and_then(Value::as_str)
            .unwrap_or("");
        if sender_kind == "agent" {
            if let (Some(source_turn), Some(sender_agent)) = (
                source_turns.get(message_id),
                message.get("senderAgentId").and_then(Value::as_str),
            ) {
                if mb_serves_external(
                    sender_agent,
                    source_turn,
                    false,
                    seen,
                    deliveries,
                    messages_by_id,
                    source_turns,
                ) {
                    return true;
                }
            }
        }
    }
    false
}

fn mb_op_turn_serves_external(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent_id = record
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let turn_id = record
        .get("turnId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let deliveries: Vec<Value> = record
        .get("deliveries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|delivery| {
                    if delivery.get("previousTurnIds").is_some() {
                        delivery.clone()
                    } else {
                        let mut mapped = delivery.clone();
                        if let Some(object) = mapped.as_object_mut() {
                            object.insert(
                                "previousTurnIds".to_string(),
                                delivery
                                    .get("resumeAfterUsageLimit")
                                    .and_then(|value| value.get("previousTurnIds"))
                                    .cloned()
                                    .unwrap_or_else(|| Value::Array(Vec::new())),
                            );
                            object.insert(
                                "continuationTurnIds".to_string(),
                                delivery
                                    .get("planContinuation")
                                    .and_then(|value| value.get("turnIds"))
                                    .cloned()
                                    .unwrap_or_else(|| Value::Array(Vec::new())),
                            );
                        }
                        mapped
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let mut messages_by_id: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    if let Some(messages) = record.get("messages").and_then(Value::as_array) {
        for message in messages {
            let Some(id) = message.get("id").and_then(Value::as_str) else {
                continue;
            };
            let mapped = if message.get("senderKind").is_some() {
                message.clone()
            } else {
                let mut mapped = message.clone();
                if let Some(object) = mapped.as_object_mut() {
                    let sender = object.get("sender").and_then(Value::as_object);
                    let sender_kind = sender
                        .and_then(|record| record.get("kind"))
                        .and_then(Value::as_str)
                        .map(|text| text.to_string());
                    let sender_agent_id = sender
                        .filter(|record| record.get("kind").and_then(Value::as_str) == Some("agent"))
                        .and_then(|record| record.get("agentId"))
                        .and_then(Value::as_str)
                        .map(|text| text.to_string());
                    object.insert(
                        "messaging".to_string(),
                        Value::Bool(
                            object
                                .get("messaging")
                                .is_some_and(|value| !value.is_null()),
                        ),
                    );
                    object.insert(
                        "messagingReturn".to_string(),
                        Value::Bool(
                            object
                                .get("messagingReturn")
                                .is_some_and(|value| !value.is_null()),
                        ),
                    );
                    object.insert(
                        "senderKind".to_string(),
                        sender_kind.map(Value::String).unwrap_or(Value::Null),
                    );
                    object.insert(
                        "senderAgentId".to_string(),
                        sender_agent_id.map(Value::String).unwrap_or(Value::Null),
                    );
                }
                mapped
            };
            messages_by_id.insert(id.to_string(), mapped);
        }
    }
    let mut source_turns: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(entries) = record.get("sourceTurns").and_then(Value::as_array) {
        for entry in entries {
            let pair = if let Some(pair) = entry.as_array() {
                pair.get(0)
                    .and_then(Value::as_str)
                    .zip(pair.get(1).and_then(Value::as_str))
                    .map(|(message_id, turn)| (message_id.to_string(), turn.to_string()))
            } else {
                entry
                    .get("messageId")
                    .and_then(Value::as_str)
                    .zip(entry.get("turnId").and_then(Value::as_str))
                    .map(|(message_id, turn)| (message_id.to_string(), turn.to_string()))
            };
            if let Some((message_id, turn)) = pair {
                source_turns.insert(message_id, turn);
            }
        }
    }
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let serves = mb_serves_external(
        &agent_id,
        &turn_id,
        true,
        &mut seen,
        &deliveries,
        &messages_by_id,
        &source_turns,
    );
    let mut out = Map::new();
    out.insert("serves".to_string(), Value::Bool(serves));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_finish_cancellation_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let cancel_delivery = flag("cancelDelivery");
    let edit_id_truthy = flag("editIdTruthy");
    let outcomes_present = flag("outcomesPresent");
    let persist_kind = if cancel_delivery {
        "delivery.cancelled"
    } else {
        "delivery.edit-finished"
    };
    let mut out = Map::new();
    out.insert("setCancelled".to_string(), Value::Bool(cancel_delivery));
    out.insert(
        "recordFinishedCancel".to_string(),
        Value::Bool(edit_id_truthy),
    );
    out.insert(
        "persistKind".to_string(),
        Value::String(persist_kind.to_string()),
    );
    let rollback_edit = if edit_id_truthy { "restore" } else { "delete" };
    out.insert(
        "rollbackEditId".to_string(),
        Value::String(rollback_edit.to_string()),
    );
    let rollback_outcomes = if outcomes_present { "restore" } else { "delete" };
    out.insert(
        "rollbackOutcomes".to_string(),
        Value::String(rollback_outcomes.to_string()),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_begin_queue_edit_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let status = record.get("deliveryStatus").and_then(Value::as_str);
    let existing_edit = record.get("existingEditId").and_then(Value::as_str);
    let edit_id = record
        .get("editId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let code = if status != Some("queued") {
        "notQueued"
    } else if existing_edit.is_some() && existing_edit != Some(edit_id) {
        "editedElsewhere"
    } else {
        "ok"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_retain_edit_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let status = record.get("deliveryStatus").and_then(Value::as_str);
    let delivery_edit = record.get("deliveryEditId").and_then(Value::as_str);
    let edit_id = record
        .get("editId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let draft_count = record.get("draftCount").and_then(Value::as_f64).unwrap_or(0.0);
    let max_attachments = record
        .get("maxAttachments")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let unique_count = record.get("uniqueCount").and_then(Value::as_f64).unwrap_or(0.0);
    let code = if status != Some("queued") || delivery_edit != Some(edit_id) {
        "editUnavailable"
    } else if draft_count > max_attachments || unique_count != draft_count {
        "countInvalid"
    } else {
        "ok"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_queue_grouping(request: &Value) -> Result<Value, String> {
    let computed: Option<Map<String, Value>> = (|| {
        let combined = request.get("combined")?.as_array()?;
        let execution_ids: std::collections::HashSet<String> = request
            .get("executionMessageIds")?
            .as_array()?
            .iter()
            .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
            .collect();
        let welcome_statuses: std::collections::HashSet<String> = request
            .get("welcomePendingStatuses")?
            .as_array()?
            .iter()
            .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
            .collect();
        let mut messages_by_id: std::collections::HashMap<String, &Map<String, Value>> =
            std::collections::HashMap::new();
        for message in request.get("messages")?.as_array()? {
            if let (Some(id), Some(object)) =
                (message.get("id").and_then(Value::as_str), message.as_object())
            {
                messages_by_id.insert(id.to_string(), object);
            }
        }
        let per_agent: Vec<Value> = combined
            .iter()
            .map(|group| {
                let agent_id = group.get(0).and_then(Value::as_str).unwrap_or("");
                let deliveries: Vec<Value> = group
                    .get(1)
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .map(|delivery| {
                                let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
                                serde_json::json!({
                                    "messageId": delivery.get("messageId").cloned().unwrap_or(Value::Null),
                                    "welcomePending": welcome_statuses.contains(
                                        delivery.get("status").and_then(Value::as_str).unwrap_or("")
                                    ),
                                    "welcomeMessage": messages_by_id
                                        .get(message_id)
                                        .and_then(|message| message.get("welcome"))
                                        == Some(&Value::Bool(true)),
                                    "isExecution": execution_ids.contains(message_id),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                serde_json::json!({"agentId": agent_id, "deliveries": deliveries})
            })
            .collect();
        let mut map = Map::new();
        map.insert("perAgent".to_string(), Value::Array(per_agent));
        Some(map)
    })();
    let record = computed.unwrap_or_else(|| request.as_object().cloned().unwrap_or_default());
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut welcomes: Vec<Value> = Vec::new();
    let mut open_indices: Vec<Value> = Vec::new();
    if let Some(per_agent) = record.get("perAgent").and_then(Value::as_array) {
        for group in per_agent {
            let agent_id = group
                .get("agentId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut indices: Vec<Value> = Vec::new();
            if let Some(deliveries) = group.get("deliveries").and_then(Value::as_array) {
                for (position, delivery) in deliveries.iter().enumerate() {
                    if flag_of(delivery, "welcomePending") && flag_of(delivery, "welcomeMessage") {
                        if !welcomes.contains(&Value::String(agent_id.clone())) {
                            welcomes.push(Value::String(agent_id.clone()));
                        }
                    }
                    if flag_of(delivery, "isExecution") {
                        continue;
                    }
                    indices.push(Value::from(position));
                }
            }
            let mut entry = Map::new();
            entry.insert("agentId".to_string(), Value::String(agent_id));
            entry.insert("indices".to_string(), Value::Array(indices));
            open_indices.push(Value::Object(entry));
        }
    }
    let mut out = Map::new();
    out.insert("welcomes".to_string(), Value::Array(welcomes));
    out.insert("openIndices".to_string(), Value::Array(open_indices));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_list_stored_files_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut first_recipient: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(deliveries) = record.get("deliveries").and_then(Value::as_array) {
        for delivery in deliveries {
            let message_id = delivery
                .get("messageId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let recipient = delivery
                .get("recipientAgentId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            first_recipient.entry(message_id).or_insert(recipient);
        }
    }
    let mut files: Vec<Value> = Vec::new();
    if let Some(messages) = record.get("messages").and_then(Value::as_array) {
        for message in messages {
            let message_id = message
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let sender_kind = message
                .get("senderKind")
                .and_then(Value::as_str)
                .unwrap_or("");
            let agent_id = if sender_kind == "agent" {
                message.get("senderAgentId").and_then(Value::as_str).map(|text| text.to_string())
            } else {
                first_recipient.get(&message_id).cloned()
            };
            let created_at = message.get("createdAt").and_then(Value::as_f64).unwrap_or(0.0);
            if let Some(attachments) = message.get("files").and_then(Value::as_array) {
                for attachment in attachments {
                    if attachment.get("deleted") == Some(&Value::Bool(true)) {
                        continue;
                    }
                    let mut entry = Map::new();
                    entry.insert(
                        "attachment".to_string(),
                        attachment.get("summary").cloned().unwrap_or(Value::Null),
                    );
                    entry.insert(
                        "path".to_string(),
                        Value::String(
                            attachment
                                .get("path")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        ),
                    );
                    entry.insert(
                        "source".to_string(),
                        Value::String("attachment".to_string()),
                    );
                    entry.insert("messageId".to_string(), Value::String(message_id.clone()));
                    entry.insert(
                        "agentId".to_string(),
                        agent_id.clone().map(Value::String).unwrap_or(Value::Null),
                    );
                    entry.insert("createdAt".to_string(), Value::from(created_at));
                    files.push(Value::Object(entry));
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("files".to_string(), Value::Array(files));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_user_request_of_reply(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let start_id = record
        .get("startMessageId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut messages_by_id: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    if let Some(messages) = record.get("messages").and_then(Value::as_array) {
        for message in messages {
            if let Some(id) = message.get("id").and_then(Value::as_str) {
                messages_by_id.insert(id.to_string(), message.clone());
            }
        }
    }
    let mut request_of: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(entries) = record.get("requestOf").and_then(Value::as_array) {
        for entry in entries {
            if let (Some(message_id), Some(request_id)) = (
                entry.get("messageId").and_then(Value::as_str),
                entry.get("requestId").and_then(Value::as_str),
            ) {
                request_of.insert(message_id.to_string(), request_id.to_string());
            }
        }
    }
    let mut source_turns: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(entries) = record.get("sourceTurns").and_then(Value::as_array) {
        for entry in entries {
            let pair = if let Some(pair) = entry.as_array() {
                pair
                    .get(0)
                    .and_then(Value::as_str)
                    .zip(pair.get(1).and_then(Value::as_str))
                    .map(|(message_id, turn_id)| (message_id.to_string(), turn_id.to_string()))
            } else {
                entry
                    .get("messageId")
                    .and_then(Value::as_str)
                    .zip(entry.get("turnId").and_then(Value::as_str))
                    .map(|(message_id, turn_id)| (message_id.to_string(), turn_id.to_string()))
            };
            if let Some((message_id, turn_id)) = pair {
                source_turns.insert(message_id, turn_id);
            }
        }
    }
    let deliveries: Vec<Value> = record
        .get("deliveries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|delivery| {
                    if delivery.get("previousTurnIds").is_some() {
                        delivery.clone()
                    } else {
                        serde_json::json!({
                            "messageId": delivery.get("messageId").cloned().unwrap_or(Value::Null),
                            "turnId": delivery.get("turnId").cloned().unwrap_or(Value::Null),
                            "previousTurnIds": delivery
                                .get("resumeAfterUsageLimit")
                                .and_then(|value| value.get("previousTurnIds"))
                                .cloned()
                                .unwrap_or_else(|| Value::Array(Vec::new())),
                            "continuationTurnIds": delivery
                                .get("planContinuation")
                                .and_then(|value| value.get("turnIds"))
                                .cloned()
                                .unwrap_or_else(|| Value::Array(Vec::new())),
                        })
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let is_answer = |message: &Value| {
        if let Some(flag) = message.get("isAnswer").and_then(Value::as_bool) {
            return flag;
        }
        message
            .as_object()
            .is_some_and(|record| mb_is_teammate_reply(record) && record.get("expectsReply") == Some(&Value::Bool(false)))
    };
    let sender_kind = |message_id: &str| -> String {
        messages_by_id
            .get(message_id)
            .and_then(|message| {
                message
                    .get("senderKind")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        message
                            .get("sender")
                            .and_then(|sender| sender.get("kind"))
                            .and_then(Value::as_str)
                    })
            })
            .unwrap_or("")
            .to_string()
    };
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut reply_id = start_id;
    let mut found_turn: Option<String> = None;
    loop {
        let Some(reply) = messages_by_id.get(&reply_id) else {
            break;
        };
        if !is_answer(reply) || seen.contains(&reply_id) {
            break;
        }
        seen.insert(reply_id.clone());
        let turn_id = request_of
            .get(&reply_id)
            .and_then(|request_id| source_turns.get(request_id).cloned());
        let Some(turn_id) = turn_id else {
            break;
        };
        let started: Vec<&Value> = deliveries
            .iter()
            .filter(|delivery| {
                let delivery_turn = delivery.get("turnId").and_then(Value::as_str);
                let previous: Vec<&str> = delivery
                    .get("previousTurnIds")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let continuation: Vec<&str> = delivery
                    .get("continuationTurnIds")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                delivery_turn == Some(turn_id.as_str())
                    || previous.contains(&turn_id.as_str())
                    || continuation.contains(&turn_id.as_str())
            })
            .collect();
        let from_user = started.iter().any(|delivery| {
            let message_id = delivery
                .get("messageId")
                .and_then(Value::as_str)
                .unwrap_or("");
            sender_kind(message_id) == "user"
        });
        if from_user {
            found_turn = Some(turn_id);
            break;
        }
        let next_reply = started.iter().find_map(|delivery| {
            let message_id = delivery
                .get("messageId")
                .and_then(Value::as_str)
                .unwrap_or("");
            let message = messages_by_id.get(message_id)?;
            if is_answer(message) && request_of.contains_key(message_id) {
                Some(message_id.to_string())
            } else {
                None
            }
        });
        let Some(next_id) = next_reply else {
            break;
        };
        reply_id = next_id;
    }
    let mut out = Map::new();
    out.insert("found".to_string(), Value::Bool(found_turn.is_some()));
    out.insert(
        "turnId".to_string(),
        found_turn.map(Value::String).unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_conversation_index_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let reuse = !flag("unsaved")
        && flag("keptPresent")
        && flag("sameState")
        && flag("sameMessages")
        && flag("sameDeliveries")
        && flag("sameIdempotency");
    let mut out = Map::new();
    out.insert("reuseKept".to_string(), Value::Bool(reuse));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_start_run_guards(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let start_index = record.get("startIndex").and_then(Value::as_f64).unwrap_or(-1.0);
    let first_ok = if flag("variantUser") {
        flag("firstFromPerson")
    } else {
        flag("firstPlainOwnTask")
    };
    let code = if !flag("nextFound") || !first_ok || start_index < 0.0 {
        "empty"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_answers_handled(request: &Value) -> Result<Value, String> {
    let computed: Option<Map<String, Value>> = (|| {
        let deliveries = request.get("deliveries")?.as_array()?;
        let messages = request.get("messages")?.as_array()?;
        let position = request.get("position")?.as_i64()?;
        let failed: std::collections::HashSet<String> = request
            .get("failedNoteIds")?
            .as_array()?
            .iter()
            .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
            .collect();
        let mut by_id: std::collections::HashMap<String, &Map<String, Value>> = std::collections::HashMap::new();
        for message in messages {
            if let (Some(id), Some(object)) = (message.get("id").and_then(Value::as_str), message.as_object()) {
                by_id.insert(id.to_string(), object);
            }
        }
        let delivery = request.get("delivery").and_then(Value::as_object);
        let reply = delivery
            .and_then(|record| record.get("messageId"))
            .and_then(Value::as_str)
            .and_then(|id| by_id.get(id).copied());
        let agent_id = |record: &Map<String, Value>| -> String {
            record
                .get("sender")
                .and_then(Value::as_object)
                .and_then(|sender| sender.get("agentId"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let is_answer = |record: &Map<String, Value>| -> bool {
            mb_is_teammate_reply(record) && record.get("expectsReply") == Some(&Value::Bool(false))
        };
        let earlier: Vec<Value> = if position > 0 {
            deliveries
                .iter()
                .take(position as usize)
                .map(|entry| {
                    let answer = entry
                        .get("messageId")
                        .and_then(Value::as_str)
                        .and_then(|id| by_id.get(id).copied());
                    serde_json::json!({
                        "status": entry.get("status").and_then(Value::as_str).unwrap_or(""),
                        "turnId": entry.get("turnId").cloned().unwrap_or(Value::Null),
                        "answerFound": answer.is_some(),
                        "answerIsAnswer": answer.is_some_and(is_answer),
                        "answerFailedNote": answer.is_some_and(|record| {
                            failed.contains(record.get("id").and_then(Value::as_str).unwrap_or(""))
                        }),
                        "answersSame": answer.is_some_and(|record| {
                            is_answer(record)
                                && reply.is_some_and(|first| {
                                    first
                                        .get("sender")
                                        .and_then(|sender| sender.get("kind"))
                                        .and_then(Value::as_str)
                                        == Some("agent")
                                        && agent_id(first) == agent_id(record)
                                        && record.get("replyToMessageId") == first.get("replyToMessageId")
                                })
                        }),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut map = Map::new();
        map.insert("deliveryFound".to_string(), Value::Bool(delivery.is_some()));
        map.insert("replyFound".to_string(), Value::Bool(reply.is_some()));
        map.insert(
            "replyIsTeammate".to_string(),
            Value::Bool(reply.is_some_and(mb_is_teammate_reply)),
        );
        map.insert("position".to_string(), Value::from(position));
        map.insert(
            "deliveryTurnId".to_string(),
            delivery
                .and_then(|record| record.get("turnId"))
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null),
        );
        map.insert("earlier".to_string(), Value::Array(earlier));
        Some(map)
    })();
    let record = computed.unwrap_or_else(|| request.as_object().cloned().unwrap_or_default());
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let position = record.get("position").and_then(Value::as_f64).unwrap_or(-1.0);
    let delivery_turn = record
        .get("deliveryTurnId")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let mut handled = false;
    if flag("deliveryFound") && flag("replyFound") && flag("replyIsTeammate") && position > 0.0 {
        if let Some(earlier) = record.get("earlier").and_then(Value::as_array) {
            for entry in earlier {
                let status = entry.get("status").and_then(Value::as_str).unwrap_or("");
                let turn = entry.get("turnId").and_then(Value::as_str);
                let flag_of = |key: &str| entry.get(key) == Some(&Value::Bool(true));
                if status == "completed"
                    && turn.is_some()
                    && turn.map(|text| text.to_string()) != delivery_turn
                    && flag_of("answerFound")
                    && flag_of("answerIsAnswer")
                    && !flag_of("answerFailedNote")
                    && flag_of("answersSame")
                {
                    handled = true;
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("handled".to_string(), Value::Bool(handled));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_side_thread_waits(request: &Value) -> Result<Value, String> {
    let computed: Option<Map<String, Value>> = (|| {
        let message = request.get("message")?.as_object()?;
        let messages = request.get("messages")?.as_array()?;
        let deliveries = request.get("deliveries")?.as_array()?;
        let sender = message.get("sender").and_then(Value::as_object);
        let agent_id = |record: &Map<String, Value>| -> Option<String> {
            let sender = record.get("sender")?.as_object()?;
            if sender.get("kind").and_then(Value::as_str) != Some("agent") {
                return None;
            }
            sender.get("agentId").and_then(Value::as_str).map(|text| text.to_string())
        };
        let slim_messages: Vec<Value> = messages
            .iter()
            .map(|entry| {
                let object = entry.as_object();
                serde_json::json!({
                    "id": entry.get("id").cloned().unwrap_or(Value::Null),
                    "senderTaskId": entry.get("senderTaskId").cloned().unwrap_or(Value::Null),
                    "senderKind": object
                        .and_then(|record| record.get("sender"))
                        .and_then(|sender| sender.get("kind"))
                        .cloned()
                        .unwrap_or(Value::Null),
                    "senderAgentId": object.and_then(agent_id).map(Value::String),
                    "expectsReplyNotFalse": entry.get("expectsReply") != Some(&Value::Bool(false)),
                })
            })
            .collect();
        let slim_deliveries: Vec<Value> = deliveries
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "messageId": entry.get("messageId").cloned().unwrap_or(Value::Null),
                    "recipientAgentId": entry.get("recipientAgentId").cloned().unwrap_or(Value::Null),
                })
            })
            .collect();
        let slim_answers: Vec<Value> = messages
            .iter()
            .map(|entry| {
                let object = entry.as_object();
                serde_json::json!({
                    "isAnswer": object.is_some_and(|record| {
                        mb_is_teammate_reply(record) && record.get("expectsReply") == Some(&Value::Bool(false))
                    }),
                    "senderAgentId": object.and_then(agent_id).map(Value::String),
                    "replyToMessageId": entry.get("replyToMessageId").cloned().unwrap_or(Value::Null),
                })
            })
            .collect();
        let mut map = Map::new();
        map.insert(
            "hasSenderTask".to_string(),
            Value::Bool(
                message
                    .get("senderTaskId")
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.is_empty()),
            ),
        );
        map.insert(
            "senderIsAgent".to_string(),
            Value::Bool(sender.and_then(|record| record.get("kind")).and_then(Value::as_str) == Some("agent")),
        );
        map.insert(
            "senderTaskId".to_string(),
            message
                .get("senderTaskId")
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null),
        );
        map.insert(
            "senderAgentId".to_string(),
            agent_id(message).map(Value::String).unwrap_or(Value::Null),
        );
        map.insert("messages".to_string(), Value::Array(slim_messages));
        map.insert("deliveries".to_string(), Value::Array(slim_deliveries));
        map.insert("answers".to_string(), Value::Array(slim_answers));
        map.insert("agentId".to_string(), request.get("agentId").cloned().unwrap_or(Value::Null));
        Some(map)
    })();
    let record = computed.unwrap_or_else(|| request.as_object().cloned().unwrap_or_default());
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let sender_task = record
        .get("senderTaskId")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let sender_agent = record
        .get("senderAgentId")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let agent_id = record
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut waits = false;
    if flag("hasSenderTask") && flag("senderIsAgent") {
        let sender_task = sender_task.as_deref().unwrap_or("");
        let sender_agent = sender_agent.as_deref().unwrap_or("");
        let messages = record
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let deliveries = record
            .get("deliveries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let answers = record
            .get("answers")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
        for request_message in &messages {
            if request_message.get("senderTaskId").and_then(Value::as_str) != Some(sender_task) {
                continue;
            }
            if request_message.get("senderKind").and_then(Value::as_str) != Some("agent") {
                continue;
            }
            if request_message.get("senderAgentId").and_then(Value::as_str) != Some(sender_agent) {
                continue;
            }
            if !flag_of(request_message, "expectsReplyNotFalse") {
                continue;
            }
            let request_id = request_message
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("");
            let delivered = deliveries.iter().any(|delivery| {
                delivery.get("messageId").and_then(Value::as_str) == Some(request_id)
                    && delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
            });
            if !delivered {
                continue;
            }
            let answered = answers.iter().any(|answer| {
                flag_of(answer, "isAnswer")
                    && answer.get("senderAgentId").and_then(Value::as_str) == Some(agent_id)
                    && answer.get("replyToMessageId").and_then(Value::as_str) == Some(request_id)
            });
            if !answered {
                waits = true;
                break;
            }
        }
    }
    let mut out = Map::new();
    out.insert("waits".to_string(), Value::Bool(waits));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_has_own_reply(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let turn_id = record
        .get("turnId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let auto_prefix = record
        .get("autoPrefix")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let failed_prefix = record
        .get("failedPrefix")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut has_reply = false;
    if flag("hasTurn") {
        let replies: std::collections::HashSet<String> = record
            .get("replies")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|text| text.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let mut turn_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
        turn_ids.insert(turn_id);
        if let Some(previous) = record.get("previousTurnIds").and_then(Value::as_array) {
            for item in previous.iter().filter_map(Value::as_str) {
                turn_ids.insert(item.to_string());
            }
        }
        if let Some(entries) = record.get("idempotencyEntries").and_then(Value::as_array) {
            for entry in entries {
                let key = entry.get("key").and_then(Value::as_str).unwrap_or("");
                let message_id = entry.get("messageId").and_then(Value::as_str).unwrap_or("");
                if !replies.contains(message_id) {
                    continue;
                }
                if key.starts_with(&auto_prefix) || key.starts_with(&failed_prefix) {
                    continue;
                }
                let parts: Vec<&str> = key.split(':').collect();
                let segment = if parts.len() >= 2 {
                    parts[parts.len() - 2]
                } else {
                    ""
                };
                if turn_ids.contains(segment) {
                    has_reply = true;
                    break;
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("hasReply".to_string(), Value::Bool(has_reply));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_pending_returns(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let linked_ids: std::collections::HashSet<String> = record
        .get("linkedIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect()
        })
        .unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut by_agent: std::collections::HashMap<String, Map<String, Value>> = std::collections::HashMap::new();
    let set_request = |order: &mut Vec<String>, by_agent: &mut std::collections::HashMap<String, Map<String, Value>>, agent_id: String, entry: Map<String, Value>| {
        if !by_agent.contains_key(&agent_id) {
            order.push(agent_id.clone());
        }
        by_agent.insert(agent_id, entry);
    };
    if let Some(linked) = record.get("linked").and_then(Value::as_array) {
        for delivery in linked {
            let agent_id = delivery
                .get("agentId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let lane = delivery
                .get("lane")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let status = delivery
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut entry = Map::new();
            entry.insert("agentId".to_string(), Value::String(agent_id.clone()));
            entry.insert("lane".to_string(), Value::String(lane.clone()));
            if status != "queued" {
                entry.insert("started".to_string(), Value::Bool(true));
                entry.insert("behindOtherWork".to_string(), Value::Bool(false));
                set_request(&mut order, &mut by_agent, agent_id, entry);
                continue;
            }
            if by_agent.contains_key(&agent_id) {
                continue;
            }
            let first_queued_id = delivery.get("firstQueuedId").and_then(Value::as_str);
            let lane_active = delivery.get("laneActive") == Some(&Value::Bool(true));
            let behind = lane_active
                || first_queued_id.is_some_and(|first| !linked_ids.contains(first));
            entry.insert("started".to_string(), Value::Bool(false));
            entry.insert("behindOtherWork".to_string(), Value::Bool(behind));
            set_request(&mut order, &mut by_agent, agent_id, entry);
        }
    }
    let mut requests: Vec<Value> = Vec::new();
    for agent_id in &order {
        if let Some(entry) = by_agent.get(agent_id) {
            requests.push(Value::Object(entry.clone()));
        }
    }
    let mut out = Map::new();
    out.insert("requests".to_string(), Value::Array(requests));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_saved_generation(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("hasUnsaved") {
        "unsavedNull"
    } else if flag("sourcePresent")
        && flag("sameMessages")
        && flag("sameDeliveries")
        && flag("sameIdempotency")
    {
        "reuse"
    } else {
        "bump"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_attachment_paths(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let wanted: std::collections::HashSet<String> = record
        .get("attachmentIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect()
        })
        .unwrap_or_default();
    let wanted_count = wanted.len();
    let mut paths: Vec<Value> = Vec::new();
    let mut present: std::collections::HashSet<String> = std::collections::HashSet::new();
    let take = |paths: &mut Vec<Value>, present: &mut std::collections::HashSet<String>, item: &Value| {
        let deleted = item.get("deleted") == Some(&Value::Bool(true));
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        if !deleted && wanted.contains(id) && !present.contains(id) {
            present.insert(id.to_string());
            let mut entry = Map::new();
            entry.insert("id".to_string(), Value::String(id.to_string()));
            entry.insert(
                "path".to_string(),
                Value::String(
                    item.get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            paths.push(Value::Object(entry));
        }
    };
    if let Some(staged) = record.get("stagedEntries").and_then(Value::as_array) {
        for entry in staged {
            let id = entry.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if present.insert(id.clone()) {
                let mut path_entry = Map::new();
                path_entry.insert("id".to_string(), Value::String(id));
                path_entry.insert(
                    "path".to_string(),
                    Value::String(
                        entry
                            .get("path")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    ),
                );
                paths.push(Value::Object(path_entry));
            }
        }
    }
    if let Some(drafts) = record.get("drafts").and_then(Value::as_array) {
        for draft in drafts {
            take(&mut paths, &mut present, draft);
        }
    }
    let mut complete = false;
    if let Some(messages) = record.get("messages").and_then(Value::as_array) {
        for message in messages {
            if paths.len() == wanted_count {
                complete = true;
                break;
            }
            if let Some(attachments) = message.get("attachments").and_then(Value::as_array) {
                for attachment in attachments {
                    take(&mut paths, &mut present, attachment);
                }
            }
            if let Some(voice) = message.get("voiceRecording").filter(|value| !value.is_null()) {
                take(&mut paths, &mut present, voice);
            }
        }
    }
    if !complete {
        if let Some(generated) = record.get("generated").and_then(Value::as_array) {
            for item in generated {
                take(&mut paths, &mut present, item);
            }
        }
    }
    let mut out = Map::new();
    out.insert("entries".to_string(), Value::Array(paths));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_answer_return(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let recipients_count = match record.get("recipients") {
        Some(Value::Array(items)) => items.len() as f64,
        _ => record
            .get("recipientsCount")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
    };
    let computed_origins: Option<Vec<Value>> = (|| {
        let requests = record.get("requests")?.as_array()?;
        let first_recipient = record
            .get("recipients")?
            .as_array()?
            .first()
            .and_then(Value::as_str)
            .unwrap_or("");
        Some(
            requests
                .iter()
                .map(|entry| {
                    let origin = entry.as_object().and_then(|request| {
                        let sender = request.get("sender")?.as_object()?;
                        if sender.get("kind").and_then(Value::as_str) != Some("agent")
                            || sender.get("agentId").and_then(Value::as_str) != Some(first_recipient)
                        {
                            return None;
                        }
                        request.get("messagingReturn").filter(|value| !value.is_null())
                    });
                    serde_json::json!({
                        "hasOrigin": origin.is_some(),
                        "linkId": origin.and_then(|value| value.get("linkId")).and_then(Value::as_str).map(|text| Value::String(text.to_string())).unwrap_or(Value::Null),
                        "platformMessageId": origin.and_then(|value| value.get("platformMessageId")).and_then(Value::as_str).map(|text| Value::String(text.to_string())).unwrap_or(Value::Null),
                        "originValue": origin.cloned().unwrap_or(Value::Null),
                    })
                })
                .collect(),
        )
    })();
    let origins = computed_origins.unwrap_or_else(|| {
        record
            .get("origins")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    });
    let text_of = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .map(|text| text.to_string())
    };
    let first = origins.first();
    let first_link = first.and_then(|entry| text_of(entry, "linkId"));
    let first_platform = first.and_then(|entry| text_of(entry, "platformMessageId"));
    let mut found = false;
    let mut origin_value = Value::Null;
    if recipients_count == 1.0 {
        if let (Some(first_entry), Some(first_link_id)) = (first, first_link.clone()) {
            let first_platform_id = first_platform.clone().unwrap_or_default();
            let mismatch = origins.iter().any(|entry| {
                text_of(entry, "linkId") != Some(first_link_id.clone())
                    || text_of(entry, "platformMessageId").unwrap_or_default() != first_platform_id
            });
            if !mismatch {
                found = true;
                origin_value = first_entry.get("originValue").cloned().unwrap_or(Value::Null);
            }
        }
    }
    let mut out = Map::new();
    out.insert("found".to_string(), Value::Bool(found));
    out.insert("origin".to_string(), origin_value);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_conversation_structure_reuse(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let reuse = flag("keptPresent")
        && flag("sameMessages")
        && flag("sameDeliveries")
        && flag("appendable");
    let mut out = Map::new();
    out.insert("reuse".to_string(), Value::Bool(reuse));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_task_request_extend(request: &Value) -> Result<Value, String> {
    let computed: Option<Map<String, Value>> = (|| {
        let deliveries = request.get("deliveries")?.as_array()?;
        let by_id = request.get("messagesById")?.as_object()?;
        let messages_length = request.get("messagesLength").and_then(Value::as_f64).unwrap_or(0.0);
        let kept = request.get("kept").cloned().unwrap_or(Value::Null);
        let kept_obj = kept.as_object();
        let kept_messages = kept_obj
            .and_then(|record| record.get("messagesLength"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let kept_deliveries = kept_obj
            .and_then(|record| record.get("deliveriesLength"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let slice_entries: Vec<Value> = deliveries
            .iter()
            .map(|delivery| {
                let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
                let message = by_id.get(message_id).and_then(Value::as_object);
                let is_task = message.is_some_and(|record| {
                    let task_id = record.get("senderTaskId").and_then(Value::as_str).unwrap_or("");
                    let sender_kind = record
                        .get("sender")
                        .and_then(|sender| sender.get("kind"))
                        .and_then(Value::as_str);
                    !task_id.is_empty() && sender_kind == Some("agent") && record.get("expectsReply") != Some(&Value::Bool(false))
                });
                serde_json::json!({"messageFound": message.is_some(), "isTaskRequest": is_task})
            })
            .collect();
        let mut map = Map::new();
        map.insert("keptPresent".to_string(), Value::Bool(kept_obj.is_some()));
        map.insert("sameMessages".to_string(), request.get("sameMessages").cloned().unwrap_or(Value::Null));
        map.insert("sameDeliveries".to_string(), request.get("sameDeliveries").cloned().unwrap_or(Value::Null));
        map.insert("keptMessagesLengthLte".to_string(), Value::Bool(kept_messages <= messages_length));
        map.insert(
            "keptDeliveriesLengthLte".to_string(),
            Value::Bool(kept_deliveries <= deliveries.len() as f64),
        );
        map.insert(
            "orphansZero".to_string(),
            Value::Bool(kept_obj.and_then(|record| record.get("orphans")).and_then(Value::as_f64) == Some(0.0)),
        );
        map.insert("keptMessagesComplete".to_string(), Value::Bool(kept_messages == messages_length));
        map.insert("keptDeliveriesLength".to_string(), Value::from(kept_deliveries));
        map.insert("sliceEntries".to_string(), Value::Array(slice_entries));
        Some(map)
    })();
    let record = computed.unwrap_or_else(|| request.as_object().cloned().unwrap_or_default());
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let extendable = flag("keptPresent")
        && flag("sameMessages")
        && flag("sameDeliveries")
        && flag("keptMessagesLengthLte")
        && flag("keptDeliveriesLengthLte")
        && (flag("orphansZero") || flag("keptMessagesComplete"));
    let start_length = if extendable {
        record.get("keptDeliveriesLength").and_then(Value::as_f64).unwrap_or(0.0)
    } else {
        0.0
    };
    let mut added_indices: Vec<Value> = Vec::new();
    let mut orphan_delta = 0.0;
    if let Some(entries) = record.get("sliceEntries").and_then(Value::as_array) {
        for (offset, entry) in entries.iter().enumerate() {
            if entry.get("messageFound") != Some(&Value::Bool(true)) {
                orphan_delta += 1.0;
            } else if entry.get("isTaskRequest") == Some(&Value::Bool(true)) {
                added_indices.push(Value::from(offset));
            }
        }
    }
    let mut out = Map::new();
    out.insert("extendable".to_string(), Value::Bool(extendable));
    out.insert("startLength".to_string(), Value::from(start_length));
    out.insert("addedIndices".to_string(), Value::Array(added_indices));
    out.insert("orphanDelta".to_string(), Value::from(orphan_delta));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_open_index_start(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let reuse = flag("keptPresent") && flag("sameSource") && flag("keptLengthLte");
    let start = if reuse {
        record.get("keptLength").and_then(Value::as_f64).unwrap_or(0.0)
    } else {
        0.0
    };
    let mut out = Map::new();
    out.insert("reuseKept".to_string(), Value::Bool(reuse));
    out.insert("startPosition".to_string(), Value::from(start));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_lane_of(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|value| value.to_string())
    };
    let raw_mode = request.get("message").is_some();
    let message = request.get("message").and_then(Value::as_object);
    let has_task = if raw_mode {
        message.and_then(|record| record.get("taskId")).and_then(Value::as_str).is_some_and(|text| !text.is_empty())
    } else {
        flag("hasTaskId")
    };
    let has_channel = if raw_mode {
        message.and_then(|record| record.get("channelId")).and_then(Value::as_str).is_some_and(|text| !text.is_empty())
    } else {
        flag("hasChannelId")
    };
    let messaging_present = if raw_mode {
        message.is_some_and(|record| record.get("messaging").is_some_and(|value| !value.is_null()))
    } else {
        flag("messagingPresent")
    };
    let lane = if has_task {
        if raw_mode {
            message.and_then(|record| record.get("taskId")).and_then(Value::as_str).map(|text| text.to_string())
        } else {
            text("taskId")
        }
    } else if has_channel {
        if raw_mode {
            message
                .and_then(|record| record.get("channelId"))
                .and_then(Value::as_str)
                .map(|channel_id| format!("\u{1}channel:{channel_id}"))
        } else {
            text("channelLaneText")
        }
    } else if messaging_present && flag("usesMessagingLane") {
        text("messagingLane")
    } else {
        None
    };
    let mut out = Map::new();
    out.insert(
        "lane".to_string(),
        lane.map(Value::String).unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_awaited_candidates(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let awaited_states: std::collections::HashSet<String> = record
        .get("awaitedStates")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect()
        })
        .unwrap_or_default();
    let mut candidates: Vec<Value> = Vec::new();
    if let Some(requests) = record.get("requests").and_then(Value::as_array) {
        for entry in requests {
            let status = entry
                .get("deliveryStatus")
                .and_then(Value::as_str)
                .unwrap_or("");
            let completed = status == "completed";
            let candidate_status: Option<String> = if completed {
                Some("running".to_string())
            } else if awaited_states.contains(status) {
                Some(status.to_string())
            } else {
                None
            };
            let Some(candidate_status) = candidate_status else {
                continue;
            };
            let mut request_entry = Map::new();
            request_entry.insert(
                "deliveryId".to_string(),
                Value::String(
                    entry
                        .get("deliveryId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            request_entry.insert(
                "senderAgentId".to_string(),
                entry
                    .get("senderAgentId")
                    .and_then(Value::as_str)
                    .map(|text| Value::String(text.to_string()))
                    .unwrap_or(Value::Null),
            );
            request_entry.insert(
                "taskId".to_string(),
                entry
                    .get("taskId")
                    .and_then(Value::as_str)
                    .map(|text| Value::String(text.to_string()))
                    .unwrap_or(Value::Null),
            );
            request_entry.insert(
                "messageId".to_string(),
                Value::String(
                    entry
                        .get("messageId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            request_entry.insert(
                "recipientAgentId".to_string(),
                Value::String(
                    entry
                        .get("recipientAgentId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            request_entry.insert("status".to_string(), Value::String(candidate_status));
            let mut candidate = Map::new();
            candidate.insert("completed".to_string(), Value::Bool(completed));
            candidate.insert("request".to_string(), Value::Object(request_entry));
            candidates.push(Value::Object(candidate));
        }
    }
    let mut out = Map::new();
    out.insert("candidates".to_string(), Value::Array(candidates));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_conversation_selection(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let limit = record.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
    let mut selected: Vec<Value> = Vec::new();
    let mut completed_count = 0.0;
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        for (position, entry) in entries.iter().enumerate().rev() {
            if entry.get("present") != Some(&Value::Bool(true)) {
                continue;
            }
            let active = flag_of(entry, "active");
            if !active && flag_of(entry, "beforeFromCreatedAt") {
                continue;
            }
            if !active && completed_count >= limit {
                continue;
            }
            selected.push(Value::from(position));
            if !active {
                completed_count += 1.0;
            }
        }
    }
    let mut out = Map::new();
    out.insert("selectedIndices".to_string(), Value::Array(selected));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_outgoing_classification(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let outgoing = flag("senderIsAgentSelf") && !flag("onlyToSelf");
    let mut out = Map::new();
    out.insert("outgoing".to_string(), Value::Bool(outgoing));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_answered_in_report(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut answered = false;
    if record.get("requesterFound") == Some(&Value::Bool(true)) {
        if let Some(deliveries) = record.get("deliveries").and_then(Value::as_array) {
            for delivery in deliveries {
                if flag_of(delivery, "recipientMatches")
                    && flag_of(delivery, "statusCompleted")
                    && flag_of(delivery, "turnPresent")
                    && flag_of(delivery, "reportTaskMatches")
                    && flag_of(delivery, "reportHoldsRequest")
                    && flag_of(delivery, "hasAgentMessage")
                {
                    answered = true;
                    break;
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("answered".to_string(), Value::Bool(answered));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mb_op_plain_own_task_report(request: &Value) -> Result<Value, String> {
    let computed: Option<Map<String, Value>> = (|| {
        let message = request.get("message")?.as_object()?;
        let delivery = request.get("delivery")?.as_object()?;
        let sender = message.get("sender").and_then(Value::as_object);
        let present = |record: &Map<String, Value>, key: &str| {
            record.get(key).is_some_and(|value| !value.is_null())
        };
        let count = |key: &str| match message.get(key) {
            Some(Value::Array(items)) => items.len() as f64,
            _ => 0.0,
        };
        let prefix = request.get("restartedPrefix").and_then(Value::as_str).unwrap_or("");
        let delivery_id = delivery.get("id").and_then(Value::as_str).unwrap_or("");
        let idempotency_key = format!("{prefix}{delivery_id}");
        let idempotency_undefined = !request
            .get("idempotency")
            .and_then(Value::as_object)
            .is_some_and(|record| record.contains_key(&idempotency_key));
        let mut map = Map::new();
        macro_rules! put {
            ($key:expr, $value:expr $(,)?) => {
                map.insert($key.to_string(), Value::Bool($value))
            };
        }
        put!("senderTaskPresent", present(message, "senderTaskId"));
        put!("senderIsAgent", sender.and_then(|record| record.get("kind")).and_then(Value::as_str) == Some("agent"));
        put!(
            "senderIsRecipient",
            sender.and_then(|record| record.get("agentId")).and_then(Value::as_str)
                == delivery.get("recipientAgentId").and_then(Value::as_str),
        );
        put!("channelPresent", present(message, "channelId"));
        put!("messagingPresent", present(message, "messaging"));
        put!("expectsReplyFalse", message.get("expectsReply") == Some(&Value::Bool(false)));
        put!("replyToNull", message.get("replyToMessageId") == Some(&Value::Null));
        map.insert("heldCount".to_string(), Value::from(count("heldRequestIds")));
        map.insert("requesterCount".to_string(), Value::from(count("requesterIds")));
        put!("planContinuationUndefined", !delivery.contains_key("planContinuation"));
        put!("idempotencyUndefined", idempotency_undefined);
        Some(map)
    })();
    let record = computed.unwrap_or_else(|| request.as_object().cloned().unwrap_or_default());
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let plain = flag("senderTaskPresent")
        && flag("senderIsAgent")
        && flag("senderIsRecipient")
        && !flag("channelPresent")
        && !flag("messagingPresent")
        && flag("expectsReplyFalse")
        && flag("replyToNull")
        && record.get("heldCount").and_then(Value::as_f64).unwrap_or(0.0) == 0.0
        && record.get("requesterCount").and_then(Value::as_f64).unwrap_or(0.0) == 0.0
        && flag("planContinuationUndefined")
        && flag("idempotencyUndefined");
    let mut out = Map::new();
    out.insert("plain".to_string(), Value::Bool(plain));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mbc_active(status: &str) -> bool {
    matches!(status, "queued" | "starting" | "running")
}

fn mbc_sender(record: &Map<String, Value>) -> (String, String) {
    let sender = record.get("sender").and_then(Value::as_object);
    let kind = sender.and_then(|item| item.get("kind")).and_then(Value::as_str).unwrap_or("").to_string();
    let agent = sender.and_then(|item| item.get("agentId")).and_then(Value::as_str).unwrap_or("").to_string();
    (kind, agent)
}

fn mb_op_routine_run_turns(request: &Value) -> Result<Value, String> {
    let delivery_id = field_str(request, "deliveryId").ok_or_else(invalid)?;
    let messages = request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let idempotency = request.get("idempotency").and_then(Value::as_object).cloned().unwrap_or_default();
    let start = deliveries
        .iter()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(delivery_id))
        .cloned();
    let start_turn = start
        .as_ref()
        .and_then(|item| item.get("turnId").and_then(Value::as_str))
        .filter(|turn| !turn.is_empty())
        .map(str::to_string);
    let Some(start_turn) = start_turn else {
        return Ok(serde_json::json!({"value": Value::Null}));
    };
    let start = start.unwrap_or(Value::Null);
    let agent_id = start.get("recipientAgentId").and_then(Value::as_str).unwrap_or("").to_string();
    let mut source_turns: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
    for (key, message_id) in &idempotency {
        let Some(message_id) = message_id.as_str() else { continue };
        if source_turns.contains_key(message_id) {
            continue;
        }
        let parts: Vec<&str> = key.split(':').collect();
        let turn = if parts.len() >= 3 { Some(parts[parts.len() - 2].to_string()) } else { None };
        source_turns.insert(message_id.to_string(), turn);
    }
    let mut deliveries_of: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    for delivery in &deliveries {
        let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("").to_string();
        deliveries_of.entry(message_id).or_default().push(delivery.clone());
    }
    let mut answers_to: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    let mut updates_from: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    for message in &messages {
        let Some(record) = message.as_object() else { continue };
        let (sender_kind, sender_agent) = mbc_sender(record);
        let reply_id = message.get("replyToMessageId").and_then(Value::as_str);
        let is_answer = sender_kind == "agent"
            && message.get("replyToMessageId") != Some(&Value::Null)
            && message.get("expectsReply") == Some(&Value::Bool(false));
        if is_answer && let Some(reply_id) = reply_id {
            answers_to.entry(reply_id.to_string()).or_default().push(message.clone());
        }
        let turn = source_turns
            .get(message.get("id").and_then(Value::as_str).unwrap_or(""))
            .and_then(|entry| entry.clone());
        if sender_kind == "agent"
            && message.get("expectsReply") == Some(&Value::Bool(false))
            && let Some(turn) = turn
        {
            updates_from.entry(format!("{sender_agent}:{turn}")).or_default().push(message.clone());
        }
    }
    let mut turns: std::collections::HashSet<String> = std::collections::HashSet::new();
    turns.insert(start_turn.clone());
    if let Some(previous) = start
        .get("resumeAfterUsageLimit")
        .and_then(|item| item.get("previousTurnIds"))
        .and_then(Value::as_array)
    {
        for turn in previous.iter().filter_map(Value::as_str) {
            turns.insert(turn.to_string());
        }
    }
    let mut checked: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut waiting = false;
    let mut read: Vec<(String, String)> = Vec::new();
    loop {
        let mut found = false;
        for message in &messages {
            let Some(record) = message.as_object() else { continue };
            let message_id = message.get("id").and_then(Value::as_str).unwrap_or("");
            if checked.contains(message_id) {
                continue;
            }
            let (sender_kind, sender_agent) = mbc_sender(record);
            if sender_kind != "agent" || sender_agent != agent_id {
                continue;
            }
            if message.get("expectsReply") == Some(&Value::Bool(false)) {
                continue;
            }
            let turn = source_turns.get(message_id).and_then(|entry| entry.clone()).unwrap_or_default();
            if !turns.contains(&turn) {
                continue;
            }
            checked.insert(message_id.to_string());
            found = true;
            let sent_list = deliveries_of.get(message_id).cloned().unwrap_or_default();
            for sent in &sent_list {
                let teammate = sent.get("recipientAgentId").and_then(Value::as_str).unwrap_or("").to_string();
                if teammate == agent_id {
                    continue;
                }
                let mut teammate_turns: Vec<String> = Vec::new();
                if let Some(turn_id) = sent.get("turnId").and_then(Value::as_str).filter(|item| !item.is_empty()) {
                    teammate_turns.push(turn_id.to_string());
                    if let Some(previous) = sent
                        .get("resumeAfterUsageLimit")
                        .and_then(|item| item.get("previousTurnIds"))
                        .and_then(Value::as_array)
                    {
                        for item in previous.iter().filter_map(Value::as_str) {
                            teammate_turns.push(item.to_string());
                        }
                    }
                }
                let mut answers: Vec<Value> = Vec::new();
                for answer in answers_to.get(message_id).cloned().unwrap_or_default() {
                    let (kind, agent) = answer.as_object().map(mbc_sender).unwrap_or_default();
                    if kind == "agent" && agent == teammate && !answers.contains(&answer) {
                        answers.push(answer);
                    }
                }
                for turn_id in &teammate_turns {
                    for update in updates_from.get(&format!("{teammate}:{turn_id}")).cloned().unwrap_or_default() {
                        let update_id = update.get("id").and_then(Value::as_str).unwrap_or("");
                        let receives = deliveries_of
                            .get(update_id)
                            .is_some_and(|rows| rows.iter().any(|row| row.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id.as_str())));
                        if receives && !answers.contains(&update) {
                            answers.push(update);
                        }
                    }
                }
                let sent_active = sent
                    .get("status")
                    .and_then(Value::as_str)
                    .is_some_and(|status| mbc_active(status) || status == "completed");
                if answers.is_empty() && sent_active {
                    waiting = true;
                }
                for answer in &answers {
                    let answer_id = answer.get("id").and_then(Value::as_str).unwrap_or("");
                    for delivery in deliveries_of.get(answer_id).cloned().unwrap_or_default() {
                        if delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id.as_str()) {
                            continue;
                        }
                        if delivery.get("status").and_then(Value::as_str).is_some_and(mbc_active) {
                            waiting = true;
                        }
                        let Some(turn_id) = delivery.get("turnId").and_then(Value::as_str).filter(|item| !item.is_empty()) else {
                            continue;
                        };
                        if delivery.get("status").and_then(Value::as_str) != Some("completed") {
                            continue;
                        }
                        if turns.contains(turn_id) {
                            continue;
                        }
                        if delivery.get("steeredAt").is_some() {
                            continue;
                        }
                        turns.insert(turn_id.to_string());
                        if let Some(previous) = delivery
                            .get("resumeAfterUsageLimit")
                            .and_then(|item| item.get("previousTurnIds"))
                            .and_then(Value::as_array)
                        {
                            for item in previous.iter().filter_map(Value::as_str) {
                                turns.insert(item.to_string());
                            }
                        }
                        let created = delivery.get("createdAt").and_then(Value::as_str).unwrap_or("").to_string();
                        read.push((turn_id.to_string(), created));
                    }
                }
            }
        }
        if !found {
            break;
        }
    }
    read.sort_by(|left, right| right.1.cmp(&left.1));
    let mut turn_ids: Vec<Value> = read.into_iter().map(|(turn, _)| Value::String(turn)).collect();
    turn_ids.push(Value::String(start_turn));
    let mut out = Map::new();
    out.insert("turnIds".to_string(), Value::Array(turn_ids));
    out.insert("waiting".to_string(), Value::Bool(waiting));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mbc_js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|item| item != 0.0 && !item.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn mbc_is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn mbc_js_trim(text: &str) -> &str {
    text.trim_matches(mbc_is_js_space)
}

fn mbc_attachment_extension(name: &str) -> Option<String> {
    let basename = name
        .rsplit(|ch| ch == '/' || ch == '\\')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let dot = basename.rfind('.')?;
    if dot < basename.len() - 1 {
        Some(basename[dot + 1..].to_string())
    } else {
        None
    }
}

fn mbc_is_supported_attachment_name(name: &str) -> bool {
    let basename = name
        .rsplit(|ch| ch == '/' || ch == '\\')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if matches!(basename.as_str(), "dockerfile" | "makefile" | "procfile") {
        return true;
    }
    mbc_attachment_extension(name).is_some_and(|extension| {
        matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "mp3" | "mov" | "m4a" | "wav" | "aac"
                | "ogg" | "oga" | "opus" | "flac" | "zip" | "mp4" | "svg" | "pdf" | "doc" | "docx"
                | "odt" | "rtf" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp" | "txt" | "md"
                | "markdown" | "csv" | "json" | "jsonl" | "log" | "xml" | "yaml" | "yml" | "bash"
                | "c" | "cc" | "conf" | "cpp" | "cs" | "css" | "cts" | "env" | "eml" | "fish"
                | "go" | "gradle" | "h" | "hpp" | "htm" | "html" | "ini" | "ipynb" | "java" | "js"
                | "jsx" | "kt" | "kts" | "lock" | "mjs" | "mts" | "php" | "properties" | "ps1"
                | "py" | "rb" | "rs" | "scala" | "sh" | "sql" | "svelte" | "swift" | "toml" | "ts"
                | "tsx" | "tex" | "vue" | "zsh"
        )
    })
}

fn mbc_mime_for_name(name: &str) -> String {
    let extension = mbc_attachment_extension(name);
    let value = match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("wav") => "audio/wav",
        Some("aac") => "audio/aac",
        Some("ogg") | Some("oga") | Some("opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("mov") => "video/quicktime",
        Some("mp4") => "video/mp4",
        Some("zip") => "application/zip",
        Some("pdf") => "application/pdf",
        Some("svg") => "image/svg+xml",
        Some("eml") => "message/rfc822",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("odt") => "application/vnd.oasis.opendocument.text",
        Some("rtf") => "application/rtf",
        Some("xls") => "application/vnd.ms-excel",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("ods") => "application/vnd.oasis.opendocument.spreadsheet",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("odp") => "application/vnd.oasis.opendocument.presentation",
        Some("md") | Some("markdown") => "text/markdown",
        Some("html") | Some("htm") => "text/html",
        Some("json") | Some("jsonl") | Some("ipynb") => "application/json",
        _ => {
            if mbc_is_supported_attachment_name(name) {
                "text/plain"
            } else {
                "application/octet-stream"
            }
        }
    };
    value.to_string()
}

fn mbc_attachment_summary(attachment: &Value) -> Value {
    let record = attachment.as_object();
    let name = record.and_then(|item| item.get("name")).and_then(Value::as_str).unwrap_or("");
    let inferred = mbc_mime_for_name(name);
    let explicit = record.and_then(|item| item.get("mimeType")).and_then(Value::as_str);
    let mime_type = if inferred.starts_with("audio/")
        || inferred.starts_with("video/")
        || inferred == "application/zip"
        || inferred == "image/svg+xml"
    {
        inferred.clone()
    } else {
        match explicit.map(mbc_js_trim).filter(|value| !value.is_empty()) {
            Some(value) => value.to_string(),
            None => inferred,
        }
    };
    let svg = mime_type
        .split(';')
        .next()
        .map(mbc_js_trim)
        .is_some_and(|head| head.to_lowercase() == "image/svg+xml");
    let preview_kind = if mime_type.starts_with("image/") {
        "image"
    } else if mime_type == "application/pdf" {
        "pdf"
    } else if mime_type.starts_with("text/") || mime_type == "application/json" || mime_type == "message/rfc822" {
        "text"
    } else {
        "none"
    };
    let kind = if preview_kind == "image" && !svg { "image" } else { "file" };
    let mut summary = Map::new();
    summary.insert("id".to_string(), record.and_then(|item| item.get("id")).cloned().unwrap_or(Value::Null));
    summary.insert("name".to_string(), Value::String(name.to_string()));
    summary.insert("size".to_string(), record.and_then(|item| item.get("size")).cloned().unwrap_or(Value::Null));
    summary.insert("kind".to_string(), Value::String(kind.to_string()));
    summary.insert("mimeType".to_string(), Value::String(mime_type));
    summary.insert("previewKind".to_string(), Value::String(preview_kind.to_string()));
    summary.insert(
        "previewUrl".to_string(),
        record.and_then(|item| item.get("previewUrl")).cloned().unwrap_or(Value::Null),
    );
    Value::Object(summary)
}

fn mbc_waits_plan(delivery: &Value) -> bool {
    delivery.get("status").and_then(Value::as_str) == Some("queued")
        && delivery
            .get("planContinuation")
            .and_then(|item| item.get("queued"))
            == Some(&Value::Bool(true))
}

fn mbc_compare_queue(left: &Value, right: &Value) -> std::cmp::Ordering {
    let left_order = left.get("queueOrder").and_then(Value::as_f64).unwrap_or(0.0);
    let right_order = right.get("queueOrder").and_then(Value::as_f64).unwrap_or(0.0);
    if left_order != right_order {
        return left_order.partial_cmp(&right_order).unwrap_or(std::cmp::Ordering::Equal);
    }
    let left_created = left.get("createdAt").and_then(Value::as_str).unwrap_or("");
    let right_created = right.get("createdAt").and_then(Value::as_str).unwrap_or("");
    match left_created.cmp(right_created) {
        std::cmp::Ordering::Equal => {
            let left_id = left.get("id").and_then(Value::as_str).unwrap_or("");
            let right_id = right.get("id").and_then(Value::as_str).unwrap_or("");
            left_id.cmp(right_id)
        }
        other => other,
    }
}

fn mbc_queued_positions(deliveries: &[Value], agent_id: Option<&str>) -> std::collections::HashMap<String, f64> {
    let mut queued: Vec<&Value> = deliveries
        .iter()
        .filter(|delivery| {
            delivery.get("status").and_then(Value::as_str) == Some("queued")
                && !mbc_waits_plan(delivery)
                && agent_id.is_none_or(|agent| delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent))
        })
        .collect();
    queued.sort_by(|left, right| mbc_compare_queue(left, right));
    let mut counts: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    let mut positions = std::collections::HashMap::new();
    for delivery in queued {
        let agent = delivery.get("recipientAgentId").and_then(Value::as_str).unwrap_or("").to_string();
        let next = counts.get(&agent).copied().unwrap_or(0.0) + 1.0;
        counts.insert(agent, next);
        if let Some(id) = delivery.get("id").and_then(Value::as_str) {
            positions.insert(id.to_string(), next);
        }
    }
    positions
}

fn mbc_public_delivery(
    delivery: &Value,
    positions: &std::collections::HashMap<String, f64>,
    message: &Value,
) -> Value {
    let mut public_delivery = delivery.as_object().cloned().unwrap_or_default();
    for key in ["editId", "finishedEditOutcomes", "steeredAt", "steerFallback", "resumeAfterUsageLimit", "planContinuation"] {
        public_delivery.remove(key);
    }
    let steer_fallback = delivery.get("steerFallback").cloned();
    let original_status = delivery.get("status").and_then(Value::as_str).unwrap_or("");
    if mbc_waits_plan(delivery) {
        public_delivery.insert("status".to_string(), Value::String("running".to_string()));
        let last_turn = delivery
            .get("planContinuation")
            .and_then(|item| item.get("turnIds"))
            .and_then(Value::as_array)
            .and_then(|items| items.last())
            .cloned()
            .unwrap_or(Value::Null);
        public_delivery.insert("turnId".to_string(), last_turn);
    }
    if let Some(fallback) = steer_fallback.filter(|value| mbc_js_truthy(Some(value)) && original_status == "queued") {
        public_delivery.insert("steerFallback".to_string(), fallback);
    }
    public_delivery.insert(
        "sender".to_string(),
        message.get("sender").cloned().unwrap_or(Value::Null),
    );
    public_delivery.insert(
        "text".to_string(),
        message.get("text").cloned().unwrap_or(Value::Null),
    );
    let attachments = message
        .get("attachments")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(mbc_attachment_summary).collect())
        .unwrap_or_default();
    public_delivery.insert("attachments".to_string(), Value::Array(attachments));
    public_delivery.insert(
        "replyToMessageId".to_string(),
        message.get("replyToMessageId").cloned().unwrap_or(Value::Null),
    );
    if message.get("expectsReply") == Some(&Value::Bool(false)) {
        public_delivery.insert("expectsReply".to_string(), Value::Bool(false));
    }
    let status_after = public_delivery.get("status").and_then(Value::as_str).unwrap_or("");
    let position = if status_after == "queued" {
        delivery
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| positions.get(id))
            .map_or(Value::Null, |value| serde_json::json!(value))
    } else {
        Value::Null
    };
    public_delivery.insert("position".to_string(), position);
    let editing = delivery.get("editId").is_some_and(|value| mbc_js_truthy(Some(value)));
    public_delivery.insert("editing".to_string(), Value::Bool(editing));
    Value::Object(public_delivery)
}

fn mbc_message_map(messages: &[Value]) -> std::collections::HashMap<String, Value> {
    let mut map = std::collections::HashMap::new();
    for message in messages {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            map.insert(id.to_string(), message.clone());
        }
    }
    map
}

fn mb_op_queue_list(request: &Value) -> Result<Value, String> {
    let agent_id = field_str(request, "agentId").ok_or_else(invalid)?;
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let messages = mbc_message_map(&request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default());
    let positions = mbc_queued_positions(&deliveries, Some(agent_id));
    let welcome = deliveries.iter().any(|delivery| {
        let status = delivery.get("status").and_then(Value::as_str).unwrap_or("");
        matches!(status, "queued" | "starting" | "running")
            && delivery
                .get("messageId")
                .and_then(Value::as_str)
                .and_then(|id| messages.get(id))
                .and_then(|message| message.get("welcome"))
                == Some(&Value::Bool(true))
    });
    let mut execution_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for message in messages.values() {
        if mbc_js_truthy(message.get("channelId"))
            || mbc_js_truthy(message.get("messaging"))
            || mbc_js_truthy(message.get("taskId"))
            || mbc_js_truthy(message.get("welcome"))
        {
            if let Some(id) = message.get("id").and_then(Value::as_str) {
                execution_ids.insert(id.to_string());
            }
        }
    }
    let mut rows: Vec<&Value> = deliveries
        .iter()
        .filter(|delivery| {
            let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
            !execution_ids.contains(message_id)
        })
        .collect();
    rows.sort_by(|left, right| mbc_compare_queue(left, right));
    let mut listed: Vec<Value> = Vec::new();
    let mut missing: Vec<Value> = Vec::new();
    for delivery in rows {
        let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
        match messages.get(message_id) {
            Some(message) => listed.push(mbc_public_delivery(delivery, &positions, message)),
            None => missing.push(serde_json::json!({
                "deliveryId": delivery.get("id").cloned().unwrap_or(Value::Null),
                "messageId": delivery.get("messageId").cloned().unwrap_or(Value::Null),
            })),
        }
    }
    let mut snapshot = Map::new();
    snapshot.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    if welcome {
        snapshot.insert("welcome".to_string(), Value::Bool(true));
    }
    snapshot.insert("deliveries".to_string(), Value::Array(listed));
    let mut out = Map::new();
    out.insert("snapshot".to_string(), Value::Object(snapshot));
    out.insert("missing".to_string(), Value::Array(missing));
    Ok(Value::Object(out))
}

fn mb_op_queue_routine_list(request: &Value) -> Result<Value, String> {
    let agent_id = field_str(request, "agentId").ok_or_else(invalid)?;
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let messages = mbc_message_map(&request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default());
    let mut selected: Vec<&Value> = Vec::new();
    for delivery in &deliveries {
        let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
        let Some(message) = messages.get(message_id) else { continue };
        let task_id = message.get("taskId");
        let sender_kind = message.get("sender").and_then(|sender| sender.get("kind")).and_then(Value::as_str);
        if mbc_js_truthy(task_id) && sender_kind == Some("routine") {
            selected.push(delivery);
        }
    }
    if selected.is_empty() {
        return Ok(serde_json::json!({"deliveries": []}));
    }
    let positions = mbc_queued_positions(&deliveries, Some(agent_id));
    let mut out: Vec<Value> = Vec::new();
    for delivery in selected {
        let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
        let message = messages.get(message_id).ok_or_else(invalid)?;
        out.push(mbc_public_delivery(delivery, &positions, message));
    }
    Ok(serde_json::json!({"deliveries": out}))
}

fn mbc_utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn mbc_routine_name_in_limit(name: &str, limit: usize) -> String {
    if name.len() <= limit {
        return name.to_string();
    }
    let mut units = 0;
    for (offset, character) in name.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return name[..offset].to_string();
        }
    }
    name.to_string()
}

fn mbc_validation_error(error: &str) -> Value {
    serde_json::json!({"error": error})
}

fn mb_op_enqueue_validate(request: &Value) -> Result<Value, String> {
    let input = request.get("input").and_then(Value::as_object).cloned().unwrap_or_default();
    let drafts = request.get("drafts").and_then(Value::as_array).cloned().unwrap_or_default();
    let raw_recipients = input.get("recipientAgentIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut recipients: Vec<String> = Vec::new();
    let mut seen_recipients: std::collections::HashSet<String> = std::collections::HashSet::new();
    for item in raw_recipients {
        let text = item.as_str().unwrap_or("").to_string();
        if seen_recipients.insert(text.clone()) {
            recipients.push(text);
        }
    }
    if recipients.is_empty() {
        return Ok(mbc_validation_error("error.backend.recipientRequired"));
    }
    if input.get("taskId").is_some() && recipients.len() != 1 {
        return Ok(mbc_validation_error("A task message has one recipient."));
    }
    if recipients.len() > 32 {
        return Ok(serde_json::json!({"error": "error.backend.recipientLimit", "limit": 32}));
    }
    if recipients.iter().any(|id| id.is_empty() || mbc_utf16_len(id) > 128) {
        return Ok(mbc_validation_error("A message recipient is invalid."));
    }
    if input.get("idempotencyKey").is_some() {
        let key = input.get("idempotencyKey").and_then(Value::as_str).unwrap_or("");
        if mbc_utf16_len(key) > 128 {
            return Ok(mbc_validation_error("The idempotency key is too long."));
        }
    }
    let raw_text = input.get("text").and_then(Value::as_str).unwrap_or("");
    let text = mbc_js_trim(raw_text).to_string();
    if mbc_utf16_len(&text) > 100_000 {
        return Ok(mbc_validation_error("error.agent.messageTooLong"));
    }
    let draft_ids = input.get("draftIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut draft_indices: Vec<Value> = Vec::new();
    let mut selected_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(serde_json::json!({"error": "draftGone", "draftGoneId": id}));
        };
        if mbc_js_truthy(drafts[index].get("ownerEditId")) {
            return Ok(mbc_validation_error("error.backend.attachmentInQueueEdit"));
        }
        draft_indices.push(Value::from(index));
        selected_ids.insert(id.to_string());
    }
    if draft_ids.len() != selected_ids.len() {
        return Ok(mbc_validation_error("Duplicate attachment draft."));
    }
    let mut voice_index: Option<usize> = None;
    if let Some(voice_value) = input.get("voiceRecordingDraftId") {
        let voice_id = voice_value.as_str().unwrap_or("");
        voice_index = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(voice_id));
        let sender_kind = input
            .get("sender")
            .and_then(|sender| sender.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let valid = match voice_index {
            Some(index) => {
                let draft = &drafts[index];
                let mime = draft.get("mimeType").and_then(Value::as_str).unwrap_or("");
                !mbc_js_truthy(draft.get("ownerEditId"))
                    && sender_kind == "user"
                    && !draft_indices.iter().any(|item| item.as_u64() == Some(index as u64))
                    && mime.starts_with("audio/")
            }
            None => false,
        };
        if !valid {
            return Ok(mbc_validation_error("Invalid voice recording draft."));
        }
    }
    let mut source_paths: Vec<Value> = Vec::new();
    for index in &draft_indices {
        if let Some(path) = index
            .as_u64()
            .and_then(|value| drafts.get(value as usize))
            .and_then(|draft| draft.get("path"))
        {
            source_paths.push(path.clone());
        }
    }
    if let Some(extra) = input.get("sourcePaths").and_then(Value::as_array) {
        for path in extra {
            source_paths.push(path.clone());
        }
    }
    if text.is_empty() && source_paths.is_empty() {
        return Ok(mbc_validation_error("error.backend.messageEmpty"));
    }
    if source_paths.len() > 10 {
        return Ok(serde_json::json!({"error": "error.backend.attachLimit", "limit": 10}));
    }
    let mut out = Map::new();
    out.insert("recipients".to_string(), serde_json::json!(recipients));
    out.insert("text".to_string(), Value::String(text));
    out.insert("draftIndices".to_string(), Value::Array(draft_indices));
    out.insert(
        "voiceDraftIndex".to_string(),
        voice_index.map_or(Value::Null, |index| Value::from(index)),
    );
    out.insert("sourcePaths".to_string(), Value::Array(source_paths));
    Ok(Value::Object(out))
}

fn mbc_rewrite_attachment_references(text: &str, attachments_by_draft: &std::collections::HashMap<String, Value>) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut cursor = 0usize;
    let mut search = 0usize;
    while let Some(relative) = text[search..].find("@[") {
        let start = search + relative;
        if start < cursor {
            search = start + 1;
            continue;
        }
        let group_start = start + 2;
        let mut group_end = None;
        for (offset, character) in text[group_start..].char_indices() {
            if character == ']' || character == '\r' || character == '\n' {
                group_end = Some((group_start + offset, character));
                break;
            }
        }
        let Some((name_end, terminator)) = group_end else {
            search = start + 1;
            continue;
        };
        let name = &text[group_start..name_end];
        if name.is_empty() || terminator != ']' || !text[name_end..].starts_with("](attachment:") {
            search = start + 1;
            continue;
        }
        let id_start = name_end + "](attachment:".len();
        let mut id_end = None;
        for (offset, character) in text[id_start..].char_indices() {
            if character == ')' || character == '\r' || character == '\n' {
                id_end = Some((id_start + offset, character));
                break;
            }
        }
        let Some((id_end, terminator)) = id_end else {
            search = start + 1;
            continue;
        };
        let id = &text[id_start..id_end];
        if id.is_empty() || terminator != ')' {
            search = start + 1;
            continue;
        }
        let end = id_end + 1;
        out.push_str(&text[cursor..start]);
        match attachments_by_draft.get(id) {
            Some(attachment) if attachment.is_object() => {
                let safe_name: String = name
                    .chars()
                    .map(|ch| if ch == ']' || ch == '\r' || ch == '\n' { ' ' } else { ch })
                    .collect();
                let safe_name = mbc_js_trim(&safe_name);
                let safe_name = if safe_name.is_empty() { "file" } else { safe_name };
                let safe_id: String = id
                    .chars()
                    .filter(|ch| *ch != ')' && *ch != '\r' && *ch != '\n')
                    .collect();
                let safe_id = mbc_js_trim(&safe_id);
                let resolved_id = attachment.get("id").and_then(Value::as_str).unwrap_or(safe_id);
                let resolved_name = attachment.get("name").and_then(Value::as_str).unwrap_or(safe_name);
                out.push_str("@[");
                out.push_str(resolved_name);
                out.push_str("](attachment:");
                out.push_str(resolved_id);
                out.push(')');
            }
            _ => out.push_str(name),
        }
        cursor = end;
        search = end;
    }
    out.push_str(&text[cursor..]);
    if bytes.is_empty() { String::new() } else { out }
}

fn mb_op_enqueue_build(request: &Value) -> Result<Value, String> {
    let input = request.get("input").and_then(Value::as_object).cloned().unwrap_or_default();
    let attachments = request.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
    let drafts = request.get("drafts").and_then(Value::as_array).cloned().unwrap_or_default();
    let recipients = request.get("recipients").and_then(Value::as_array).cloned().unwrap_or_default();
    let delivery_ids = request.get("deliveryIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let queue_orders = request.get("queueOrders").and_then(Value::as_array).cloned().unwrap_or_default();
    let message_id = field_str(request, "messageId").ok_or_else(invalid)?;
    let created_at = field_str(request, "createdAt").ok_or_else(invalid)?;
    let text = field_str(request, "text").ok_or_else(invalid)?;
    let mut by_draft: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    for (index, draft) in drafts.iter().enumerate() {
        if let Some(id) = draft.get("id").and_then(Value::as_str)
            && let Some(attachment) = attachments.get(index)
        {
            by_draft.insert(id.to_string(), attachment.clone());
        }
    }
    let mut message = Map::new();
    if let Some(value) = input.get("channelId") {
        message.insert("channelId".to_string(), value.clone());
    }
    if let Some(value) = request.get("messaging").filter(|item| mbc_js_truthy(Some(item))) {
        message.insert("messaging".to_string(), value.clone());
    }
    if let Some(value) = input.get("messagingReturn").filter(|item| mbc_js_truthy(Some(item))) {
        message.insert("messagingReturn".to_string(), value.clone());
    }
    if let Some(value) = input.get("taskId").filter(|item| mbc_js_truthy(Some(item))) {
        message.insert("taskId".to_string(), value.clone());
    }
    if let Some(value) = input.get("senderTaskId").filter(|item| mbc_js_truthy(Some(item))) {
        message.insert("senderTaskId".to_string(), value.clone());
    }
    if mbc_js_truthy(input.get("taskId")) || mbc_js_truthy(input.get("senderTaskId")) {
        if let Some(held) = input.get("heldRequestIds").and_then(Value::as_array).filter(|items| !items.is_empty()) {
            message.insert("heldRequestIds".to_string(), Value::Array(held.clone()));
        }
    }
    message.insert("id".to_string(), Value::String(message_id.to_string()));
    let mut sender = input.get("sender").cloned().unwrap_or(Value::Null);
    let sender_kind = sender.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
    if sender_kind == "routine"
        && let Some(record) = sender.as_object_mut()
        && let Some(name) = record.get("routineName").and_then(Value::as_str).map(str::to_string)
    {
        record.insert(
            "routineName".to_string(),
            Value::String(mbc_routine_name_in_limit(&name, 80)),
        );
    }
    message.insert("sender".to_string(), sender);
    if sender_kind == "user"
        && let Some(value) = input.get("senderMember").filter(|item| mbc_js_truthy(Some(item)))
    {
        message.insert("senderMember".to_string(), value.clone());
    }
    if sender_kind == "agent"
        && let Some(value) = input.get("requesterIds").and_then(Value::as_array).filter(|items| !items.is_empty())
    {
        message.insert("requesterIds".to_string(), Value::Array(value.clone()));
    }
    message.insert("text".to_string(), Value::String(mbc_rewrite_attachment_references(text, &by_draft)));
    message.insert("attachments".to_string(), Value::Array(attachments.clone()));
    if let Some(voice) = request.get("voice").and_then(Value::as_object) {
        if let Some(committed) = voice.get("committed").filter(|item| mbc_js_truthy(Some(item))) {
            let mut recording = committed.as_object().cloned().unwrap_or_default();
            if let Some(mime) = voice.get("draft").and_then(|draft| draft.get("mimeType")).cloned() {
                recording.insert("mimeType".to_string(), mime);
            }
            message.insert("voiceRecording".to_string(), Value::Object(recording));
        }
    }
    let reply_to = match input.get("replyToMessageId") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    message.insert("replyToMessageId".to_string(), reply_to);
    if input.get("expectsReply") == Some(&Value::Bool(false)) {
        message.insert("expectsReply".to_string(), Value::Bool(false));
    }
    if mbc_js_truthy(input.get("welcome")) {
        message.insert("welcome".to_string(), Value::Bool(true));
    }
    if mbc_js_truthy(input.get("agentSetup")) {
        message.insert("agentSetup".to_string(), Value::Bool(true));
    }
    message.insert("createdAt".to_string(), Value::String(created_at.to_string()));
    let mut deliveries: Vec<Value> = Vec::new();
    for (index, recipient) in recipients.iter().enumerate() {
        let mut delivery = Map::new();
        delivery.insert(
            "id".to_string(),
            delivery_ids.get(index).cloned().unwrap_or(Value::Null),
        );
        delivery.insert("messageId".to_string(), Value::String(message_id.to_string()));
        delivery.insert("recipientAgentId".to_string(), recipient.clone());
        delivery.insert(
            "queueOrder".to_string(),
            queue_orders.get(index).cloned().unwrap_or(Value::from(0)),
        );
        delivery.insert("status".to_string(), Value::String("queued".to_string()));
        delivery.insert("turnId".to_string(), Value::Null);
        delivery.insert("error".to_string(), Value::Null);
        delivery.insert("createdAt".to_string(), Value::String(created_at.to_string()));
        deliveries.push(Value::Object(delivery));
    }
    let mut out = Map::new();
    out.insert("message".to_string(), Value::Object(message));
    out.insert("deliveries".to_string(), Value::Array(deliveries));
    Ok(Value::Object(out))
}

fn mb_op_channel_attachments_validate(request: &Value) -> Result<Value, String> {
    let input = request.get("input").and_then(Value::as_object).cloned().unwrap_or_default();
    let drafts = request.get("drafts").and_then(Value::as_array).cloned().unwrap_or_default();
    let draft_ids = input.get("draftIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut unique_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("").to_string();
        if !unique_ids.insert(id) {
            return Ok(mbc_validation_error("Duplicate attachment drafts."));
        }
    }
    let mut draft_indices: Vec<Value> = Vec::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(serde_json::json!({"error": "draftGone", "draftGoneId": id}));
        };
        if mbc_js_truthy(drafts[index].get("ownerEditId")) {
            return Ok(mbc_validation_error("error.backend.attachmentInQueueEdit"));
        }
        draft_indices.push(Value::from(index));
    }
    let mut source_paths: Vec<Value> = Vec::new();
    for index in &draft_indices {
        if let Some(path) = index
            .as_u64()
            .and_then(|value| drafts.get(value as usize))
            .and_then(|draft| draft.get("path"))
        {
            source_paths.push(path.clone());
        }
    }
    if let Some(extra) = input.get("sourcePaths").and_then(Value::as_array) {
        for path in extra {
            source_paths.push(path.clone());
        }
    }
    if source_paths.len() > 10 {
        return Ok(serde_json::json!({"error": "error.backend.attachLimit", "limit": 10}));
    }
    let mut out = Map::new();
    out.insert("draftIndices".to_string(), Value::Array(draft_indices));
    out.insert("draftIds".to_string(), serde_json::json!(unique_ids.into_iter().collect::<Vec<_>>()));
    out.insert("sourcePaths".to_string(), Value::Array(source_paths));
    Ok(Value::Object(out))
}

fn mb_op_channel_attachments_build(request: &Value) -> Result<Value, String> {
    let input = request.get("input").and_then(Value::as_object).cloned().unwrap_or_default();
    let attachments = request.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
    let drafts = request.get("drafts").and_then(Value::as_array).cloned().unwrap_or_default();
    let created_at = field_str(request, "createdAt").ok_or_else(invalid)?;
    let mut by_draft: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    for (index, draft) in drafts.iter().enumerate() {
        if let Some(id) = draft.get("id").and_then(Value::as_str)
            && let Some(attachment) = attachments.get(index)
        {
            by_draft.insert(id.to_string(), attachment.clone());
        }
    }
    let sender = match input.get("sender") {
        None | Some(Value::Null) => serde_json::json!({"kind": "user"}),
        Some(value) => value.clone(),
    };
    let mut message = Map::new();
    message.insert(
        "channelId".to_string(),
        input.get("channelId").cloned().unwrap_or(Value::Null),
    );
    message.insert(
        "id".to_string(),
        input.get("messageId").cloned().unwrap_or(Value::Null),
    );
    message.insert("sender".to_string(), sender);
    let text = input.get("text").and_then(Value::as_str).unwrap_or("");
    message.insert(
        "text".to_string(),
        Value::String(mbc_rewrite_attachment_references(text, &by_draft)),
    );
    message.insert("attachments".to_string(), Value::Array(attachments));
    message.insert("replyToMessageId".to_string(), Value::Null);
    message.insert("createdAt".to_string(), Value::String(created_at.to_string()));
    Ok(serde_json::json!({"message": Value::Object(message)}))
}

fn mbc_queue_save_hash(text: &Value, keep: &Value, drafts: &Value) -> String {
    let payload = serde_json::json!([text, keep, drafts]);
    let digest = ring::digest::digest(&ring::digest::SHA256, payload.to_string().as_bytes());
    digest.as_ref().iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn mb_op_queued_edit_validate(request: &Value) -> Result<Value, String> {
    let delivery = request.get("delivery").and_then(Value::as_object).cloned().unwrap_or_default();
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let drafts = request.get("drafts").and_then(Value::as_array).cloned().unwrap_or_default();
    if delivery.get("status").and_then(Value::as_str) != Some("queued") {
        return Ok(mbc_validation_error("error.backend.editQueuedOnly"));
    }
    let delivery_edit = delivery.get("editId").and_then(Value::as_str);
    let edit_id = request.get("editId").and_then(Value::as_str);
    if (delivery_edit.is_some() || edit_id.is_some()) && delivery_edit != edit_id {
        return Ok(mbc_validation_error("error.backend.editedOnOtherDevice"));
    }
    let keep_ids = request.get("keepAttachmentIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let keep_set: std::collections::HashSet<String> = keep_ids.iter().filter_map(Value::as_str).map(str::to_string).collect();
    if keep_set.len() != keep_ids.len() {
        return Ok(mbc_validation_error("Duplicate attachments."));
    }
    let message_attachments = message.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
    if keep_ids.iter().filter_map(Value::as_str).any(|id| {
        !message_attachments
            .iter()
            .any(|attachment| attachment.get("id").and_then(Value::as_str) == Some(id))
    }) {
        return Ok(mbc_validation_error("error.backend.attachmentNotInMessage"));
    }
    let draft_ids = request.get("attachmentDraftIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut unique_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for item in &draft_ids {
        if !unique_ids.insert(item.as_str().unwrap_or("").to_string()) {
            return Ok(mbc_validation_error("Duplicate attachment drafts."));
        }
    }
    let mut draft_indices: Vec<Value> = Vec::new();
    let mut draft_paths: Vec<Value> = Vec::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(serde_json::json!({"error": "draftGone", "draftGoneId": id}));
        };
        let draft = &drafts[index];
        if let Some(owner) = draft.get("ownerEditId").and_then(Value::as_str).filter(|value| !value.is_empty())
            && edit_id != Some(owner)
        {
            return Ok(mbc_validation_error("error.backend.attachmentInOtherEdit"));
        }
        draft_indices.push(Value::from(index));
        draft_paths.push(draft.get("path").cloned().unwrap_or(Value::Null));
    }
    if keep_ids.len() + draft_indices.len() > 10 {
        return Ok(serde_json::json!({"error": "error.backend.attachLimit", "limit": 10}));
    }
    let raw_text = field_str(request, "text").unwrap_or("");
    let normalized = mbc_js_trim(raw_text).to_string();
    if normalized.is_empty() && keep_ids.is_empty() && draft_indices.is_empty() {
        return Ok(mbc_validation_error("error.backend.messageEmpty"));
    }
    let old_paths: Vec<Value> = message_attachments
        .iter()
        .filter(|attachment| {
            !attachment
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| keep_set.contains(id))
        })
        .map(|attachment| attachment.get("path").cloned().unwrap_or(Value::Null))
        .collect();
    let mut out = Map::new();
    out.insert("normalizedText".to_string(), Value::String(normalized));
    out.insert("draftIndices".to_string(), Value::Array(draft_indices));
    out.insert("oldAttachmentPaths".to_string(), Value::Array(old_paths));
    out.insert("draftAttachmentPaths".to_string(), Value::Array(draft_paths));
    Ok(Value::Object(out))
}

fn mb_op_queued_edit_apply(request: &Value) -> Result<Value, String> {
    let message = request.get("message").and_then(Value::as_object).cloned().unwrap_or_default();
    let drafts = request.get("drafts").and_then(Value::as_array).cloned().unwrap_or_default();
    let committed = request.get("committed").and_then(Value::as_array).cloned().unwrap_or_default();
    let keep_ids = request.get("keepAttachmentIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let message_attachments = message.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut kept: Vec<Value> = Vec::new();
    for id in keep_ids.iter().filter_map(Value::as_str) {
        for attachment in &message_attachments {
            if attachment.get("id").and_then(Value::as_str) == Some(id) {
                kept.push(attachment.clone());
            }
        }
    }
    let mut replacement: Vec<Value> = kept.clone();
    replacement.extend(committed.iter().cloned());
    let mut by_reference: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    for attachment in &kept {
        if let Some(id) = attachment.get("id").and_then(Value::as_str) {
            by_reference.insert(id.to_string(), attachment.clone());
        }
    }
    for (index, draft) in drafts.iter().enumerate() {
        if let Some(id) = draft.get("id").and_then(Value::as_str)
            && let Some(attachment) = committed.get(index).filter(|item| item.is_object())
        {
            by_reference.insert(id.to_string(), attachment.clone());
        }
    }
    let normalized = field_str(request, "text").unwrap_or("");
    let rewritten = mbc_rewrite_attachment_references(normalized, &by_reference);
    let new_paths: Vec<Value> = replacement
        .iter()
        .filter(|attachment| {
            let id = attachment.get("id").and_then(Value::as_str);
            !message_attachments
                .iter()
                .any(|existing| existing.get("id").and_then(Value::as_str) == id)
        })
        .map(|attachment| attachment.get("path").cloned().unwrap_or(Value::Null))
        .collect();
    let sender_action = if message.get("sender").and_then(|sender| sender.get("kind")).and_then(Value::as_str) == Some("user") {
        match request.get("sender").filter(|value| mbc_js_truthy(Some(value))) {
            Some(value) => ("set", value.clone()),
            None => ("delete", Value::Null),
        }
    } else {
        ("keep", Value::Null)
    };
    let edit_id = request.get("editId").and_then(Value::as_str).filter(|item| !item.is_empty());
    let mut outcomes = request
        .get("delivery")
        .and_then(|delivery| delivery.get("finishedEditOutcomes"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(edit_id) = edit_id {
        let raw_text = field_str(request, "rawText").unwrap_or("");
        let draft_ids = request.get("attachmentDraftIds").cloned().unwrap_or(Value::Array(Vec::new()));
        let save_hash = mbc_queue_save_hash(&Value::String(raw_text.to_string()), &Value::Array(keep_ids), &draft_ids);
        outcomes.insert(
            edit_id.to_string(),
            serde_json::json!({"action": "save", "saveHash": save_hash}),
        );
    }
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(rewritten));
    out.insert("attachments".to_string(), Value::Array(replacement));
    out.insert("newAttachmentPaths".to_string(), Value::Array(new_paths));
    out.insert("finishedEditOutcomes".to_string(), Value::Object(outcomes));
    out.insert("senderMemberAction".to_string(), Value::String(sender_action.0.to_string()));
    out.insert("senderMember".to_string(), sender_action.1);
    Ok(Value::Object(out))
}

fn mbc_optional_string(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

fn mbc_first_turn_id(value: Option<&Value>, field: &str) -> Option<String> {
    value
        .and_then(|item| item.get(field))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn mbc_attachments_summary(message: &Value) -> Value {
    let rows = message
        .get("attachments")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(mbc_attachment_summary).collect())
        .unwrap_or_default();
    Value::Array(rows)
}

fn mb_op_conversation_format(request: &Value) -> Result<Value, String> {
    let agent_id = field_str(request, "agentId").ok_or_else(invalid)?;
    let messages = request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut positions: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    if let Some(entries) = request.get("positions").and_then(Value::as_array) {
        for entry in entries {
            if let (Some(id), Some(position)) = (
                entry.as_array().and_then(|pair| pair.first()).and_then(Value::as_str),
                entry.as_array().and_then(|pair| pair.get(1)).and_then(Value::as_f64),
            ) {
                positions.insert(id.to_string(), position);
            }
        }
    }
    let mut turn_ids: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(entries) = request.get("turnIds").and_then(Value::as_array) {
        for entry in entries {
            if let (Some(id), Some(turn)) = (
                entry.as_array().and_then(|pair| pair.first()).and_then(Value::as_str),
                entry.as_array().and_then(|pair| pair.get(1)).and_then(Value::as_str),
            ) {
                turn_ids.insert(id.to_string(), turn.to_string());
            }
        }
    }
    let mut statuses: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(entries) = request.get("statuses").and_then(Value::as_array) {
        for entry in entries {
            if let (Some(id), Some(status)) = (
                entry.as_array().and_then(|pair| pair.first()).and_then(Value::as_str),
                entry.as_array().and_then(|pair| pair.get(1)).and_then(Value::as_str),
            ) {
                statuses.insert(id.to_string(), status.to_string());
            }
        }
    }
    let mut deliveries_by_message: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    for delivery in &deliveries {
        if let Some(message_id) = delivery.get("messageId").and_then(Value::as_str) {
            deliveries_by_message
                .entry(message_id.to_string())
                .or_default()
                .push(delivery.clone());
        }
    }
    let mut formatted: Vec<Value> = Vec::new();
    for message in &messages {
        let message_id = message.get("id").and_then(Value::as_str).unwrap_or("");
        let rows = deliveries_by_message.get(message_id).cloned().unwrap_or_default();
        let sender_kind = message
            .get("sender")
            .and_then(|sender| sender.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let sender_agent = message
            .get("sender")
            .and_then(|sender| sender.get("agentId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let only_to_self = !rows.is_empty()
            && rows.iter().all(|delivery| {
                delivery.get("recipientAgentId").and_then(Value::as_str) == Some(agent_id)
            });
        let outgoing = sender_kind == "agent" && sender_agent == agent_id && !only_to_self;
        let message_text = message.get("text").cloned().unwrap_or(Value::Null);
        let message_reply = message.get("replyToMessageId").cloned().unwrap_or(Value::Null);
        let recipient_ids: Vec<Value> = rows
            .iter()
            .map(|delivery| delivery.get("recipientAgentId").cloned().unwrap_or(Value::Null))
            .collect();
        let expects_reply_false = message.get("expectsReply") == Some(&Value::Bool(false));
        if outgoing {
            let mut outbox = Map::new();
            outbox.insert("id".to_string(), Value::String(format!("outbox-{message_id}")));
            if let Some(turn) = turn_ids.get(message_id) {
                outbox.insert("turnId".to_string(), Value::String(turn.clone()));
            }
            outbox.insert("author".to_string(), Value::String("system".to_string()));
            outbox.insert("source".to_string(), Value::String("system".to_string()));
            outbox.insert("text".to_string(), message_text.clone());
            outbox.insert("attachments".to_string(), mbc_attachments_summary(message));
            outbox.insert("replyToMessageId".to_string(), message_reply.clone());
            let mut exchange = Map::new();
            exchange.insert("direction".to_string(), Value::String("outgoing".to_string()));
            exchange.insert("messageId".to_string(), Value::String(message_id.to_string()));
            exchange.insert("senderAgentId".to_string(), Value::String(agent_id.to_string()));
            exchange.insert("recipientAgentIds".to_string(), Value::Array(recipient_ids.clone()));
            exchange.insert("replyToMessageId".to_string(), message_reply.clone());
            if expects_reply_false {
                exchange.insert("expectsReply".to_string(), Value::Bool(false));
            }
            let mut exchange_deliveries: Vec<Value> = Vec::new();
            for item in &rows {
                let public = mbc_public_delivery(item, &positions, message);
                let id = public.get("id").cloned().unwrap_or(Value::Null);
                let id_text = public.get("id").and_then(Value::as_str).unwrap_or("");
                let status = statuses
                    .get(id_text)
                    .map(|value| Value::String(value.clone()))
                    .unwrap_or_else(|| public.get("status").cloned().unwrap_or(Value::Null));
                let mut entry = Map::new();
                entry.insert("id".to_string(), id);
                entry.insert(
                    "recipientAgentId".to_string(),
                    public.get("recipientAgentId").cloned().unwrap_or(Value::Null),
                );
                entry.insert("status".to_string(), status);
                entry.insert("position".to_string(), public.get("position").cloned().unwrap_or(Value::Null));
                entry.insert("error".to_string(), public.get("error").cloned().unwrap_or(Value::Null));
                exchange_deliveries.push(Value::Object(entry));
            }
            exchange.insert("deliveries".to_string(), Value::Array(exchange_deliveries));
            outbox.insert("exchange".to_string(), Value::Object(exchange));
            outbox.insert(
                "createdAt".to_string(),
                message.get("createdAt").cloned().unwrap_or(Value::Null),
            );
            outbox.insert("status".to_string(), Value::String("completed".to_string()));
            outbox.insert("itemType".to_string(), Value::String("agent-exchange".to_string()));
            formatted.push(Value::Object(outbox));
        }
        for stored_delivery in &rows {
            if stored_delivery.get("recipientAgentId").and_then(Value::as_str) != Some(agent_id) {
                continue;
            }
            let delivery = mbc_public_delivery(stored_delivery, &positions, message);
            let mut row = Map::new();
            row.insert("id".to_string(), delivery.get("id").cloned().unwrap_or(Value::Null));
            let turn_id = mbc_first_turn_id(stored_delivery.get("planContinuation"), "turnIds")
                .or_else(|| {
                    mbc_first_turn_id(stored_delivery.get("resumeAfterUsageLimit"), "previousTurnIds")
                })
                .or_else(|| mbc_optional_string(stored_delivery.get("turnId")));
            if let Some(turn_id) = turn_id {
                row.insert("turnId".to_string(), Value::String(turn_id));
            }
            row.insert(
                "author".to_string(),
                Value::String(if sender_kind == "agent" { "agent" } else { "user" }.to_string()),
            );
            row.insert(
                "source".to_string(),
                Value::String(
                    if sender_kind == "agent" {
                        "agent"
                    } else if sender_kind == "routine" {
                        "routine"
                    } else {
                        "user"
                    }
                    .to_string(),
                ),
            );
            row.insert("text".to_string(), message_text.clone());
            if sender_kind == "agent" {
                row.insert(
                    "senderAgentId".to_string(),
                    message
                        .get("sender")
                        .and_then(|sender| sender.get("agentId"))
                        .cloned()
                        .unwrap_or(Value::Null),
                );
            }
            if let Some(member) = message.get("senderMember").filter(|item| mbc_js_truthy(Some(item))) {
                row.insert("senderMember".to_string(), member.clone());
            }
            row.insert("attachments".to_string(), mbc_attachments_summary(message));
            if let Some(voice) = message.get("voiceRecording").filter(|item| mbc_js_truthy(Some(item))) {
                if !mbc_js_truthy(voice.get("deletedAt")) {
                    row.insert("voiceRecording".to_string(), mbc_attachment_summary(voice));
                }
            }
            row.insert("replyToMessageId".to_string(), message_reply.clone());
            let delivery_id = delivery.get("id").cloned().unwrap_or(Value::Null);
            let delivery_status = delivery.get("status").cloned().unwrap_or(Value::Null);
            let delivery_position = delivery.get("position").cloned().unwrap_or(Value::Null);
            let mut delivery_ref = Map::new();
            delivery_ref.insert("id".to_string(), delivery_id.clone());
            delivery_ref.insert("status".to_string(), delivery_status.clone());
            delivery_ref.insert("position".to_string(), delivery_position.clone());
            row.insert("delivery".to_string(), Value::Object(delivery_ref));
            if sender_kind == "agent" {
                let mut exchange = Map::new();
                exchange.insert("direction".to_string(), Value::String("incoming".to_string()));
                exchange.insert("messageId".to_string(), Value::String(message_id.to_string()));
                exchange.insert(
                    "senderAgentId".to_string(),
                    message
                        .get("sender")
                        .and_then(|sender| sender.get("agentId"))
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                exchange.insert("recipientAgentIds".to_string(), Value::Array(recipient_ids.clone()));
                exchange.insert("replyToMessageId".to_string(), message_reply.clone());
                if expects_reply_false {
                    exchange.insert("expectsReply".to_string(), Value::Bool(false));
                }
                if let Some(sender_task) = message.get("senderTaskId").filter(|item| mbc_js_truthy(Some(item))) {
                    exchange.insert("senderTaskId".to_string(), sender_task.clone());
                }
                let mut exchange_deliveries: Vec<Value> = Vec::new();
                for item in &rows {
                    let public = mbc_public_delivery(item, &positions, message);
                    let mut entry = Map::new();
                    entry.insert("id".to_string(), public.get("id").cloned().unwrap_or(Value::Null));
                    entry.insert(
                        "recipientAgentId".to_string(),
                        public.get("recipientAgentId").cloned().unwrap_or(Value::Null),
                    );
                    entry.insert("status".to_string(), public.get("status").cloned().unwrap_or(Value::Null));
                    entry.insert("position".to_string(), public.get("position").cloned().unwrap_or(Value::Null));
                    entry.insert("error".to_string(), public.get("error").cloned().unwrap_or(Value::Null));
                    exchange_deliveries.push(Value::Object(entry));
                }
                exchange.insert("deliveries".to_string(), Value::Array(exchange_deliveries));
                row.insert("exchange".to_string(), Value::Object(exchange));
            }
            if sender_kind == "routine" {
                let sender = message.get("sender").cloned().unwrap_or(Value::Null);
                let mut routine = Map::new();
                routine.insert("routineId".to_string(), sender.get("routineId").cloned().unwrap_or(Value::Null));
                routine.insert("runId".to_string(), sender.get("runId").cloned().unwrap_or(Value::Null));
                routine.insert("name".to_string(), sender.get("routineName").cloned().unwrap_or(Value::Null));
                routine.insert(
                    "scheduledFor".to_string(),
                    sender.get("scheduledFor").cloned().unwrap_or(Value::Null),
                );
                row.insert("routine".to_string(), Value::Object(routine));
            }
            let created_at = match stored_delivery.get("steeredAt") {
                Some(Value::Null) | None => message.get("createdAt").cloned().unwrap_or(Value::Null),
                Some(value) => value.clone(),
            };
            row.insert("createdAt".to_string(), created_at);
            if stored_delivery.get("steeredAt").is_some() {
                row.insert("steered".to_string(), Value::Bool(true));
            }
            let status_after = delivery.get("status").and_then(Value::as_str).unwrap_or("");
            row.insert(
                "status".to_string(),
                Value::String(if status_after == "failed" { "failed" } else { "completed" }.to_string()),
            );
            if sender_kind == "agent" {
                row.insert("itemType".to_string(), Value::String("agent-exchange".to_string()));
            } else if sender_kind == "routine" {
                row.insert("itemType".to_string(), Value::String("routine".to_string()));
            } else if mbc_js_truthy(message.get("welcome")) {
                row.insert("itemType".to_string(), Value::String("agent_welcome".to_string()));
            }
            formatted.push(Value::Object(row));
        }
    }
    Ok(serde_json::json!({"messages": formatted}))
}

fn mb_op_move_to_task_plan(request: &Value) -> Result<Value, String> {
    let delivery = request.get("delivery").and_then(Value::as_object).cloned();
    let queue_updating = field_bool(request, "queueUpdating");
    let Some(delivery) = delivery else {
        return Ok(mbc_validation_error("error.backend.queuedMessageUnavailable"));
    };
    if delivery.get("status").and_then(Value::as_str) != Some("queued")
        || mbc_js_truthy(delivery.get("editId"))
        || queue_updating
    {
        return Ok(mbc_validation_error("error.backend.queuedMessageUnavailable"));
    }
    let Some(message) = request.get("message").and_then(Value::as_object).cloned() else {
        let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
        return Ok(mbc_validation_error(&format!("Mailbox message is missing: {message_id}")));
    };
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    if message.get("sender").and_then(|sender| sender.get("kind")).and_then(Value::as_str) != Some("user")
        || mbc_js_truthy(message.get("channelId"))
        || mbc_js_truthy(message.get("messaging"))
        || mbc_js_truthy(message.get("taskId"))
        || deliveries.len() != 1
    {
        return Ok(mbc_validation_error("error.backend.threadMoveRefused"));
    }
    let mut updated = message;
    updated.insert(
        "taskId".to_string(),
        request.get("taskId").cloned().unwrap_or(Value::Null),
    );
    Ok(serde_json::json!({"message": Value::Object(updated)}))
}

fn mb_op_reorder_queue_plan(request: &Value) -> Result<Value, String> {
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let delivery_ids = request.get("deliveryIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let is_held = |delivery: &Value| {
        mbc_js_truthy(delivery.get("editId")) || mbc_waits_plan(delivery)
    };
    let mut held_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for delivery in &deliveries {
        if is_held(delivery)
            && let Some(id) = delivery.get("id").and_then(Value::as_str)
        {
            held_ids.insert(id.to_string());
        }
    }
    let requested: Vec<String> = delivery_ids
        .iter()
        .filter_map(Value::as_str)
        .filter(|id| !held_ids.contains(*id))
        .map(str::to_string)
        .collect();
    let queued: Vec<&Value> = deliveries.iter().filter(|delivery| !is_held(delivery)).collect();
    let expected: std::collections::HashSet<String> = queued
        .iter()
        .filter_map(|delivery| delivery.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let requested_unique: std::collections::HashSet<&str> = requested.iter().map(String::as_str).collect();
    if requested.len() != queued.len()
        || requested_unique.len() != requested.len()
        || requested.iter().any(|id| !expected.contains(id))
    {
        return Ok(mbc_validation_error("error.backend.queueOrderStale"));
    }
    let mut sorted: Vec<Value> = deliveries.clone();
    sorted.sort_by(mbc_compare_queue);
    let mut next_visible = 0usize;
    let mut ordered_ids: Vec<String> = Vec::new();
    for delivery in &sorted {
        if is_held(delivery) {
            ordered_ids.push(delivery.get("id").and_then(Value::as_str).unwrap_or("").to_string());
        } else {
            ordered_ids.push(requested.get(next_visible).cloned().unwrap_or_default());
            next_visible += 1;
        }
    }
    let mut orders_by_id: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (index, id) in ordered_ids.iter().enumerate() {
        orders_by_id.insert(id.clone(), index);
    }
    let mut orders: Vec<Value> = Vec::new();
    for delivery in &deliveries {
        let id = delivery.get("id").and_then(Value::as_str).unwrap_or("");
        match orders_by_id.get(id) {
            Some(index) => orders.push(Value::from(*index)),
            None => orders.push(delivery.get("queueOrder").cloned().unwrap_or(Value::from(0))),
        }
    }
    let mut out = Map::new();
    out.insert("orders".to_string(), Value::Array(orders));
    Ok(Value::Object(out))
}

fn mb_op_queue_active_list(request: &Value) -> Result<Value, String> {
    let targets: Vec<String> = request
        .get("targets")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let combined = request.get("combined").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut combined_by_agent: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    for group in &combined {
        if let (Some(agent), Some(rows)) = (
            group.get(0).and_then(Value::as_str),
            group.get(1).and_then(Value::as_array),
        ) {
            combined_by_agent.insert(agent.to_string(), rows.clone());
        }
    }
    let messages = mbc_message_map(&request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default());
    let mut execution_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for message in messages.values() {
        if mbc_js_truthy(message.get("channelId"))
            || mbc_js_truthy(message.get("messaging"))
            || mbc_js_truthy(message.get("taskId"))
            || mbc_js_truthy(message.get("welcome"))
        {
            if let Some(id) = message.get("id").and_then(Value::as_str) {
                execution_ids.insert(id.to_string());
            }
        }
    }
    let mut snapshots: Vec<Value> = Vec::new();
    let mut missing: Vec<Value> = Vec::new();
    for agent_id in &targets {
        let deliveries = combined_by_agent.get(agent_id).cloned().unwrap_or_default();
        let welcome = deliveries.iter().any(|delivery| {
            let status = delivery.get("status").and_then(Value::as_str).unwrap_or("");
            matches!(status, "queued" | "starting" | "running")
                && delivery
                    .get("messageId")
                    .and_then(Value::as_str)
                    .and_then(|id| messages.get(id))
                    .and_then(|message| message.get("welcome"))
                    == Some(&Value::Bool(true))
        });
        let positions = mbc_queued_positions(&deliveries, Some(agent_id));
        let mut rows: Vec<&Value> = deliveries
            .iter()
            .filter(|delivery| {
                let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
                !execution_ids.contains(message_id)
            })
            .collect();
        rows.sort_by(|left, right| mbc_compare_queue(left, right));
        let mut listed: Vec<Value> = Vec::new();
        for delivery in rows {
            let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
            match messages.get(message_id) {
                Some(message) => listed.push(mbc_public_delivery(delivery, &positions, message)),
                None => missing.push(serde_json::json!({
                    "deliveryId": delivery.get("id").cloned().unwrap_or(Value::Null),
                    "messageId": delivery.get("messageId").cloned().unwrap_or(Value::Null),
                })),
            }
        }
        let mut snapshot = Map::new();
        snapshot.insert("agentId".to_string(), Value::String(agent_id.clone()));
        if welcome {
            snapshot.insert("welcome".to_string(), Value::Bool(true));
        }
        snapshot.insert("deliveries".to_string(), Value::Array(listed));
        snapshots.push(Value::Object(snapshot));
    }
    Ok(serde_json::json!({"snapshots": snapshots, "missing": missing}))
}

fn mb_op_task_work_view(request: &Value) -> Result<Value, String> {
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let messages = mbc_message_map(&request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default());
    let mut slim: Vec<Value> = Vec::new();
    for delivery in &deliveries {
        let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
        let message = messages.get(message_id);
        let text_or_empty = |key: &str| match message.and_then(|item| item.get(key)) {
            None | Some(Value::Null) => Value::String(String::new()),
            Some(value) => value.clone(),
        };
        let mut row = Map::new();
        row.insert("id".to_string(), delivery.get("id").cloned().unwrap_or(Value::Null));
        row.insert("status".to_string(), delivery.get("status").cloned().unwrap_or(Value::Null));
        row.insert("waitsPlan".to_string(), Value::Bool(mbc_waits_plan(delivery)));
        row.insert(
            "taskId".to_string(),
            message.and_then(|item| item.get("taskId")).cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "messageTaskId".to_string(),
            message.and_then(|item| item.get("taskId")).cloned().unwrap_or(Value::Null),
        );
        row.insert("messageText".to_string(), text_or_empty("text"));
        row.insert("messageCreatedAt".to_string(), text_or_empty("createdAt"));
        row.insert("queueOrder".to_string(), delivery.get("queueOrder").cloned().unwrap_or(Value::from(0)));
        row.insert("createdAt".to_string(), delivery.get("createdAt").cloned().unwrap_or(Value::Null));
        slim.push(Value::Object(row));
    }
    let grouped = mb_op_task_work_groups(&serde_json::json!({"deliveries": slim}))?;
    let encoded = grouped.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
    let parsed: Value = serde_json::from_str(encoded).map_err(|_| invalid())?;
    let groups = parsed.as_array().cloned().unwrap_or_default();
    let mut rendered: Vec<Value> = Vec::new();
    for group in groups {
        let mut positions: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        if let Some(queue) = group.get("queue").and_then(Value::as_array) {
            for entry in queue {
                if let (Some(id), Some(position)) = (
                    entry.as_array().and_then(|pair| pair.first()).and_then(Value::as_str),
                    entry.as_array().and_then(|pair| pair.get(1)).and_then(Value::as_f64),
                ) {
                    positions.insert(id.to_string(), position);
                }
            }
        }
        let mut queue_rows: Vec<Value> = Vec::new();
        if let Some(queue) = group.get("queue").and_then(Value::as_array) {
            for entry in queue {
                let delivery_id = entry.as_array().and_then(|pair| pair.first()).and_then(Value::as_str).unwrap_or("");
                let Some(delivery) = deliveries
                    .iter()
                    .find(|candidate| candidate.get("id").and_then(Value::as_str) == Some(delivery_id))
                else {
                    continue;
                };
                let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
                let Some(message) = messages.get(message_id) else { continue };
                queue_rows.push(mbc_public_delivery(delivery, &positions, message));
            }
        }
        let mut item = Map::new();
        item.insert("taskId".to_string(), group.get("taskId").cloned().unwrap_or(Value::Null));
        item.insert("queuedMessages".to_string(), group.get("queuedMessages").cloned().unwrap_or(Value::Array(Vec::new())));
        item.insert("queue".to_string(), Value::Array(queue_rows));
        item.insert("active".to_string(), group.get("active").cloned().unwrap_or(Value::Bool(false)));
        rendered.push(Value::Object(item));
    }
    Ok(serde_json::json!({"groups": rendered}))
}

fn mbc_reaction_actors_equal(left: Option<&Value>, right: Option<&Value>) -> bool {
    let left = left.and_then(Value::as_object);
    let right = right.and_then(Value::as_object);
    let left_kind = left.and_then(|item| item.get("kind")).and_then(Value::as_str).unwrap_or("");
    let right_kind = right.and_then(|item| item.get("kind")).and_then(Value::as_str).unwrap_or("");
    left_kind == right_kind
        && (left_kind == "user"
            || (right_kind == "agent"
                && left.and_then(|item| item.get("agentId")).and_then(Value::as_str)
                    == right.and_then(|item| item.get("agentId")).and_then(Value::as_str)))
}

fn mb_op_reaction_apply(request: &Value) -> Result<Value, String> {
    let agent_id = field_str(request, "agentId").ok_or_else(invalid)?;
    let message_id = field_str(request, "messageId").ok_or_else(invalid)?;
    let actor = request.get("actor").cloned().unwrap_or(Value::Null);
    let emoji = request.get("emoji").cloned().unwrap_or(Value::Null);
    let mut reactions = request.get("reactions").and_then(Value::as_array).cloned().unwrap_or_default();
    let index = reactions.iter().position(|reaction| {
        reaction.get("agentId").and_then(Value::as_str) == Some(agent_id)
            && reaction.get("messageId").and_then(Value::as_str) == Some(message_id)
            && mbc_reaction_actors_equal(reaction.get("actor"), Some(&actor))
    });
    if emoji.is_null() {
        let Some(index) = index else {
            return Ok(serde_json::json!({"changed": false, "reactions": reactions}));
        };
        reactions.remove(index);
    } else {
        let mut entry = Map::new();
        entry.insert("agentId".to_string(), Value::String(agent_id.to_string()));
        entry.insert("messageId".to_string(), Value::String(message_id.to_string()));
        entry.insert("emoji".to_string(), emoji);
        entry.insert("actor".to_string(), actor);
        entry.insert(
            "updatedAt".to_string(),
            request.get("updatedAt").cloned().unwrap_or(Value::Null),
        );
        match index {
            Some(index) => reactions[index] = Value::Object(entry),
            None => reactions.push(Value::Object(entry)),
        }
    }
    Ok(serde_json::json!({"changed": true, "reactions": reactions}))
}

fn mb_op_failed_request_plan(request: &Value) -> Result<Value, String> {
    let delivery_id = field_str(request, "deliveryId").ok_or_else(invalid)?;
    let recovered = field_bool(request, "recovered");
    let temporary = field_bool(request, "temporary");
    let messages = request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut messages_by_id: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    for message in &messages {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            messages_by_id.insert(id.to_string(), message.clone());
        }
    }
    let delivery = deliveries
        .iter()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(delivery_id))
        .cloned();
    let steered = delivery.as_ref().is_some_and(|item| {
        item.get("status").and_then(Value::as_str) == Some("interrupted")
            && item.get("steeredAt").is_some()
            && item.get("turnId").and_then(Value::as_str) != item.get("id").and_then(Value::as_str)
    });
    let outcome = delivery.as_ref().and_then(|item| {
        let status = item.get("status").and_then(Value::as_str)?;
        if status == "failed" || (status == "interrupted" && (steered || recovered)) {
            Some(status.to_string())
        } else {
            None
        }
    });
    let request_message = delivery
        .as_ref()
        .and_then(|item| item.get("messageId").and_then(Value::as_str))
        .and_then(|id| messages_by_id.get(id))
        .cloned();
    let Some(delivery) = delivery else {
        return Ok(serde_json::json!({"present": false}));
    };
    let Some(outcome) = outcome else {
        return Ok(serde_json::json!({"present": false}));
    };
    let Some(request_message) = request_message else {
        return Ok(serde_json::json!({"present": false}));
    };
    let sender = request_message.get("sender");
    let sender_kind = sender.and_then(|item| item.get("kind")).and_then(Value::as_str).unwrap_or("");
    if sender_kind != "agent" || mbc_js_truthy(request_message.get("channelId")) {
        return Ok(serde_json::json!({"present": false}));
    }
    let teammate_id = delivery.get("recipientAgentId").and_then(Value::as_str).unwrap_or("").to_string();
    let requester_id = sender.and_then(|item| item.get("agentId")).and_then(Value::as_str).unwrap_or("").to_string();
    if requester_id == teammate_id || requester_id.is_empty() {
        return Ok(serde_json::json!({"present": false}));
    }
    let request_id = request_message.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut current = messages_by_id.get(&request_id).cloned();
    let mut origin: Option<String> = None;
    while let Some(message) = current {
        let Some(id) = message.get("id").and_then(Value::as_str) else { break };
        if !visited.insert(id.to_string()) {
            break;
        }
        let parent = message
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .and_then(|parent_id| messages_by_id.get(parent_id).cloned());
        match parent {
            None => {
                origin = message
                    .get("sender")
                    .filter(|sender| sender.get("kind").and_then(Value::as_str) == Some("agent"))
                    .and_then(|sender| sender.get("agentId"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                break;
            }
            Some(parent) => current = Some(parent),
        }
    }
    if origin.as_deref().is_none_or(|value| value.is_empty() || value == teammate_id) {
        return Ok(serde_json::json!({"present": false}));
    }
    if request_message.get("expectsReply") == Some(&Value::Bool(false)) {
        return Ok(serde_json::json!({"present": false}));
    }
    let has_reply = messages.iter().any(|message| {
        message.get("sender").and_then(|sender| sender.get("kind")).and_then(Value::as_str) == Some("agent")
            && message.get("sender").and_then(|sender| sender.get("agentId")).and_then(Value::as_str) == Some(teammate_id.as_str())
            && message.get("replyToMessageId").and_then(Value::as_str) == Some(request_id.as_str())
    });
    if has_reply {
        return Ok(serde_json::json!({"present": false}));
    }
    let sender_task_present = request_message.get("senderTaskId").is_some_and(|value| mbc_js_truthy(Some(value)));
    let received = deliveries.iter().any(|delivery| {
        delivery.get("messageId").and_then(Value::as_str) == Some(request_id.as_str())
            && delivery.get("recipientAgentId").and_then(Value::as_str) == Some(teammate_id.as_str())
    });
    let answer_task_id = if sender_task_present && sender.and_then(|item| item.get("agentId")).and_then(Value::as_str) == Some(requester_id.as_str()) && received {
        request_message.get("senderTaskId").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let error_text = match delivery.get("error") {
        None | Some(Value::Null) => "The provider gave no reason.".to_string(),
        Some(value) => value.as_str().unwrap_or("").to_string(),
    };
    let error_part = mb_utf16_slice(&error_text, 2_000);
    let result_line = if outcome == "failed" {
        format!("Result: OpenBot note, not written by this teammate: the request failed before the teammate answered. {error_part}")
    } else if steered {
        "Result: OpenBot note, not written by this teammate: the request went into a running turn of the teammate, and that turn ended before the teammate answered.".to_string()
    } else {
        "Result: OpenBot note, not written by this teammate: the teammate's turn stopped when OpenBot or its provider restarted, before the teammate answered. Part of the work can be done.".to_string()
    };
    let unblock_line = if outcome == "failed" && temporary {
        "Unblock: The failure can be temporary. Send the request again one time if you still need the result. If it fails again, tell the user."
    } else if outcome == "failed" {
        "Unblock: The user must fix the cause, then ask for the request again."
    } else if steered {
        "Unblock: Send the request again if you still need the result."
    } else {
        "Unblock: Check what the teammate already did, then send the request again if you still need the result."
    };
    let text = format!("Status: blocked\n{result_line}\nEvidence: none\n{unblock_line}");
    let mut input = Map::new();
    input.insert(
        "sender".to_string(),
        serde_json::json!({"kind": "agent", "agentId": teammate_id.clone()}),
    );
    if let Some(requester_ids) = request_message.get("requesterIds").filter(|value| mbc_js_truthy(Some(value))) {
        input.insert("requesterIds".to_string(), requester_ids.clone());
    }
    input.insert("recipientAgentIds".to_string(), serde_json::json!([requester_id.clone()]));
    input.insert("text".to_string(), Value::String(text));
    input.insert("replyToMessageId".to_string(), Value::String(request_id));
    input.insert("expectsReply".to_string(), Value::Bool(false));
    input.insert(
        "idempotencyKey".to_string(),
        Value::String(format!("failed-request:{delivery_id}")),
    );
    Ok(serde_json::json!({
        "present": true,
        "requesterId": requester_id,
        "answerTaskId": answer_task_id,
        "input": Value::Object(input),
    }))
}

fn mb_op_return_task_answers_plan(request: &Value) -> Result<Value, String> {
    let agent_id = field_str(request, "agentId").ok_or_else(invalid)?;
    let task_id = field_str(request, "taskId").ok_or_else(invalid)?;
    let deliveries = request.get("deliveries").and_then(Value::as_array).cloned().unwrap_or_default();
    let messages = mbc_message_map(&request.get("messages").and_then(Value::as_array).cloned().unwrap_or_default());
    let mut ids: Vec<Value> = Vec::new();
    let mut patched: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for delivery in &deliveries {
        let message_id = delivery.get("messageId").and_then(Value::as_str).unwrap_or("");
        let Some(message) = messages.get(message_id) else {
            return Ok(mbc_validation_error(&format!("Mailbox message is missing: {message_id}")));
        };
        let sender_kind = message
            .get("sender")
            .and_then(|sender| sender.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let sender_agent = message
            .get("sender")
            .and_then(|sender| sender.get("agentId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let reply_not_null = message.get("replyToMessageId") != Some(&Value::Null);
        let matches = message.get("taskId").and_then(Value::as_str) == Some(task_id)
            && sender_kind == "agent"
            && (sender_agent != agent_id || reply_not_null);
        if matches {
            let id = message.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if seen.insert(id.clone()) {
                let mut answer = message.as_object().cloned().unwrap_or_default();
                answer.remove("taskId");
                ids.push(Value::String(id));
                patched.push(Value::Object(answer));
            }
        }
    }
    Ok(serde_json::json!({"ids": ids, "messages": patched}))
}

fn mb_op_begin_queue_edit_plan(request: &Value) -> Result<Value, String> {
    if field_bool(request, "queueUpdating") {
        return Ok(mbc_validation_error("beingSaved"));
    }
    let delivery = request.get("delivery").and_then(Value::as_object);
    let status = delivery.and_then(|item| item.get("status")).and_then(Value::as_str);
    let existing_edit = delivery.and_then(|item| item.get("editId")).and_then(Value::as_str);
    let edit_id = field_str(request, "editId").unwrap_or("");
    if status != Some("queued") {
        return Ok(mbc_validation_error("notQueued"));
    }
    if existing_edit.is_some() && existing_edit != Some(edit_id) {
        return Ok(mbc_validation_error("editedElsewhere"));
    }
    Ok(serde_json::json!({"ok": true}))
}

fn mb_op_retain_queue_edit_plan(request: &Value) -> Result<Value, String> {
    if field_bool(request, "queueUpdating") {
        return Ok(mbc_validation_error("beingSaved"));
    }
    let delivery = request.get("delivery").and_then(Value::as_object);
    let status = delivery.and_then(|item| item.get("status")).and_then(Value::as_str);
    let delivery_edit = delivery.and_then(|item| item.get("editId")).and_then(Value::as_str);
    let edit_id = field_str(request, "editId").unwrap_or("");
    if status != Some("queued") || delivery_edit != Some(edit_id) {
        return Ok(mbc_validation_error("editUnavailable"));
    }
    let draft_ids = request.get("draftIds").and_then(Value::as_array).cloned().unwrap_or_default();
    let unique: std::collections::HashSet<&str> = draft_ids.iter().filter_map(Value::as_str).collect();
    if draft_ids.len() > 10 || unique.len() != draft_ids.len() {
        return Ok(mbc_validation_error("countInvalid"));
    }
    let drafts = request.get("drafts").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut indices: Vec<Value> = Vec::new();
    for item in &draft_ids {
        let id = item.as_str().unwrap_or("");
        let found = drafts
            .iter()
            .position(|draft| draft.get("id").and_then(Value::as_str) == Some(id));
        let Some(index) = found else {
            return Ok(serde_json::json!({"error": "draftGone", "draftGoneId": id}));
        };
        let draft = &drafts[index];
        if let Some(owner) = draft.get("ownerEditId").and_then(Value::as_str).filter(|value| !value.is_empty())
            && owner != edit_id
        {
            return Ok(mbc_validation_error("error.backend.attachmentInOtherEdit"));
        }
        indices.push(Value::from(index));
    }
    Ok(serde_json::json!({"draftIndices": indices}))
}

fn mb_op_matches_finished_queue_save(request: &Value) -> Result<Value, String> {
    let delivery = request.get("delivery").and_then(Value::as_object);
    let edit_id = field_str(request, "editId").ok_or_else(invalid)?;
    let outcome = delivery
        .and_then(|item| item.get("finishedEditOutcomes"))
        .and_then(|outcomes| outcomes.get(edit_id));
    let matches = match outcome {
        Some(entry) if entry.get("action").and_then(Value::as_str) == Some("save") => {
            let text = request.get("text").cloned().unwrap_or(Value::Null);
            let keep = request.get("keepAttachmentIds").cloned().unwrap_or(Value::Null);
            let drafts = request.get("attachmentDraftIds").cloned().unwrap_or(Value::Null);
            entry.get("saveHash").and_then(Value::as_str) == Some(mbc_queue_save_hash(&text, &keep, &drafts).as_str())
        }
        _ => false,
    };
    Ok(serde_json::json!({"value": matches}))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "routineRunTurns" => mb_op_routine_run_turns(&request),
        "queueList" => mb_op_queue_list(&request),
        "queueRoutineList" => mb_op_queue_routine_list(&request),
        "enqueueValidate" => mb_op_enqueue_validate(&request),
        "enqueueBuild" => mb_op_enqueue_build(&request),
        "channelAttachmentsValidate" => mb_op_channel_attachments_validate(&request),
        "channelAttachmentsBuild" => mb_op_channel_attachments_build(&request),
        "queuedEditValidate" => mb_op_queued_edit_validate(&request),
        "queuedEditApply" => mb_op_queued_edit_apply(&request),
        "conversationFormat" => mb_op_conversation_format(&request),
        "moveToTaskPlan" => mb_op_move_to_task_plan(&request),
        "reorderQueuePlan" => mb_op_reorder_queue_plan(&request),
        "queueActiveList" => mb_op_queue_active_list(&request),
        "taskWorkView" => mb_op_task_work_view(&request),
        "reactionApply" => mb_op_reaction_apply(&request),
        "failedRequestPlan" => mb_op_failed_request_plan(&request),
        "returnTaskAnswersPlan" => mb_op_return_task_answers_plan(&request),
        "beginQueueEditPlan" => mb_op_begin_queue_edit_plan(&request),
        "retainQueueEditPlan" => mb_op_retain_queue_edit_plan(&request),
        "matchesFinishedQueueSave" => mb_op_matches_finished_queue_save(&request),
        "plainOwnTaskReport" => mb_op_plain_own_task_report(&request),
        "answeredInReportTurn" => mb_op_answered_in_report(&request),
        "outgoingClassification" => mb_op_outgoing_classification(&request),
        "conversationSelection" => mb_op_conversation_selection(&request),
        "awaitedCandidates" => mb_op_awaited_candidates(&request),
        "taskRequestExtend" => mb_op_task_request_extend(&request),
        "openIndexStart" => mb_op_open_index_start(&request),
        "laneOf" => mb_op_lane_of(&request),
        "conversationStructureReuse" => mb_op_conversation_structure_reuse(&request),
        "answerReturn" => mb_op_answer_return(&request),
        "pendingReturns" => mb_op_pending_returns(&request),
        "savedGeneration" => mb_op_saved_generation(&request),
        "attachmentPaths" => mb_op_attachment_paths(&request),
        "answersHandled" => mb_op_answers_handled(&request),
        "sideThreadWaits" => mb_op_side_thread_waits(&request),
        "hasOwnReply" => mb_op_has_own_reply(&request),
        "startRunGuards" => mb_op_start_run_guards(&request),
        "conversationIndexDecision" => mb_op_conversation_index_decision(&request),
        "userRequestOfReply" => mb_op_user_request_of_reply(&request),
        "listStoredFilesPlan" => mb_op_list_stored_files_plan(&request),
        "retainEditDecision" => mb_op_retain_edit_decision(&request),
        "queueGrouping" => mb_op_queue_grouping(&request),
        "beginQueueEditDecision" => mb_op_begin_queue_edit_decision(&request),
        "turnServesExternal" => mb_op_turn_serves_external(&request),
        "finishCancellationDecision" => mb_op_finish_cancellation_decision(&request),
        "addConversationEntries" => mb_op_add_conversation_entries(&request),
        "withCurrentAgentKeys" => mb_op_with_current_agent_keys(&request),
        "toCurrentActor" => mb_op_to_current_actor(&request),
        "toCurrentReaction" => mb_op_to_current_reaction(&request),
        "toCurrentMessage" => mb_op_to_current_message(&request),
        "reactionParams" => mb_op_reaction_params(&request),
        "appendDecision" => mb_op_append_decision(&request),
        "placeOpenDeliveryDecision" => mb_op_place_open_delivery_decision(&request),
        "extendKeptIndexDecision" => mb_op_extend_kept_index_decision(&request),
        "taskWorkGroups" => mb_op_task_work_groups(&request),
        "runtimeWorkSelect" => mb_op_runtime_work_select(&request),
        "attachmentRows" => mb_op_attachment_rows(&request),
        "messageParams" => mb_op_message_params(&request),
        "deliveryParams" => mb_op_delivery_params(&request),
        "reactionKey" => mb_op_reaction_key(&request),
        "storedAttachmentIds" => mb_op_stored_attachment_ids(&request),
        "normalizeStoredState" => mb_op_normalize_stored_state(&request),
        "toCurrentMailboxState" => mb_op_to_current_mailbox_state(&request),
        "isStoredAttachment" => mb_op_is_stored_attachment(&request),
        "isMessagingOrigin" => mb_op_is_messaging_origin(&request),
        "isStoredReactionActor" => mb_op_is_stored_reaction_actor(&request),
        "reactionActorsEqual" => mb_op_reaction_actors_equal(&request),
        "compareReactionActors" => mb_op_compare_reaction_actors(&request),
        "queueSaveHash" => mb_op_queue_save_hash(&request),
        "isChatMessageFromPerson" => mb_op_is_chat_message_from_person(&request),
        "isAnswer" => mb_op_is_answer(&request),
        "isTeammateReply" => mb_op_is_teammate_reply(&request),
        "answersSameRequest" => mb_op_answers_same_request(&request),
        "keptDraftExpired" => mb_op_kept_draft_expired(&request),
        "isFinishedEditOutcomes" => mb_op_is_finished_edit_outcomes(&request),
        "messageFiles" => mb_op_message_files(&request),
        "conversationEntry" => mb_op_conversation_entry(&request),
        "storedRowId" => mb_op_stored_row_id(&request),
        "channelLane" => {
            let channel_id = field_str(&request, "channelId").ok_or_else(invalid)?;
            string_result(&format!("{CHANNEL_LANE_PREFIX}{channel_id}"))
        }
        "laneChannelId" => {
            let lane = field_str(&request, "lane");
            nullable_result(
                lane.and_then(|value| value.strip_prefix(CHANNEL_LANE_PREFIX))
                    .map(str::to_string),
            )
        }
        "waitsPlanContinuation" => {
            let status = field_str(&request, "status").unwrap_or("");
            bool_result(status == "queued" && field_bool(&request, "planQueued"))
        }
        "isActiveDelivery" => {
            let status = field_str(&request, "status").unwrap_or("");
            bool_result(matches!(status, "queued" | "starting" | "running"))
        }
        "compareQueueOrder" => {
            let left_order = request.get("leftOrder").and_then(Value::as_f64).ok_or_else(invalid)?;
            let right_order = request.get("rightOrder").and_then(Value::as_f64).ok_or_else(invalid)?;
            let value = if left_order != right_order {
                left_order - right_order
            } else {
                let left_created = field_str(&request, "leftCreatedAt").unwrap_or("");
                let right_created = field_str(&request, "rightCreatedAt").unwrap_or("");
                if left_created != right_created {
                    if left_created < right_created { -1.0 } else { 1.0 }
                } else {
                    let left_id = field_str(&request, "leftId").unwrap_or("");
                    let right_id = field_str(&request, "rightId").unwrap_or("");
                    if left_id == right_id {
                        0.0
                    } else if left_id < right_id {
                        -1.0
                    } else {
                        1.0
                    }
                }
            };
            let mut result = Map::new();
            result.insert("value".to_string(), serde_json::json!(value));
            Ok(Value::Object(result))
        }
        "sameIdempotencyMark" => {
            let same_source_ref = field_bool(&request, "sameSourceRef");
            let left_revision = request.get("leftRevision").and_then(Value::as_f64);
            let right_revision = request.get("rightRevision").and_then(Value::as_f64);
            bool_result(same_source_ref && left_revision == right_revision)
        }
        "sourceTurnIdOfKey" => {
            let key = field_str(&request, "key").ok_or_else(invalid)?;
            let parts: Vec<&str> = key.split(':').collect();
            nullable_result(if parts.len() >= 3 {
                Some(parts[parts.len() - 2].to_string())
            } else {
                None
            })
        }
        "readStoredMailbox" => read_stored_mailbox_op(&request),
        "mailboxWire" => {
            let changes = request.get("changes").and_then(Value::as_object).cloned().unwrap_or_default();
            let string_list = |key: &str| -> Vec<Value> {
                changes
                    .get(key)
                    .and_then(Value::as_array)
                    .map(|items| items.clone())
                    .unwrap_or_default()
            };
            let mut rendered = Map::new();
            rendered.insert("messageIds".to_string(), Value::Array(string_list("messageIds")));
            rendered.insert("deliveryIds".to_string(), Value::Array(string_list("deliveryIds")));
            rendered.insert("draftIds".to_string(), Value::Array(string_list("draftIds")));
            rendered.insert(
                "generatedAttachmentIds".to_string(),
                Value::Array(string_list("generatedAttachmentIds")),
            );
            rendered.insert("reactionKeys".to_string(), Value::Array(string_list("reactionKeys")));
            rendered.insert(
                "idempotencyUpserts".to_string(),
                Value::Array(string_list("idempotencyUpserts")),
            );
            rendered.insert(
                "idempotencyDeletes".to_string(),
                Value::Array(string_list("idempotencyDeletes")),
            );
            rendered.insert(
                "messageLookup".to_string(),
                request.get("messageLookup").cloned().unwrap_or(Value::Null),
            );
            rendered.insert(
                "deliveryLookup".to_string(),
                request.get("deliveryLookup").cloned().unwrap_or(Value::Null),
            );
            string_result(&Value::Object(rendered).to_string())
        }
        "mailboxStatements" => {
            let mut statements = Map::new();
            statements.insert("olderEventsDelete".to_string(), Value::String("DELETE FROM orchestration_events\n       WHERE aggregate_type = 'mailbox' AND aggregate_id = 'mailbox' AND sequence < ?\n       RETURNING command_id".to_string()));
            statements.insert("messageUpsert".to_string(), Value::String("\n      INSERT INTO projection_mailbox_messages\n        (message_id, sender_kind, sender_agent_id, text, reply_to_message_id, created_at, message_json, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(message_id) DO UPDATE SET\n        sender_kind = excluded.sender_kind,\n        sender_agent_id = excluded.sender_agent_id,\n        text = excluded.text,\n        reply_to_message_id = excluded.reply_to_message_id,\n        created_at = excluded.created_at,\n        message_json = excluded.message_json,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_mailbox_messages.message_json IS NOT excluded.message_json\n    ".to_string()));
            statements.insert("messageDelete".to_string(), Value::String("DELETE FROM projection_mailbox_messages WHERE message_id = ?".to_string()));
            statements.insert("messageJson".to_string(), Value::String("SELECT message_json FROM projection_mailbox_messages WHERE message_id = ?".to_string()));
            statements.insert("deliveryUpsert".to_string(), Value::String("\n      INSERT INTO projection_deliveries\n        (delivery_id, message_id, recipient_agent_id, status, turn_id, error, created_at, delivery_json, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(delivery_id) DO UPDATE SET\n        message_id = excluded.message_id,\n        recipient_agent_id = excluded.recipient_agent_id,\n        status = excluded.status,\n        turn_id = excluded.turn_id,\n        error = excluded.error,\n        created_at = excluded.created_at,\n        delivery_json = excluded.delivery_json,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_deliveries.delivery_json IS NOT excluded.delivery_json\n    ".to_string()));
            statements.insert("deliveryDelete".to_string(), Value::String("DELETE FROM projection_deliveries WHERE delivery_id = ?".to_string()));
            statements.insert("queueUpsert".to_string(), Value::String("\n      INSERT INTO projection_queue_state\n        (agent_id, paused, metadata_json, last_event_sequence) VALUES (?, ?, ?, ?)\n      ON CONFLICT(agent_id) DO UPDATE SET\n        paused = excluded.paused,\n        metadata_json = excluded.metadata_json,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_queue_state.paused IS NOT excluded.paused\n        OR projection_queue_state.metadata_json IS NOT excluded.metadata_json\n    ".to_string()));
            statements.insert("queueStateDelete".to_string(), Value::String("DELETE FROM projection_queue_state WHERE agent_id NOT IN (SELECT value FROM json_each(?))".to_string()));
            statements.insert("reactionUpsert".to_string(), Value::String("\n      INSERT INTO projection_reactions\n        (agent_id, message_id, actor_kind, actor_agent_id, emoji, updated_at, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(agent_id, message_id, actor_kind, actor_agent_id) DO UPDATE SET\n        emoji = excluded.emoji,\n        updated_at = excluded.updated_at,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_reactions.emoji IS NOT excluded.emoji\n        OR projection_reactions.updated_at IS NOT excluded.updated_at\n    ".to_string()));
            statements.insert("reactionDelete".to_string(), Value::String("DELETE FROM projection_reactions\n       WHERE agent_id = ? AND message_id = ? AND actor_kind = ? AND actor_agent_id = ?".to_string()));
            statements.insert("attachmentUpsert".to_string(), Value::String("\n      INSERT INTO projection_attachments\n        (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)\n      VALUES (?, ?, ?, ?, ?, ?, ?, ?)\n      ON CONFLICT(attachment_id) DO UPDATE SET\n        owner_kind = excluded.owner_kind,\n        owner_id = excluded.owner_id,\n        name = excluded.name,\n        path = excluded.path,\n        metadata_json = excluded.metadata_json,\n        created_at = excluded.created_at,\n        last_event_sequence = excluded.last_event_sequence\n      WHERE projection_attachments.owner_kind IS NOT excluded.owner_kind\n        OR projection_attachments.owner_id IS NOT excluded.owner_id\n        OR projection_attachments.name IS NOT excluded.name\n        OR projection_attachments.path IS NOT excluded.path\n        OR projection_attachments.metadata_json IS NOT excluded.metadata_json\n    ".to_string()));
            statements.insert("attachmentDelete".to_string(), Value::String("DELETE FROM projection_attachments WHERE attachment_id = ? AND owner_kind = ? AND owner_id = ?".to_string()));
            statements.insert("idempotencyUpsert".to_string(), Value::String("\n      INSERT INTO projection_mailbox_idempotency (idempotency_key, message_id)\n      VALUES (?, ?)\n      ON CONFLICT(idempotency_key) DO UPDATE SET\n        message_id = excluded.message_id\n      WHERE projection_mailbox_idempotency.message_id IS NOT excluded.message_id\n    ".to_string()));
            statements.insert("idempotencyDelete".to_string(), Value::String("DELETE FROM projection_mailbox_idempotency WHERE idempotency_key = ?".to_string()));
            statements.insert("outboxInsert".to_string(), Value::String("\n      INSERT OR IGNORE INTO file_deletion_outbox\n        (id, path, reason, created_at, attempts, last_error)\n      VALUES (?, ?, ?, ?, 0, NULL)\n    ".to_string()));
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(Value::Object(statements).to_string()));
            Ok(Value::Object(out))
        }
        "isStoredMessage" => bool_result(mv_is_stored_message(&request)),
        "isStoredDelivery" => bool_result(mv_is_stored_delivery(&request)),
        "isStoredDraft" => bool_result(mv_is_attachment(request.get("value")).then_some_maybe_draft(&request)),
        "isStoredGenerated" => bool_result(mv_is_stored_generated(&request)),
        "isStoredReaction" => bool_result(mv_is_stored_reaction(&request)),
        "isStoredState" => bool_result(mv_is_stored_state(&request)),
        "heldTaskId" => {
            let task_id = field_str(&request, "taskId").map(str::to_string);
            let sender_task_id = field_str(&request, "senderTaskId").map(str::to_string);
            nullable_result(task_id.or(sender_task_id))
        }
        "voiceTransferId" => {
            let message_id = field_str(&request, "messageId").ok_or_else(invalid)?;
            string_result(&format!("voice-{message_id}"))
        }
        "conversationTime" => {
            let created_at = field_str(&request, "createdAt").ok_or_else(invalid)?;
            let value = if field_bool(&request, "ownMessage") {
                created_at.to_string()
            } else {
                field_str(&request, "steeredAt").unwrap_or(created_at).to_string()
            };
            string_result(&value)
        }
        "isTaskRequest" => {
            bool_result(
                field_bool(&request, "hasSenderTaskId")
                    && field_bool(&request, "senderKindAgent")
                    && field_bool(&request, "expectsReplyNotFalse"),
            )
        }
        "reactionRowKey" => {
            let agent_id = request.get("agentId").and_then(Value::as_str).ok_or_else(invalid)?;
            let message_id = request.get("messageId").and_then(Value::as_str).ok_or_else(invalid)?;
            let actor_kind = request.get("actorKind").unwrap_or(&Value::Null);
            let actor_agent_id = request.get("actorAgentId").and_then(Value::as_str);
            let kind_text = match actor_kind.as_str() {
                Some("agent") => "agent",
                Some(other) => other,
                _ => return Err(invalid()),
            };
            let actor_part = if kind_text == "agent" {
                actor_agent_id.ok_or_else(invalid)?
            } else {
                ""
            };
            let values = vec![
                Value::String(agent_id.to_string()),
                Value::String(message_id.to_string()),
                Value::String(kind_text.to_string()),
                Value::String(actor_part.to_string()),
            ];
            string_result(&serde_json::to_string(&values).map_err(|_| invalid())?)
        }
        "parseReactionRowKey" => {
            let key = request.get("key").and_then(Value::as_str).ok_or_else(invalid)?;
            let parsed: Value = serde_json::from_str(key).map_err(|_| invalid())?;
            let items = parsed.as_array().ok_or_else(invalid)?;
            if items.len() < 4 {
                return Err(invalid());
            }
            let mut parts: Vec<Value> = Vec::new();
            for item in items.iter().take(4) {
                parts.push(Value::String(item.as_str().ok_or_else(invalid)?.to_string()));
            }
            let mut result = Map::new();
            result.insert("parts".to_string(), Value::Array(parts));
            Ok(Value::Object(result))
        }
        "rowKeyJson" => {
            let values = request.get("values").and_then(Value::as_array).ok_or_else(invalid)?;
            let strings: Vec<String> = values
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, String>>()?;
            string_result(&serde_json::to_string(&strings).map_err(|_| invalid())?)
        }
        "absentKeys" => {
            let keys = request.get("keys").and_then(Value::as_array).ok_or_else(invalid)?;
            let present = request.get("present").and_then(Value::as_array).ok_or_else(invalid)?;
            let present_strings: Vec<&str> = present.iter().filter_map(Value::as_str).collect();
            let absent: Vec<Value> = keys
                .iter()
                .filter(|key| {
                    key.as_str()
                        .is_some_and(|name| !present_strings.contains(&name))
                })
                .cloned()
                .collect();
            let mut result = Map::new();
            result.insert("keys".to_string(), Value::Array(absent));
            Ok(Value::Object(result))
        }
        "changedRowKeys" => {
            let row_keys = request.get("rowKeys").and_then(Value::as_array).ok_or_else(invalid)?;
            let key_set = request.get("keySet").and_then(Value::as_array).ok_or_else(invalid)?;
            let wanted: Vec<&str> = key_set.iter().filter_map(Value::as_str).collect();
            let selected: Vec<Value> = row_keys
                .iter()
                .filter(|key| key.as_str().is_some_and(|name| wanted.contains(&name)))
                .cloned()
                .collect();
            let mut result = Map::new();
            result.insert("keys".to_string(), Value::Array(selected));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mailbox_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mailbox_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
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
