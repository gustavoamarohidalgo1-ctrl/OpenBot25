use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn set_field(record: &mut Map<String, Value>, key: &str, value: Value) {
    record.insert(key.to_string(), value);
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn record_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    input.get(key).and_then(Value::as_object)
}

fn skip() -> Value {
    let mut out = Map::new();
    set_field(&mut out, "action", Value::String("skip".to_string()));
    Value::Object(out)
}

fn has_attachments(message: &Map<String, Value>) -> bool {
    message
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty())
}

fn has_question_prompt(message: &Map<String, Value>) -> bool {
    matches!(message.get("questionPrompt"), Some(Value::Object(_)))
}

fn nested_text<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record
        .get(key)
        .and_then(Value::as_object)
        .and_then(|inner| inner.get("text"))
        .and_then(Value::as_str)
}


fn nested_status(record: &Map<String, Value>) -> Option<&str> {
    record
        .get("message")
        .and_then(Value::as_object)
        .and_then(|inner| inner.get("status"))
        .and_then(Value::as_str)
}

fn nested_item_type(record: &Map<String, Value>) -> Option<&str> {
    record
        .get("message")
        .and_then(Value::as_object)
        .and_then(|inner| inner.get("itemType"))
        .and_then(Value::as_str)
}

fn by_assignment<'a>(input: &'a Map<String, Value>, key: &str, assignment_id: &str) -> Option<&'a Value> {
    input
        .get(key)
        .and_then(Value::as_object)
        .and_then(|table| table.get(assignment_id))
}

fn capture_decision(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "candidate") {
        return Ok(skip());
    }
    let message = record_of(input, "message").ok_or_else(invalid)?.clone();
    let message_id_text = text_of(&message, "id").ok_or_else(invalid)?.to_string();
    let turn_id = text_of(&message, "turnId").map(str::to_string);
    let author = text_of(&message, "author").unwrap_or("");
    let status = text_of(&message, "status").unwrap_or("");
    let late = record_of(input, "lateAssignment").cloned();
    let owner = record_of(input, "ownerAssignment").cloned().or_else(|| late.clone());
    if owner.is_none() && turn_id.is_some() && flag(input, "hasProviderTurn") {
        return Ok(skip());
    }
    let note = text_of(input, "note").map(str::to_string);
    let existing_message = record_of(input, "existingMessage").cloned();
    let existing_result_note = record_of(input, "existingResultNote").cloned();
    let suffix = text_of(input, "resultNoteSuffix").unwrap_or(":result");
    let entry_id = if note.is_some()
        && existing_message.is_none()
        && (note.as_deref() == Some("result") || existing_result_note.is_some())
    {
        format!("{message_id_text}{suffix}")
    } else {
        message_id_text.clone()
    };
    let original = if entry_id == message_id_text {
        existing_message
    } else {
        existing_result_note
    };
    if original.is_none()
        && (note.as_deref() == Some("pending") || (note.as_deref() == Some("running") && status == "streaming"))
    {
        return Ok(skip());
    }
    let active = record_of(input, "activeAssignment").cloned();
    let snapshot_active_turn = text_of(input, "snapshotActiveTurnId");
    let assignment = match owner {
        Some(owner) => Some(owner),
        None => {
            let use_active = flag(input, "turnIdFilterSet")
                || turn_id.as_deref() == snapshot_active_turn
                || (original.is_some()
                    && active.is_some()
                    && text_of(original.as_ref().unwrap(), "taskId")
                        == active.as_ref().and_then(|record| text_of(record, "taskId")));
            if use_active { active } else { None }
        }
    };
    let Some(assignment) = assignment else {
        return Ok(skip());
    };
    let assignment_id = text_of(&assignment, "id").ok_or_else(invalid)?.to_string();
    let assignment_task_revision = assignment.get("taskRevision").and_then(Value::as_i64);
    let task = by_assignment(input, "tasksByAssignment", &assignment_id)
        .and_then(Value::as_object)
        .cloned();
    let assignment_active = by_assignment(input, "activeFlagsByAssignment", &assignment_id)
        .and_then(Value::as_bool)
        == Some(true);
    if original.is_none() && !assignment_active {
        let task_state = task.as_ref().and_then(|record| text_of(record, "state"));
        let task_revision = task.as_ref().and_then(|record| record.get("revision")).and_then(Value::as_i64);
        if late.is_none()
            || status == "streaming"
            || task.is_none()
            || task_state != Some("completed")
            || task_revision != assignment_task_revision
            || flag(input, "archived")
        {
            return Ok(skip());
        }
    }
    let mut msg = message.clone();
    let transformed_text = text_of(input, "transformedText").ok_or_else(invalid)?.to_string();
    set_field(&mut msg, "text", Value::String(transformed_text.clone()));
    let is_assistant = author == "assistant";
    if original.is_none()
        && is_assistant
        && transformed_text.trim().is_empty()
        && !has_attachments(&msg)
        && !has_question_prompt(&msg)
    {
        return Ok(skip());
    }
    let shown = by_assignment(input, "shownByAssignment", &assignment_id).and_then(Value::as_bool) == Some(true);
    if original.is_none() && flag(input, "isNoUpdateMarker") && !shown {
        return Ok(skip());
    }
    let item_type = text_of(&msg, "itemType").map(str::to_string);
    if original.is_none()
        && is_assistant
        && status == "streaming"
        && (item_type.as_deref() == Some("final_answer") || item_type.as_deref() == Some("agentMessage"))
        && flag(input, "provisionalAnswers")
    {
        return Ok(skip());
    }
    let result = by_assignment(input, "resultsByAssignment", &assignment_id)
        .and_then(Value::as_object)
        .cloned();
    let result_text = result.as_ref().and_then(|record| nested_text(record, "message"));
    let original_streaming = original
        .as_ref()
        .and_then(|record| nested_status(record))
        == Some("streaming");
    if result_text == Some(transformed_text.as_str()) && !original_streaming {
        return Ok(skip());
    }
    let result_is_end =
        by_assignment(input, "resultIsEndByAssignment", &assignment_id).and_then(Value::as_bool) == Some(true);
    let end = if result_is_end {
        result.clone()
    } else {
        by_assignment(input, "endRepliesByAssignment", &assignment_id)
            .and_then(Value::as_object)
            .cloned()
    };
    if let Some(end_record) = &end {
        let end_sequence = end_record.get("sequence").and_then(Value::as_i64);
        let original_commentary = original.as_ref().is_some_and(|record| {
            nested_item_type(record) == Some("commentary")
                && record.get("sequence").and_then(Value::as_i64) > end_sequence
        });
        let original_absent_ok = assignment_active || late.is_some();
        if is_assistant
            && !has_question_prompt(&msg)
            && !has_attachments(&msg)
            && (item_type.is_none() || item_type.as_deref() == Some("agentMessage") || item_type.as_deref() == Some("final_answer"))
            && (if original.is_some() { original_commentary } else { original_absent_ok })
        {
            set_field(&mut msg, "itemType", Value::String("commentary".to_string()));
        }
    }
    let routine_quiet_type = text_of(input, "routineQuietType").unwrap_or("");
    let current_item_type = text_of(&msg, "itemType").unwrap_or("");
    if is_assistant
        && (current_item_type == routine_quiet_type
            || (flag(input, "isTextAnswer") && turn_id.is_some() && flag(input, "quietTurn")))
    {
        set_field(&mut msg, "itemType", Value::String("commentary".to_string()));
    }
    let reply_task = by_assignment(input, "replyTaskByAssignment", &assignment_id).and_then(Value::as_bool) == Some(true);
    let msg_item_type = text_of(&msg, "itemType").unwrap_or("");
    let has_reply = matches!(msg.get("replyToMessageId"), Some(Value::String(text)) if !text.is_empty());
    if task.is_some() && reply_task && is_assistant && !has_reply && msg_item_type != "commentary" {
        let request_id = task
            .as_ref()
            .and_then(|record| record.get("requestMessageId"))
            .cloned()
            .unwrap_or(Value::Null);
        set_field(&mut msg, "replyToMessageId", request_id);
    }
    if entry_id != message_id_text {
        set_field(&mut msg, "id", Value::String(entry_id.clone()));
    }
    let task_revision = task.as_ref().and_then(|record| record.get("revision")).and_then(Value::as_i64);
    let original_superseded = original
        .as_ref()
        .and_then(|record| record.get("superseded"))
        .and_then(Value::as_bool)
        == Some(true);
    let new_message_id = if original_superseded && task_revision == assignment_task_revision {
        format!("{entry_id}-revision-{}", task_revision.unwrap_or(0))
    } else {
        entry_id.clone()
    };
    let superseded = task_revision != assignment_task_revision
        || (new_message_id == entry_id && original_superseded);
    let mut author_record = Map::new();
    set_field(&mut author_record, "kind", Value::String("agent".to_string()));
    set_field(
        &mut author_record,
        "id",
        Value::String(text_of(input, "snapshotAgentId").unwrap_or("").to_string()),
    );
    set_field(
        &mut author_record,
        "name",
        Value::String(text_of(input, "authorName").unwrap_or("").to_string()),
    );
    let mut value = Map::new();
    set_field(&mut value, "id", Value::String(new_message_id.clone()));
    set_field(
        &mut value,
        "channelId",
        Value::String(text_of(input, "channelId").unwrap_or("").to_string()),
    );
    set_field(&mut value, "sequence", Value::from(0));
    set_field(&mut value, "author", Value::Object(author_record));
    set_field(
        &mut value,
        "taskId",
        assignment.get("taskId").cloned().unwrap_or(Value::Null),
    );
    set_field(&mut value, "superseded", Value::Bool(superseded));
    set_field(&mut value, "message", Value::Object(msg));
    let mut out = Map::new();
    set_field(&mut out, "action", Value::String("push".to_string()));
    set_field(&mut out, "entryId", Value::String(entry_id));
    set_field(&mut out, "messageId", Value::String(new_message_id));
    set_field(&mut out, "value", Value::Object(value));
    Ok(Value::Object(out))
}

fn shown_routine_run(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_of(input, "authorKind");
    let author_id = text_of(input, "authorId").unwrap_or("");
    let shown = kind == Some("member") && author_id.starts_with("routine:") && !flag(input, "quietRequest");
    Ok(Value::Bool(shown))
}

fn capture_after_restart(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if flag(input, "hasActiveOwn") {
        out.insert("action".to_string(), Value::String("capture-all".to_string()));
        return Ok(Value::Object(out));
    }
    match text_of(input, "latestTurnId") {
        Some(turn_id) if !turn_id.is_empty() => {
            out.insert("action".to_string(), Value::String("capture-turn".to_string()));
            out.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        }
        _ => {
            out.insert("action".to_string(), Value::String("none".to_string()));
        }
    }
    Ok(Value::Object(out))
}

fn late_assignment_decision(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "archived") {
        return Ok(Value::Bool(false));
    }
    if text_of(input, "assignmentState") != Some("completed") {
        return Ok(Value::Bool(false));
    }
    let task_state = text_of(input, "taskState");
    let task_revision = input.get("taskRevision").and_then(Value::as_i64);
    let assignment_revision = input.get("assignmentRevision").and_then(Value::as_i64);
    Ok(Value::Bool(task_state == Some("completed") && task_revision == assignment_revision))
}

fn complete_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if !flag(input, "hasAssignment") || !flag(input, "assignmentActive") {
        out.insert("action".to_string(), Value::String("wake".to_string()));
        return Ok(Value::Object(out));
    }
    let pending_revision = input.get("pendingRevision").cloned().unwrap_or(Value::Null);
    if !pending_revision.is_null() {
        out.insert("action".to_string(), Value::String("pending-outcome".to_string()));
        return Ok(Value::Object(out));
    }
    let Some(task) = record_of(input, "task").cloned() else {
        out.insert("action".to_string(), Value::String("none".to_string()));
        return Ok(Value::Object(out));
    };
    let assignment = record_of(input, "assignment").cloned().ok_or_else(invalid)?;
    let status = text_of(input, "status").unwrap_or("");
    let result_after_failure = flag(input, "resultAfterFailure");
    let state = if status == "completed" || result_after_failure {
        "completed"
    } else if status == "interrupted" {
        "interrupted"
    } else {
        "failed"
    };
    let awaited: Vec<String> = assignment
        .get("awaitedTaskIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let dependencies: Vec<String> = task
        .get("dependencies")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let new_children = dependencies.iter().filter(|id| !awaited.contains(id)).count();
    let pending_children = flag(input, "pendingChildren");
    let delivery_error = input.get("deliveryError").and_then(Value::as_str).map(str::to_string);
    let task_revision = task.get("revision").and_then(Value::as_i64).unwrap_or(0);
    let assignment_revision = assignment.get("taskRevision").and_then(Value::as_i64).unwrap_or(0);
    let mut updated: Vec<Value> = Vec::new();
    if task_revision == assignment_revision && text_of(&task, "state") == Some("running") {
        let next_state = match state {
            "completed" => {
                if new_children > 0 {
                    if pending_children { "waiting" } else { "queued" }
                } else {
                    "completed"
                }
            }
            "interrupted" => "paused",
            _ => "failed",
        };
        let mut next_task = task.clone();
        set_field(&mut next_task, "state", Value::String(next_state.to_string()));
        let next_revision = if next_state == "queued" { task_revision + 1 } else { task_revision };
        set_field(&mut next_task, "revision", Value::from(next_revision));
        let error_value = match state {
            "failed" => match &delivery_error {
                Some(text) => Value::String(text.clone()),
                None => Value::String("The agent could not complete this task.".to_string()),
            },
            "interrupted" => Value::String(
                text_of(input, "interruptedError").unwrap_or("").to_string(),
            ),
            _ => match &delivery_error {
                Some(text) => Value::String(text.clone()),
                None => task.get("error").cloned().unwrap_or(Value::Null),
            },
        };
        set_field(&mut next_task, "error", error_value);
        updated.push(Value::Object(next_task));
        if next_state == "completed" && text_of(&task, "rootTaskId") == text_of(&task, "id") {
            let reply_ids: Vec<String> = input
                .get("replyTaskIds")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            let tasks = input.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
            for sibling in tasks {
                let Some(record) = sibling.as_object() else {
                    continue;
                };
                let sibling_id = text_of(record, "id").unwrap_or("");
                if text_of(record, "rootTaskId") == text_of(&task, "id")
                    && text_of(record, "state") == Some("failed")
                    && reply_ids.iter().any(|id| id == sibling_id)
                {
                    let mut cancelled = record.clone();
                    set_field(&mut cancelled, "state", Value::String("cancelled".to_string()));
                    set_field(&mut cancelled, "error", Value::Null);
                    let revision = record.get("revision").and_then(Value::as_i64).unwrap_or(0);
                    set_field(&mut cancelled, "revision", Value::from(revision + 1));
                    updated.push(Value::Object(cancelled));
                }
            }
        }
    }
    if let Some(released) = input.get("releasedParents").and_then(Value::as_array) {
        for parent in released {
            updated.push(parent.clone());
        }
    }
    out.insert("action".to_string(), Value::String("apply".to_string()));
    out.insert("state".to_string(), Value::String(state.to_string()));
    out.insert("updatedTasks".to_string(), Value::Array(updated));
    Ok(Value::Object(out))
}

fn capture_write_choice(input: &Map<String, Value>) -> Result<Value, String> {
    let count = input.get("messagesCount").and_then(Value::as_i64).unwrap_or(0);
    let choice = if count == 1 && flag(input, "onlyPresent") {
        "capture"
    } else {
        "update"
    };
    Ok(Value::String(choice.to_string()))
}

fn late_turn_reason(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let kind = if flag(input, "posted") {
        "posted"
    } else if flag(input, "hasLateParent") {
        "decidesNext"
    } else {
        "askPerson"
    };
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(out))
}

fn cancel_run_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let kind = if !flag(input, "selectedFound") {
        "unknownTask"
    } else if !flag(input, "rootFound") || input.get("cancelledCount").and_then(Value::as_i64).unwrap_or(0) == 0 {
        "runEnded"
    } else if !flag(input, "rootOwnerMatches") {
        "notOwner"
    } else if flag(input, "rootIsCallerRoot") {
        "ownRun"
    } else if flag(input, "dependentOutside") {
        "dependent"
    } else {
        "proceed"
    };
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(out))
}

fn running_task_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let kind = if !flag(input, "assignmentActive") || flag(input, "archived") {
        "assignmentInactive"
    } else if !flag(input, "taskFound")
        || input.get("taskRevision").and_then(Value::as_i64) != input.get("assignmentRevision").and_then(Value::as_i64)
        || text_of(input, "taskState") != Some("running")
    {
        "taskChanged"
    } else {
        "ok"
    };
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(out))
}

fn result_task_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let kind = if !flag(input, "assignmentCompleted") || flag(input, "archived") {
        "assignmentInactive"
    } else if !flag(input, "taskFound")
        || input.get("taskRevision").and_then(Value::as_i64) != input.get("assignmentRevision").and_then(Value::as_i64)
        || text_of(input, "taskState") != Some("completed")
    {
        "taskChanged"
    } else {
        "ok"
    };
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(out))
}

fn requested_by_local(input: &Map<String, Value>) -> Result<Value, String> {
    let local = flag(input, "personPresent") && !flag(input, "isRemotePerson");
    Ok(Value::Bool(local))
}

fn local_request_holds(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "personPresent") || flag(input, "isRemotePerson") {
        return Ok(Value::Bool(false));
    }
    if !flag(input, "rootFound") {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(flag(input, "requestFound") && flag(input, "holdsToken")))
}

fn result_id_choice(input: &Map<String, Value>) -> Result<Value, String> {
    let use_late = flag(input, "assignmentCompleted")
        && flag(input, "earlierExists")
        && flag(input, "earlierTurnDiffers");
    Ok(Value::String(if use_late { "late" } else { "channel" }.to_string()))
}

fn unanswered_reason(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let kind = if !flag(input, "found") {
        "none"
    } else if flag(input, "settled") {
        "settled"
    } else if flag(input, "isReply") {
        "replyPending"
    } else {
        "resultPending"
    };
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert(
        "answerKind".to_string(),
        Value::String(if flag(input, "isReply") { "answer" } else { "result" }.to_string()),
    );
    Ok(Value::Object(out))
}

fn forget_memory_parse(input: &Map<String, Value>) -> Result<Value, String> {
    let given_id = text_of(input, "givenId").unwrap_or("");
    let mut memory_id = given_id.to_string();
    let mut rest = given_id;
    if let Some(after_bracket) = given_id.strip_prefix('[')
        && let Some(close) = after_bracket.find(']') {
            let candidate = &after_bracket[..close];
            if !candidate.is_empty() && !candidate.chars().any(|c| c.is_whitespace()) {
                memory_id = candidate.to_string();
                rest = after_bracket[close + 1..].trim_start();
            }
        }
    let text = match text_of(input, "textRaw") {
        Some(raw) => raw.to_string(),
        None => {
            let mut stripped_text = given_id;
            if let Some(after_bracket) = given_id.strip_prefix('[')
                && let Some(close) = after_bracket.find(']') {
                    let candidate = &after_bracket[..close];
                    if !candidate.is_empty() && !candidate.chars().any(|c| c.is_whitespace()) {
                        stripped_text = after_bracket[close + 1..].trim_start();
                    }
                }
            let _ = rest;
            stripped_text.to_string()
        }
    };
    let mut out = Map::new();
    out.insert("memoryId".to_string(), Value::String(memory_id));
    out.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(out))
}

fn remember_validation(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let text = text_of(input, "text");
    let action = match text {
        None => "failMissing",
        Some(value) if value.trim().is_empty() => "failMissing",
        Some(value) => {
            let length = value.chars().count() as i64;
            let limit = input.get("limit").and_then(Value::as_i64).unwrap_or(0);
            if length > limit {
                out.insert("textLength".to_string(), Value::from(length));
                "failTooLong"
            } else {
                "ok"
            }
        }
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(out))
}

fn handoff_args_valid(input: &Map<String, Value>) -> Result<Value, String> {
    let valid = flag(input, "recipientIsString")
        && flag(input, "taskIsString")
        && flag(input, "taskTrimmed")
        && !flag(input, "taskTooLong")
        && flag(input, "expectedIsString")
        && flag(input, "expectedTrimmed")
        && !flag(input, "expectedTooLong")
        && flag(input, "sourcesIsArray")
        && flag(input, "sourcesNonEmpty")
        && flag(input, "sourcesAllStrings");
    let mut out = Map::new();
    out.insert("valid".to_string(), Value::Bool(valid));
    Ok(Value::Object(out))
}

fn history_page(input: &Map<String, Value>) -> Result<Value, String> {
    let reset = input.get("reset").and_then(Value::as_i64).unwrap_or(0);
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut kept_ids: Vec<Value> = Vec::new();
    let mut shown_count = 0usize;
    for message in &messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        let sequence = record.get("sequence").and_then(Value::as_i64).unwrap_or(0);
        if sequence > reset {
            shown_count += 1;
            if !flag(record, "isThinking")
                && let Some(id) = record.get("id").and_then(Value::as_str) {
                    kept_ids.push(Value::String(id.to_string()));
                }
        }
    }
    let mut out = Map::new();
    out.insert("keptIds".to_string(), Value::Array(kept_ids));
    out.insert(
        "olderCursorKept".to_string(),
        Value::Bool(shown_count >= messages.len()),
    );
    Ok(Value::Object(out))
}

fn handoff_gate(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let kind = if flag(input, "duplicateAnswer") {
        "duplicate"
    } else if flag(input, "limitReached") {
        "limit"
    } else if input.get("resourcesCount").and_then(Value::as_i64).unwrap_or(0) > 64 {
        "resourcesTooMany"
    } else if flag(input, "resourceKindInvalid") {
        "resourceKind"
    } else if flag(input, "resourceTooLong") {
        "resourceTooLong"
    } else if flag(input, "dependenciesInvalid") {
        "dependencies"
    } else {
        "ok"
    };
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(out))
}

fn handoff_next(input: &Map<String, Value>) -> Result<Value, String> {
    let task = input
        .get("task")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?
        .clone();
    let root = input
        .get("root")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?
        .clone();
    let resources = input.get("resources").cloned().unwrap_or(Value::Array(Vec::new()));
    let dependencies = input
        .get("dependencies")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let is_transfer = flag(input, "isTransfer");
    let mut next = if is_transfer {
        let mut record = task.clone();
        record.insert(
            "ownerAgentId".to_string(),
            Value::String(text_of(input, "recipientAgentId").unwrap_or("").to_string()),
        );
        record.insert(
            "instruction".to_string(),
            Value::String(text_of(input, "taskText").unwrap_or("").to_string()),
        );
        record.insert(
            "expectedResult".to_string(),
            Value::String(text_of(input, "expectedResult").unwrap_or("").to_string()),
        );
        record.insert(
            "sourceMessageIds".to_string(),
            input.get("sourceMessageIds").cloned().unwrap_or(Value::Array(Vec::new())),
        );
        record.insert("resources".to_string(), resources.clone());
        let mut merged: Vec<Value> = task
            .get("dependencies")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for dependency in &dependencies {
            if !merged.iter().any(|seen| seen == dependency) {
                merged.push(dependency.clone());
            }
        }
        record.insert("dependencies".to_string(), Value::Array(merged));
        record.insert("state".to_string(), Value::String("queued".to_string()));
        let revision = task.get("revision").and_then(Value::as_i64).unwrap_or(0);
        record.insert("revision".to_string(), Value::from(revision + 1));
        record
    } else {
        let mut record = input
            .get("newTask")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?
            .clone();
        record.insert(
            "parentTaskId".to_string(),
            Value::String(text_of(&task, "id").unwrap_or("").to_string()),
        );
        record.insert(
            "rootTaskId".to_string(),
            root.get("id").cloned().unwrap_or(Value::Null),
        );
        record.insert(
            "expectedResult".to_string(),
            Value::String(text_of(input, "expectedResult").unwrap_or("").to_string()),
        );
        record.insert(
            "sourceMessageIds".to_string(),
            input.get("sourceMessageIds").cloned().unwrap_or(Value::Array(Vec::new())),
        );
        record.insert("resources".to_string(), resources.clone());
        record.insert("dependencies".to_string(), Value::Array(dependencies.clone()));
        record
    };
    let root_count = root.get("assignmentCount").and_then(Value::as_i64).unwrap_or(0) + 1;
    let mut parent_update = task.clone();
    if !is_transfer {
        let mut deps = task
            .get("dependencies")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        deps.push(next.get("id").cloned().unwrap_or(Value::Null));
        parent_update.insert("dependencies".to_string(), Value::Array(deps));
    }
    let root_is_task = text_of(&root, "id") == text_of(&task, "id");
    let mut root_update = if root_is_task {
        parent_update.clone()
    } else {
        root.clone()
    };
    root_update.insert("assignmentCount".to_string(), Value::from(root_count));
    if text_of(&next, "id") == text_of(&root, "id") {
        next.insert("assignmentCount".to_string(), Value::from(root_count));
    }
    let next_id = next.get("id").cloned().unwrap_or(Value::Null);
    let root_id = root.get("id").cloned().unwrap_or(Value::Null);
    let task_id = task.get("id").cloned().unwrap_or(Value::Null);
    let changes: Vec<Value> = if next_id == root_id {
        let mut only = next.clone();
        only.insert("assignmentCount".to_string(), Value::from(root_count));
        vec![Value::Object(only)]
    } else if root_id == task_id || is_transfer {
        vec![Value::Object(root_update.clone()), Value::Object(next.clone())]
    } else {
        vec![
            Value::Object(root_update.clone()),
            Value::Object(parent_update.clone()),
            Value::Object(next.clone()),
        ]
    };
    let mut out = Map::new();
    out.insert("next".to_string(), Value::Object(next));
    out.insert("parentUpdate".to_string(), Value::Object(parent_update));
    out.insert("rootUpdate".to_string(), Value::Object(root_update));
    out.insert("changes".to_string(), Value::Array(changes));
    Ok(Value::Object(out))
}

fn tool_route(input: &Map<String, Value>) -> Result<Value, String> {
    let tool = text_of(input, "tool").unwrap_or("");
    let is_history_or_result = tool == "channel_history" || tool == "channel_result";
    let mut out = Map::new();
    out.insert(
        "lateCheck".to_string(),
        Value::Bool(!is_history_or_result && flag(input, "providerTurnHas")),
    );
    out.insert(
        "useResultTask".to_string(),
        Value::Bool(is_history_or_result),
    );
    let branch = if !flag(input, "argsRecord") {
        "failArgs"
    } else if tool == "channel_cancel" {
        "cancel"
    } else if flag(input, "isManage") {
        "manage"
    } else if tool == "channel_history" {
        "history"
    } else if tool == "channel_result" {
        "result"
    } else {
        "normal"
    };
    out.insert("branch".to_string(), Value::String(branch.to_string()));
    Ok(Value::Object(out))
}

fn history_offset(input: &Map<String, Value>) -> Result<Value, String> {
    let offset = input.get("offset").and_then(Value::as_i64);
    let safe = input.get("isSafeInteger").and_then(Value::as_bool) == Some(true);
    match offset {
        Some(value) if safe && value >= 0 => Ok(Value::from(value)),
        _ => Ok(Value::from(0)),
    }
}

fn reply_to_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let set_reply = flag(input, "firstSourcePresent") && !flag(input, "rootRepliedToSource");
    Ok(Value::Bool(set_reply))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "channelRequestedByAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(requested_by_local(input)?)
        }
        "channelLocalHoldsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(local_request_holds(input)?)
        }
        "channelResultTaskAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(result_task_decision(input)?)
        }
        "channelRunningTaskAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(running_task_decision(input)?)
        }
"channelToolRouteAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(tool_route(input)?)
        }
"channelReplyToAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(reply_to_decision(input)?)
        }
        "channelHandoffGateAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(handoff_gate(input)?)
        }
        "channelHandoffNextAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(handoff_next(input)?)
        }
        "channelCancelRunAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(cancel_run_decision(input)?)
        }
"channelHistoryOffsetAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(history_offset(input)?)
        }
        "channelHistoryPageAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(history_page(input)?)
        }
        "channelResultIdChoiceAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(result_id_choice(input)?)
        }
        "channelUnansweredReasonAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(unanswered_reason(input)?)
        }
        "channelForgetParseAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(forget_memory_parse(input)?)
        }
        "channelRememberValidationAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(remember_validation(input)?)
        }
        "channelHandoffArgsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(handoff_args_valid(input)?)
        }
        "channelLateTurnReasonAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(late_turn_reason(input)?)
        }
        "channelCaptureWriteAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(capture_write_choice(input)?)
        }
        "channelCompleteAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(complete_decision(input)?)
        }
        "channelLateAssignmentAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(late_assignment_decision(input)?)
        }
        "channelCaptureAfterRestartAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(capture_after_restart(input)?)
        }
        "channelShownRoutineRunAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(shown_routine_run(input)?)
        }
        "channelCaptureMessageAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(capture_decision(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_capture_message_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_capture_message_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
