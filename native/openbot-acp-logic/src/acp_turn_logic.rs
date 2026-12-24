use serde_json::{Map, Value, json};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn text_field<'a>(record: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    text_of(record, key).ok_or_else(invalid)
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn number_of(record: &Map<String, Value>, key: &str) -> Option<f64> {
    record.get(key).and_then(Value::as_f64)
}

fn string_array(record: &Map<String, Value>, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn array_of<'a>(record: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn object_field<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    record.get(key).and_then(Value::as_object)
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number
            .as_f64()
            .is_some_and(|value| value != 0.0 && !value.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn regex_field(value: Option<&Value>) -> Value {
    if !truthy(value) {
        return Value::Null;
    }
    let mut out = Map::new();
    if let Some(record) = value.and_then(Value::as_object) {
        if let Some(source) = record.get("source") {
            out.insert("source".to_string(), source.clone());
        }
        if let Some(flags) = record.get("flags") {
            out.insert("flags".to_string(), flags.clone());
        }
    }
    Value::Object(out)
}

fn op_flavor_env(input: &Map<String, Value>) -> Result<Value, String> {
    let flavor = object_field(input, "flavor").cloned().unwrap_or_default();
    let harness = object_field(&flavor, "sdkHarness")
        .cloned()
        .unwrap_or_default();
    let resumes = flavor.get("resumesAnswerAfterThought");
    let resumes_report = resumes
        .and_then(Value::as_object)
        .and_then(|record| record.get("report"));
    let text_tool_call = object_field(&harness, "textToolCall")
        .cloned()
        .unwrap_or_default();
    let starts = text_tool_call
        .get("starts")
        .and_then(Value::as_array)
        .cloned()
        .map(Value::Array)
        .unwrap_or(Value::Array(Vec::new()));
    Ok(json!({
        "leadingTaggedThoughts": flag(&flavor, "leadingTaggedThoughts"),
        "messagePerId": flag(&flavor, "messagePerId"),
        "resendsAnswer": flag(&flavor, "resendsAnswer"),
        "streamAnswer": flag(&flavor, "streamAnswerBeforePromptReturns"),
        "hasAttemptRetry": truthy(flavor.get("attemptRetry")),
        "resumesAfterThought": resumes.is_some(),
        "thoughtsInsideAnswer": truthy(flavor.get("thoughtsInsideAnswer")),
        "hasMediaTools": truthy(flavor.get("mediaTools")),
        "backgroundJobTurns": flag(&flavor, "backgroundJobTurns"),
        "unsentBackgroundTurns": flag(&flavor, "unsentBackgroundTurns"),
        "planTool": flavor.get("planTool").filter(|value| !value.is_null()).cloned().unwrap_or(Value::Null),
        "approvedEditSweep": regex_field(flavor.get("approvedEditSweep")),
        "noiseChunk": regex_field(flavor.get("noiseChunk")),
        "signInLostChunk": regex_field(flavor.get("signInLostChunk")),
        "planUsedUpChunk": regex_field(flavor.get("planUsedUpChunk")),
        "connectionLostChunk": regex_field(flavor.get("connectionLostChunk")),
        "emptyReplyChunk": regex_field(flavor.get("emptyReplyChunk")),
        "resumesReport": regex_field(resumes_report),
        "answerIsFailure": regex_field(harness.get("answerIsFailure")),
        "emptyOutputFailure": regex_field(harness.get("emptyOutputFailure")),
        "textToolCallWhole": regex_field(text_tool_call.get("whole")),
        "textToolCallStarts": starts,
        "failureReport": regex_field(flavor.get("failureReport")),
        "selfWakeTools": regex_field(flavor.get("selfWakeTools")),
        "wakesAfterPromptEnds": flag(&flavor, "wakesAfterPromptEnds"),
        "interruptToolsOnStop": flag(&flavor, "interruptToolsOnStop")
    }))
}

fn op_session_route(input: &Map<String, Value>) -> Result<Value, String> {
    let update = object_field(input, "update").cloned().unwrap_or_default();
    let kind = text_of(&update, "sessionUpdate").unwrap_or("");
    let private_session = text_of(input, "privateSessionId")
        .is_some_and(|id| text_of(input, "sessionId") == Some(id));
    let chunk_text = if kind == "agent_message_chunk"
        && update
            .get("content")
            .and_then(Value::as_object)
            .and_then(|content| text_of(content, "type"))
            == Some("text")
    {
        update
            .get("content")
            .and_then(Value::as_object)
            .and_then(|content| text_of(content, "text"))
            .map(str::to_string)
    } else {
        None
    };
    let mut out = Map::new();
    let defaults = |out: &mut Map<String, Value>| {
        for key in [
            "markConfirmed",
            "resetActivity",
            "modelRetryPath",
            "endOwnReply",
            "compactContext",
            "setCost",
            "emitUsage",
        ] {
            out.insert(key.to_string(), Value::Bool(false));
        }
    };
    if private_session {
        out.insert(
            "code".to_string(),
            Value::String(
                if chunk_text.is_some() {
                    "privatePush"
                } else {
                    "private"
                }
                .to_string(),
            ),
        );
        defaults(&mut out);
        out.insert(
            "privateChunkText".to_string(),
            chunk_text.map_or(Value::Null, Value::String),
        );
    } else if flag(input, "hasReplay") {
        out.insert("code".to_string(), Value::String("replay".to_string()));
        defaults(&mut out);
        out.insert("privateChunkText".to_string(), Value::Null);
    } else if flag(input, "hasBackground") {
        out.insert("code".to_string(), Value::String("background".to_string()));
        defaults(&mut out);
        out.insert("privateChunkText".to_string(), Value::Null);
    } else if !flag(input, "hasThread") {
        out.insert("code".to_string(), Value::String("noThread".to_string()));
        defaults(&mut out);
        out.insert("privateChunkText".to_string(), Value::Null);
    } else {
        let active = flag(input, "activePresent");
        let mark_confirmed = active && flag(input, "confirmsPrompt");
        let reset_activity = active && !flag(input, "modelRetryTruthy");
        let model_retry_path = active && flag(input, "modelRetryTruthy");
        let mut code = "proceed";
        let mut end_own_reply = false;
        let mut compact_context = false;
        let mut set_cost = false;
        let mut emit_usage = false;
        if kind == "config_option_update" {
            code = "configUpdate";
        } else if kind == "usage_update" {
            code = "usageUpdate";
            end_own_reply = flag(input, "awaitingCommands") && flag(input, "ownReplyOpen");
            let used_now = number_of(&update, "used");
            let context_used = number_of(input, "contextUsed");
            let ratio = number_of(input, "compactionRatio").unwrap_or(0.0);
            if let (Some(used_now), Some(context_used)) = (used_now, context_used) {
                compact_context = used_now < context_used * ratio;
            }
            let cost = update.get("cost").and_then(Value::as_object);
            let currency = cost.and_then(|cost| text_of(cost, "currency"));
            let amount = cost.and_then(|cost| number_of(cost, "amount"));
            if active
                && currency == Some("USD")
                && amount.is_some_and(|amount| amount.is_finite() && amount >= 0.0)
            {
                set_cost = true;
            }
            let size = number_of(&update, "size");
            if used_now.is_some_and(|used| used >= 0.0) && size.is_some_and(|size| size > 0.0) {
                emit_usage = true;
            }
        } else if kind == "compaction_update" {
            code = if text_of(&update, "status") == Some("completed") {
                "compactionCompleted"
            } else {
                "compactionOther"
            };
        } else if text_of(input, "finishedCompactionId").is_some() {
            code = "finishedCompaction";
        }
        out.insert("code".to_string(), Value::String(code.to_string()));
        out.insert("markConfirmed".to_string(), Value::Bool(mark_confirmed));
        out.insert("resetActivity".to_string(), Value::Bool(reset_activity));
        out.insert("modelRetryPath".to_string(), Value::Bool(model_retry_path));
        out.insert("endOwnReply".to_string(), Value::Bool(end_own_reply));
        out.insert("compactContext".to_string(), Value::Bool(compact_context));
        out.insert("setCost".to_string(), Value::Bool(set_cost));
        out.insert("emitUsage".to_string(), Value::Bool(emit_usage));
        out.insert(
            "privateChunkText".to_string(),
            chunk_text.map_or(Value::Null, Value::String),
        );
    }
    Ok(Value::Object(out))
}

fn op_ext_notification_action(input: &Map<String, Value>) -> Result<Value, String> {
    let code = if flag(input, "compactionPresent") {
        "compaction"
    } else if flag(input, "retryPresent") {
        if flag(input, "threadPresent")
            && flag(input, "turnPresent")
            && !flag(input, "turnCompleting")
            && !flag(input, "turnStopped")
        {
            "retry"
        } else {
            "retryNoop"
        }
    } else if flag(input, "failurePresent") {
        if flag(input, "closedRecently") || flag(input, "closingDiagnostic") {
            "failureWarn"
        } else if flag(input, "failureThreadPresent") {
            "failureReport"
        } else {
            "failureUnclaimed"
        }
    } else if flag(input, "childMethodMatches") && flag(input, "hasChildUpdates") {
        "childUpdate"
    } else {
        "ignore"
    };
    Ok(Value::String(code.to_string()))
}

fn previous_text(previous: &Map<String, Value>) -> String {
    text_of(previous, "text").unwrap_or("").to_string()
}

fn previous_content_text(previous: &Map<String, Value>) -> String {
    if let Some(parts) = previous.get("content").and_then(Value::as_array) {
        for part in parts {
            if let Some(record) = part.as_object()
                && text_of(record, "type") == Some("text")
            {
                return text_of(record, "text").unwrap_or("").to_string();
            }
        }
    }
    String::new()
}

fn history_action(
    action: &str,
    flush_first: bool,
    item: Option<Value>,
    user_id: Option<Option<String>>,
    agent_id: Option<Option<String>>,
    flush_item_id: Option<String>,
) -> Value {
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert("flushFirst".to_string(), Value::Bool(flush_first));
    if let Some(item) = item {
        out.insert("item".to_string(), item);
    }
    if let Some(user_id) = user_id {
        out.insert(
            "setUserItemId".to_string(),
            user_id.map_or(Value::Null, Value::String),
        );
    }
    if let Some(agent_id) = agent_id {
        out.insert(
            "setAgentItemId".to_string(),
            agent_id.map_or(Value::Null, Value::String),
        );
    }
    if let Some(flush_item_id) = flush_item_id {
        out.insert("flushItemId".to_string(), Value::String(flush_item_id));
    }
    Value::Object(out)
}

fn history_update_plan(input: &Value) -> Result<Value, String> {
    let update = input
        .get("update")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let session_update = text_of(update, "sessionUpdate").unwrap_or("");
    let content = update.get("content").and_then(Value::as_object);
    let content_type = content.and_then(|record| text_of(record, "type"));
    let has_text_content = content_type == Some("text");
    let effective_text = input.get("effectiveText").and_then(Value::as_str);
    let turn_id = input.get("currentTurnId").and_then(Value::as_str);
    let queue_limit = input
        .get("queueLimit")
        .and_then(Value::as_i64)
        .unwrap_or(256);
    let items_size = input.get("itemsSize").and_then(Value::as_i64).unwrap_or(0);
    let stopped = input
        .get("stopped")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || input.get("error").and_then(Value::as_bool).unwrap_or(false);
    if session_update == "user_message_chunk"
        && has_text_content
        && input
            .get("hasTurnContextBlock")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        && effective_text.is_none_or(|text| text.is_empty())
    {
        return Ok(history_action("ignore", false, None, None, None, None));
    }
    if (session_update == "agent_message_chunk" || session_update == "user_message_chunk")
        && has_text_content
        && effective_text.is_some_and(|text| !text.is_empty())
    {
        let Some(turn_id) = turn_id else {
            return Ok(history_action("ignore", false, None, None, None, None));
        };
        let is_user = session_update == "user_message_chunk";
        let message_id = update
            .get("messageId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let previous_id = if is_user {
            input.get("currentUserItemId").and_then(Value::as_str)
        } else {
            input.get("currentAgentItemId").and_then(Value::as_str)
        };
        let id = message_id
            .map(str::to_string)
            .or_else(|| previous_id.map(str::to_string))
            .unwrap_or_else(|| format!("{turn_id}:{session_update}"));
        let previous = input.get("chunkPrevious").and_then(Value::as_object);
        let flush_first = previous.is_none();
        if stopped {
            return Ok(history_action(
                "ignore",
                flush_first,
                None,
                None,
                None,
                None,
            ));
        }
        if previous.is_none() && items_size >= queue_limit {
            return Ok(history_action("abort", flush_first, None, None, None, None));
        }
        let text = effective_text.unwrap_or("");
        let mut item = previous.cloned().unwrap_or_default();
        item.insert("id".to_string(), Value::String(id.clone()));
        item.insert(
            "type".to_string(),
            Value::String(
                if is_user {
                    "userMessage"
                } else {
                    "agentMessage"
                }
                .to_string(),
            ),
        );
        if !is_user {
            item.insert(
                "phase".to_string(),
                Value::String("final_answer".to_string()),
            );
        }
        if is_user {
            let prior = previous.map_or_else(String::new, previous_content_text);
            let mut part = Map::new();
            part.insert("type".to_string(), Value::String("text".to_string()));
            part.insert("text".to_string(), Value::String(format!("{prior}{text}")));
            item.insert(
                "content".to_string(),
                Value::Array(vec![Value::Object(part)]),
            );
        }
        let prior_text = previous.map_or_else(String::new, previous_text);
        item.insert(
            "text".to_string(),
            Value::String(format!("{prior_text}{text}")),
        );
        let set_user = is_user.then(|| Some(id.clone()));
        let set_agent = (!is_user).then(|| Some(id.clone()));
        return Ok(history_action(
            "set",
            flush_first,
            Some(Value::Object(item)),
            set_user,
            set_agent,
            None,
        ));
    }
    if session_update == "agent_thought_chunk"
        && has_text_content
        && effective_text.is_some_and(|text| !text.is_empty())
    {
        let Some(turn_id) = turn_id else {
            return Ok(history_action("ignore", false, None, None, None, None));
        };
        let previous = input.get("thoughtPrevious").and_then(Value::as_object);
        let text = effective_text.unwrap_or("");
        let mut item = previous.cloned().unwrap_or_default();
        item.insert(
            "id".to_string(),
            Value::String(format!("{turn_id}:thought")),
        );
        item.insert(
            "type".to_string(),
            Value::String("agentMessage".to_string()),
        );
        item.insert("phase".to_string(), Value::String("commentary".to_string()));
        let prior_text = previous.map_or_else(String::new, previous_text);
        item.insert(
            "text".to_string(),
            Value::String(format!("{prior_text}{text}")),
        );
        return Ok(history_action(
            "set",
            false,
            Some(Value::Object(item)),
            None,
            Some(None),
            None,
        ));
    }
    if session_update == "tool_call" || session_update == "tool_call_update" {
        if turn_id.is_none() {
            return Ok(history_action("ignore", false, None, None, None, None));
        }
        let Some(tool_call_id) = update.get("toolCallId").and_then(Value::as_str) else {
            return Ok(history_action("ignore", false, None, None, None, None));
        };
        let previous = input.get("toolPrevious").and_then(Value::as_object);
        let flush_first = previous.is_none();
        if stopped {
            return Ok(history_action(
                "ignore",
                flush_first,
                None,
                None,
                None,
                None,
            ));
        }
        if previous.is_none() && items_size >= queue_limit {
            return Ok(history_action("abort", flush_first, None, None, None, None));
        }
        let mut item = previous.cloned().unwrap_or_default();
        item.insert("id".to_string(), Value::String(tool_call_id.to_string()));
        item.insert("type".to_string(), Value::String("toolCall".to_string()));
        let name = update
            .get("name")
            .and_then(Value::as_str)
            .or_else(|| update.get("title").and_then(Value::as_str))
            .map(str::to_string)
            .or_else(|| {
                previous
                    .and_then(|record| text_of(record, "name"))
                    .map(str::to_string)
            });
        if let Some(name) = name {
            item.insert("name".to_string(), Value::String(name));
        }
        let tool_kind = update
            .get("kind")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                previous
                    .and_then(|record| text_of(record, "toolKind"))
                    .map(str::to_string)
            });
        if let Some(kind) = tool_kind {
            item.insert("toolKind".to_string(), Value::String(kind));
        }
        let status = update
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                previous
                    .and_then(|record| text_of(record, "status"))
                    .map(str::to_string)
            });
        if let Some(status) = &status {
            item.insert("status".to_string(), Value::String(status.clone()));
        }
        if let Some(value) = update.get("rawInput") {
            item.insert("arguments".to_string(), value.clone());
        }
        if let Some(value) = update.get("rawOutput") {
            item.insert("result".to_string(), value.clone());
        }
        let flush_item = match status.as_deref() {
            Some("completed" | "failed") => Some(tool_call_id.to_string()),
            _ => None,
        };
        return Ok(history_action(
            "set",
            flush_first,
            Some(Value::Object(item)),
            None,
            Some(None),
            flush_item,
        ));
    }
    Ok(history_action("ignore", false, None, None, None, None))
}

fn op_history_replay_boundary(input: &Map<String, Value>) -> Result<Value, String> {
    let update = object_field(input, "update").cloned().unwrap_or_default();
    let kind = text_of(&update, "sessionUpdate").unwrap_or("");
    let session_id = text_of(input, "sessionId").unwrap_or("");
    let message_id = text_of(input, "messageId");
    let current_turn_id = text_of(input, "currentTurnId");
    let current_user_message_id = text_of(input, "currentUserMessageId");
    let turn_has_output = flag(input, "turnHasOutput");
    let turn_sequence = number_of(input, "turnSequence").unwrap_or(0.0);
    let is_user_chunk = kind == "user_message_chunk";
    let starts_turn = is_user_chunk
        && (current_turn_id.is_none()
            || (message_id.is_some()
                && current_user_message_id.is_some()
                && message_id != current_user_message_id)
            || turn_has_output);
    let next = turn_sequence + 1.0;
    let generated_turn = format!("{session_id}:history:{:012}", next as u64);
    let (action, new_sequence, new_turn_id, new_user_message_id) = if starts_turn {
        (
            "startsTurn",
            next,
            Some(generated_turn.clone()),
            message_id.map(str::to_string),
        )
    } else if current_turn_id.is_none() {
        (
            "newTurn",
            next,
            Some(generated_turn.clone()),
            if is_user_chunk {
                message_id.map(str::to_string)
            } else {
                None
            },
        )
    } else if is_user_chunk && current_user_message_id.is_none() {
        (
            "assignUser",
            turn_sequence,
            current_turn_id.map(str::to_string),
            message_id.map(str::to_string),
        )
    } else {
        (
            "none",
            turn_sequence,
            current_turn_id.map(str::to_string),
            current_user_message_id.map(str::to_string),
        )
    };
    let is_output = kind == "agent_message_chunk"
        || kind == "agent_thought_chunk"
        || kind == "tool_call"
        || kind == "tool_call_update";
    Ok(json!({
        "action": action,
        "startsTurn": starts_turn,
        "isUser": is_user_chunk,
        "messageId": message_id,
        "turnSequence": new_sequence,
        "currentTurnId": new_turn_id,
        "currentUserMessageId": new_user_message_id,
        "turnHasOutput": turn_has_output || is_output
    }))
}

fn op_history_replay_update(input: &Map<String, Value>) -> Result<Value, String> {
    let update = object_field(input, "update").cloned().unwrap_or_default();
    let current_turn_id = text_of(input, "currentTurnId");
    let session_update = text_of(&update, "sessionUpdate").unwrap_or("");
    let message_id = update
        .get("messageId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let raw_text = if (session_update == "agent_message_chunk"
        || session_update == "user_message_chunk"
        || session_update == "agent_thought_chunk")
        && update
            .get("content")
            .and_then(Value::as_object)
            .and_then(|content| text_of(content, "type"))
            == Some("text")
    {
        update
            .get("content")
            .and_then(Value::as_object)
            .and_then(|content| text_of(content, "text"))
    } else {
        None
    };
    let has_turn_context = flag(input, "hasTurnContextBlock");
    let effective_text = if has_turn_context && raw_text.is_some() {
        text_of(input, "effectiveText")
    } else {
        raw_text
    };
    let turn_id = current_turn_id;
    let chunk_id = if turn_id.is_none() {
        None
    } else {
        message_id
            .map(str::to_string)
            .or_else(|| {
                if session_update == "user_message_chunk" {
                    text_of(input, "currentUserItemId")
                } else {
                    text_of(input, "currentAgentItemId")
                }
                .map(str::to_string)
            })
            .or_else(|| turn_id.map(|turn_id| format!("{turn_id}:{session_update}")))
    };
    let tool_call_id = if session_update == "tool_call" || session_update == "tool_call_update" {
        update.get("toolCallId").and_then(Value::as_str)
    } else {
        None
    };
    let lookup = |id: &str| -> Option<Value> {
        input
            .get("items")
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find_map(|entry| {
                    let pair = entry.as_array()?;
                    if pair.len() == 2 && pair[0].as_str() == Some(id) {
                        Some(pair[1].clone())
                    } else {
                        None
                    }
                })
            })
    };
    let chunk_previous = chunk_id.as_deref().and_then(lookup);
    let thought_previous = turn_id
        .map(|turn_id| format!("{turn_id}:thought"))
        .as_deref()
        .and_then(lookup);
    let tool_previous = tool_call_id.and_then(lookup);
    let items_size = input
        .get("items")
        .and_then(Value::as_array)
        .map_or(0, |items| items.len() as i64);
    let plan_input = json!({
        "update": update,
        "hasTurnContextBlock": has_turn_context,
        "effectiveText": effective_text,
        "currentTurnId": turn_id,
        "currentUserItemId": text_of(input, "currentUserItemId"),
        "currentAgentItemId": text_of(input, "currentAgentItemId"),
        "chunkPrevious": chunk_previous,
        "thoughtPrevious": thought_previous,
        "toolPrevious": tool_previous,
        "itemsSize": items_size,
        "stopped": flag(input, "stopped"),
        "error": flag(input, "error"),
        "queueLimit": number_of(input, "queueLimit").unwrap_or(256.0) as i64
    });
    history_update_plan(&plan_input)
}

fn acp_logic(op: &str, payload: Value) -> Result<Value, String> {
    let mut request = payload.as_object().cloned().unwrap_or_default();
    request.insert("op".to_string(), Value::String(format!("acpLogic.{op}")));
    let result = crate::acp_logic::run(Value::Object(request))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn names_bridge_tool(title: &str, namespace: &str, tool: &str) -> bool {
    title == format!("{namespace}__{tool}")
        || title == format!("Run mcp_{namespace}_{tool}")
        || title == format!("mcp__{namespace}__{tool}")
        || title == format!("mcp_{namespace}.{tool}")
}

fn tool_namespace_tools(namespace: &Value) -> Vec<String> {
    namespace
        .get("tools")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .or_else(|| item.get("name").and_then(Value::as_str).map(str::to_string))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn calls_bridge_decision(
    kind: &str,
    input_names_server: bool,
    has_server_name: bool,
    has_command_line: bool,
    server_name: &str,
    tool_name: &str,
    title: &str,
    dynamic_tools: &[Value],
) -> bool {
    if kind == "file-change" || has_command_line {
        return false;
    }
    if input_names_server && has_server_name {
        return dynamic_tools.iter().any(|namespace| {
            namespace.as_object().is_some_and(|entry| {
                text_of(entry, "name").unwrap_or("") == server_name
                    && tool_namespace_tools(namespace)
                        .iter()
                        .any(|tool| tool == tool_name)
            })
        });
    }
    if kind != "permissions" {
        return false;
    }
    let trimmed = title.trim().trim_end_matches('?');
    dynamic_tools.iter().any(|namespace| {
        namespace.as_object().is_some_and(|entry| {
            let namespace_name = text_of(entry, "name").unwrap_or("");
            tool_namespace_tools(namespace)
                .iter()
                .any(|tool| names_bridge_tool(trimmed, namespace_name, tool))
        })
    })
}

fn runs_titled_decision(title: &str, restore_has_unbridged: bool, dynamic_tools: &[Value]) -> bool {
    if title.is_empty() || restore_has_unbridged {
        return false;
    }
    let name = title.split(": ").next().unwrap_or("");
    if name == "Shell" {
        return true;
    }
    dynamic_tools.iter().any(|namespace| {
        tool_namespace_tools(namespace)
            .iter()
            .any(|tool| tool == name)
    })
}

fn op_permission_open_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let params = object_field(input, "params").ok_or_else(invalid)?;
    let raw_tool_call = object_field(params, "toolCall")
        .cloned()
        .unwrap_or_default();
    let fallback_kind = text_of(input, "fallbackKind");
    let tool_kind = text_of(&raw_tool_call, "kind")
        .or(fallback_kind)
        .map(str::to_string);
    let mut tool_call = raw_tool_call.clone();
    let locations = raw_tool_call
        .get("locations")
        .filter(|value| !value.is_null())
        .cloned()
        .or_else(|| {
            input
                .get("fallbackLocations")
                .filter(|value| !value.is_null())
                .cloned()
        })
        .unwrap_or(Value::Null);
    tool_call.insert("locations".to_string(), locations);
    let raw_input = raw_tool_call
        .get("rawInput")
        .filter(|value| !value.is_null())
        .cloned()
        .or_else(|| {
            input
                .get("fallbackArguments")
                .filter(|value| !value.is_null())
                .cloned()
        })
        .unwrap_or(Value::Null);
    tool_call.insert("rawInput".to_string(), raw_input);
    let kind = match tool_kind.as_deref() {
        Some("execute") => "command",
        Some("edit" | "delete" | "move") => "file-change",
        _ => "permissions",
    };
    let mut named_tool_call = tool_call.clone();
    let title = raw_tool_call
        .get("title")
        .and_then(Value::as_str)
        .or_else(|| text_of(input, "fallbackTitle"))
        .map(|value| Value::String(value.to_string()))
        .unwrap_or(Value::Null);
    named_tool_call.insert("title".to_string(), title);
    let dynamic_tools = input
        .get("dynamicTools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let bridge_servers = string_array(input, "bridgeServers");
    let restore_servers = string_array(input, "restoreServers");
    let raw = named_tool_call.get("rawInput").and_then(Value::as_object);
    let has_server_name = raw.is_some_and(|record| record.contains_key("ServerName"));
    let has_command_line = raw.is_some_and(|record| record.contains_key("CommandLine"));
    let server_name = raw
        .and_then(|record| text_of(record, "ServerName"))
        .unwrap_or("");
    let tool_name = raw
        .and_then(|record| text_of(record, "ToolName"))
        .unwrap_or("");
    let title_text = text_of(&named_tool_call, "title").unwrap_or("");
    let input_names_server = flag(input, "mcpCallInputNamesServer");
    let confine = flag(input, "confine");
    let active = flag(input, "threadPresent")
        && flag(input, "turnPresent")
        && !flag(input, "turnStopped")
        && !flag(input, "turnCompleting");
    let calls_bridge = calls_bridge_decision(
        kind,
        input_names_server,
        has_server_name,
        has_command_line,
        if has_server_name { server_name } else { "" },
        tool_name,
        title_text,
        &dynamic_tools,
    );
    let runs_confined = kind == "command" && !(input_names_server && has_server_name);
    let restore_has_unbridged = restore_servers
        .iter()
        .any(|name| !bridge_servers.contains(name));
    let runs_titled = kind == "permissions"
        && runs_titled_decision(title_text, restore_has_unbridged, &dynamic_tools);
    let calls_no_update = kind == "permissions"
        && dynamic_tools.iter().any(|namespace| {
            let namespace_name = namespace.get("name").and_then(Value::as_str).unwrap_or("");
            tool_namespace_tools(namespace)
                .iter()
                .any(|tool| tool == "routine_no_update")
                && names_bridge_tool(title_text, namespace_name, "routine_no_update")
        });
    let auto_allowed = active
        && (((flag(input, "confine") || flag(input, "bridgeToolsWithoutCard")) && calls_bridge)
            || (confine && runs_confined)
            || (confine && flag(input, "toolNameInTitle") && runs_titled)
            || (kind == "permissions" && flag(input, "quietNoUpdate") && calls_no_update));
    let allowed_option_id = if auto_allowed {
        params
            .get("options")
            .and_then(Value::as_array)
            .and_then(|options| {
                options
                    .iter()
                    .find(|option| option.get("kind").and_then(Value::as_str) == Some("allow_once"))
            })
            .and_then(|option| option.get("optionId"))
            .and_then(Value::as_str)
            .map(str::to_string)
    } else {
        None
    };
    Ok(json!({
        "toolCall": Value::Object(tool_call),
        "namedToolCall": Value::Object(named_tool_call),
        "toolKind": tool_kind.map_or(Value::Null, Value::String),
        "kind": kind,
        "allowedOptionId": allowed_option_id.map_or(Value::Null, Value::String)
    }))
}

fn op_permission_request_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let params = object_field(input, "params").ok_or_else(invalid)?;
    let plan = object_field(input, "plan").ok_or_else(invalid)?;
    let kind = text_of(plan, "kind").unwrap_or("permissions");
    let tool_kind = text_of(plan, "toolKind");
    let tool_call = plan
        .get("toolCall")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    let tool_call_id = params
        .get("toolCall")
        .and_then(Value::as_object)
        .and_then(|call| text_of(call, "toolCallId"))
        .unwrap_or("");
    let session_id = text_of(params, "sessionId").unwrap_or("");
    let cwd = text_of(input, "cwd");
    let earlier_input = input.get("earlierInput").cloned().unwrap_or(Value::Null);
    let file_paths = if kind == "file-change" {
        let value = acp_logic(
            "permissionPaths",
            json!({"toolCall": tool_call, "cwd": cwd}),
        )?;
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mcp_call = object_field(input, "mcpCall");
    let raw_input = tool_call.get("rawInput");
    let command = if tool_kind == Some("execute") {
        let is_string = raw_input.is_some_and(Value::is_string);
        let is_nullish = matches!(raw_input, None | Some(Value::Null));
        let stringified = match raw_input {
            None | Some(Value::Null) => Value::Null,
            Some(Value::String(_)) => Value::Null,
            Some(value) => serde_json::to_string(value)
                .ok()
                .map_or(Value::Null, Value::String),
        };
        acp_logic(
            "printableInput",
            json!({
                "isString": is_string,
                "stringValue": raw_input.and_then(Value::as_str),
                "isNullish": is_nullish,
                "stringified": stringified,
                "fallback": ""
            }),
        )?
    } else {
        mcp_call
            .and_then(|call| call.get("input"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let reason = mcp_call
        .and_then(|call| call.get("reason"))
        .filter(|value| !value.is_null())
        .cloned()
        .or_else(|| {
            tool_call
                .get("title")
                .filter(|value| value.is_string())
                .cloned()
        })
        .unwrap_or(Value::Null);
    let requested_permissions = if kind == "permissions" {
        let permission_kind = params
            .get("toolCall")
            .and_then(Value::as_object)
            .and_then(|call| call.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("file-system");
        let mut permissions = Map::new();
        permissions.insert(permission_kind.to_string(), Value::Bool(true));
        Some(Value::Object(permissions))
    } else {
        None
    };
    let mut request = Map::new();
    request.insert(
        "threadId".to_string(),
        Value::String(session_id.to_string()),
    );
    request.insert(
        "turnId".to_string(),
        Value::String(text_of(input, "turnId").unwrap_or("").to_string()),
    );
    request.insert("command".to_string(), command);
    request.insert("reason".to_string(), reason);
    request.insert(
        "permissions".to_string(),
        requested_permissions.unwrap_or(Value::Null),
    );
    request.insert(
        "grantRoot".to_string(),
        if file_paths.len() == 1 {
            Value::String(file_paths[0].clone())
        } else {
            Value::Null
        },
    );
    if !file_paths.is_empty() {
        request.insert(
            "filePaths".to_string(),
            Value::Array(file_paths.iter().cloned().map(Value::String).collect()),
        );
    }
    if flag(input, "confine") && tool_kind != Some("move") {
        request.insert(
            "confinedWritePaths".to_string(),
            Value::Array(file_paths.iter().cloned().map(Value::String).collect()),
        );
    }
    let method = format!(
        "item/{}/requestApproval",
        match kind {
            "command" => "commandExecution",
            "file-change" => "fileChange",
            _ => "permissions",
        }
    );
    let call = acp_logic(
        "toolCallKey",
        json!({"sessionId": session_id, "toolCallId": tool_call_id}),
    )?;
    let edit_paths = acp_logic(
        "toolCallPaths",
        json!({"call": tool_call, "earlierInput": earlier_input}),
    )?;
    Ok(json!({
        "method": method,
        "request": Value::Object(request),
        "filePaths": file_paths,
        "call": call,
        "editPaths": edit_paths
    }))
}

fn op_permission_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    let result = input.get("result");
    let accepted = result.and_then(Value::as_object).is_some_and(|result| {
        matches!(text_of(result, "decision"), Some("accept" | "approved"))
            || result
                .get("permissions")
                .and_then(Value::as_object)
                .is_some_and(|permissions| !permissions.is_empty())
    });
    let options = input
        .get("options")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let index = acp_logic(
        "bestPermissionIndex",
        json!({"options": options, "accepted": accepted}),
    )?
    .as_i64()
    .unwrap_or(-1);
    let option = if index >= 0 {
        input
            .get("options")
            .and_then(Value::as_array)
            .and_then(|options| options.get(index as usize))
            .cloned()
    } else {
        None
    };
    let option_id = option
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|option| text_of(option, "optionId"))
        .map(str::to_string);
    let tool_kind = text_of(input, "toolKind");
    let approved_edit_paths = if flag(input, "turnPresent")
        && accepted
        && option.is_some()
        && tool_kind == Some("edit")
        && flag(input, "approvedEditSweep")
    {
        let plan = object_field(input, "plan").cloned().unwrap_or_default();
        let tool_call = plan.get("toolCall").cloned().unwrap_or(Value::Null);
        let earlier_input = input.get("earlierInput").cloned().unwrap_or(Value::Null);
        Some(acp_logic(
            "toolCallPaths",
            json!({"call": tool_call, "earlierInput": earlier_input}),
        )?)
    } else {
        None
    };
    Ok(json!({
        "outcome": if option_id.is_some() { "selected" } else { "cancelled" },
        "optionId": option_id.map_or(Value::Null, Value::String),
        "approvedEditPaths": approved_edit_paths.unwrap_or(Value::Null)
    }))
}

fn op_complete_turn_env(input: &Map<String, Value>) -> Result<Value, String> {
    let base = object_field(input, "base").cloned().unwrap_or_default();
    let texts = object_field(input, "texts").cloned().unwrap_or_default();
    let mut out = base;
    out.insert("state".to_string(), Value::Bool(true));
    out.insert("retryAttempt".to_string(), Value::Null);
    out.insert("quota".to_string(), Value::Null);
    out.insert("mcpLoadFailure".to_string(), Value::Bool(false));
    out.insert("mediaKind".to_string(), Value::Null);
    out.insert("startsTask".to_string(), Value::Bool(false));
    out.insert("toolKey".to_string(), Value::Null);
    out.insert("tail".to_string(), Value::Null);
    out.insert(
        "retryProgressText".to_string(),
        Value::String(String::new()),
    );
    for (key, source) in [
        ("recoveredText", "recovered"),
        ("signInLostText", "signInLost"),
        ("planUsedUpText", "planUsedUp"),
        ("connectionLostText", "connectionLost"),
        ("noAnswerText", "noAnswer"),
        ("retriedNoteText", "retriedNote"),
    ] {
        out.insert(
            key.to_string(),
            Value::String(text_of(&texts, source).unwrap_or("").to_string()),
        );
    }
    Ok(Value::Object(out))
}

const ENCODED_MODEL: &str = "b64:";
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn is_agent_model(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if value.chars().count() > 160 {
        return false;
    }
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|ch| {
        ch.is_ascii_alphanumeric()
            || matches!(ch, '.' | '_' | ':' | '/' | '[' | ']' | ',' | '=' | '-')
    })
}

fn base64_url_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (first << 16) | (second << 8) | third;
        out.push(B64_ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(B64_ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[((triple >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[(triple & 63) as usize] as char);
        }
    }
    out.replace('+', "-").replace('/', "_")
}

fn encoded_model_id(prefix: &str, value: &str) -> String {
    let plain = format!("{prefix}{value}");
    if is_agent_model(&plain) && !value.starts_with(ENCODED_MODEL) {
        plain
    } else {
        format!(
            "{prefix}{ENCODED_MODEL}{}",
            base64_url_encode(value.as_bytes())
        )
    }
}

fn encoded_after_provider(id: &str) -> String {
    if id.starts_with(ENCODED_MODEL) {
        return encoded_model_id("", id);
    }
    let start = id.find('/').map_or(0, |index| index + 1);
    let encoded = encoded_model_id(&id[..start], &id[start..]);
    if is_agent_model(&encoded) {
        encoded
    } else {
        encoded_model_id("", id)
    }
}

fn op_model_list_response(input: &Map<String, Value>) -> Result<Value, String> {
    let encoding = text_of(input, "encoding").unwrap_or("");
    let steer = flag(input, "steersTurns");
    let models = array_of(input, "models");
    let mut data: Vec<Value> = Vec::new();
    for model in models {
        let Some(model) = model.as_object() else {
            continue;
        };
        let id = text_of(model, "id").unwrap_or("");
        let encoded = match encoding {
            "whole" => encoded_model_id("", id),
            "afterProvider" => encoded_after_provider(id),
            _ => id.to_string(),
        };
        let efforts: Vec<Value> = model
            .get("supportedReasoningEfforts")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|effort| json!({"reasoningEffort": effort}))
                    .collect()
            })
            .unwrap_or_default();
        let mut item = Map::new();
        item.insert("model".to_string(), Value::String(encoded));
        item.insert(
            "displayName".to_string(),
            Value::String(text_of(model, "name").unwrap_or("").to_string()),
        );
        item.insert(
            "description".to_string(),
            Value::String(text_of(model, "description").unwrap_or("").to_string()),
        );
        item.insert(
            "defaultReasoningEffort".to_string(),
            Value::String(
                text_of(model, "defaultReasoningEffort")
                    .unwrap_or("")
                    .to_string(),
            ),
        );
        item.insert(
            "supportedReasoningEfforts".to_string(),
            Value::Array(efforts),
        );
        if !flag(model, "reasoningEffortConfigurable") {
            item.insert(
                "reasoningEffortConfigurable".to_string(),
                Value::Bool(false),
            );
        }
        data.push(Value::Object(item));
    }
    let mut out = Map::new();
    if steer {
        out.insert("steersTurns".to_string(), Value::Bool(true));
    }
    out.insert("data".to_string(), Value::Array(data));
    Ok(Value::Object(out))
}

fn op_turn_update_env(input: &Map<String, Value>) -> Result<Value, String> {
    let update = object_field(input, "update").cloned().unwrap_or_default();
    let base = object_field(input, "base").cloned().unwrap_or_default();
    let turn = object_field(input, "turn").cloned().unwrap_or_default();
    let thread = object_field(input, "thread").cloned().unwrap_or_default();
    let kind = text_of(&update, "sessionUpdate").unwrap_or("");
    let texts = object_field(input, "texts").cloned().unwrap_or_default();
    let state = matches!(
        kind,
        "available_commands_update"
            | "current_mode_update"
            | "session_info_update"
            | "user_message_chunk"
    );
    let live_key = flag(input, "hasLiveKey");
    let mut out = base;
    out.insert("state".to_string(), Value::Bool(state));
    out.insert(
        "retryAttempt".to_string(),
        input.get("attempt").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "quota".to_string(),
        input.get("quota").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "mcpLoadFailure".to_string(),
        Value::Bool(flag(input, "mcpLoadFailure")),
    );
    out.insert(
        "mediaKind".to_string(),
        input.get("mediaKind").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "startsTask".to_string(),
        Value::Bool(flag(input, "startsTask")),
    );
    out.insert(
        "toolKey".to_string(),
        input.get("toolKey").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "tail".to_string(),
        if live_key {
            thread.get("shownTail").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    out.insert(
        "retryProgressText".to_string(),
        Value::String(
            text_of(input, "retryProgressText")
                .unwrap_or("")
                .to_string(),
        ),
    );
    for (key, source) in [
        ("recoveredText", "recovered"),
        ("signInLostText", "signInLost"),
        ("planUsedUpText", "planUsedUp"),
        ("connectionLostText", "connectionLost"),
        ("noAnswerText", "noAnswer"),
        ("retriedNoteText", "retriedNote"),
    ] {
        out.insert(
            key.to_string(),
            Value::String(text_of(&texts, source).unwrap_or("").to_string()),
        );
    }
    let _ = turn;
    Ok(Value::Object(out))
}

fn op_mcp_load_failure_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let given_names = string_array(input, "givenNames");
    let refusable_names = string_array(input, "refusableNames");
    let own_names = string_array(input, "ownNames");
    if let Some(failure) = object_field(input, "failure") {
        let name = text_of(failure, "name").unwrap_or("");
        if !given_names.iter().any(|candidate| candidate == name) {
            return Ok(json!({"kind": "none"}));
        }
        return Ok(json!({
            "kind": "failed",
            "name": name,
            "reason": text_of(failure, "reason").unwrap_or("")
        }));
    }
    if refusable_names.is_empty() {
        return Ok(json!({"kind": "none"}));
    }
    let tools = input
        .get("refusedTools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut names: Vec<String> = refusable_names.clone();
    names.extend(own_names);
    for tool in tools {
        let Some(tool) = tool.as_str() else {
            continue;
        };
        let mut candidates: Vec<&String> = names
            .iter()
            .filter(|candidate| tool.starts_with(&format!("mcp_{candidate}_")))
            .collect();
        candidates.sort_by(|a, b| b.len().cmp(&a.len()));
        let Some(name) = candidates.first() else {
            continue;
        };
        if let Some(server_name) = refusable_names
            .iter()
            .find(|server| server.as_str() == name.as_str())
        {
            let prefix = format!("mcp_{server_name}_");
            let shown = tool.strip_prefix(&prefix).unwrap_or(tool).to_string();
            return Ok(json!({
                "kind": "schema",
                "name": server_name,
                "shown": shown
            }));
        }
    }
    Ok(json!({"kind": "none"}))
}

struct ReadTurn {
    id: String,
    status: Option<Value>,
    started_at: Option<Value>,
    items: Vec<Value>,
    seen: Vec<Value>,
}

fn value_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn op_thread_read_result(input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_of(input, "threadId").unwrap_or("").to_string();
    let fragments = input
        .get("fragments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut turns: Vec<ReadTurn> = Vec::new();
    for fragment in fragments {
        let Some(fragment) = fragment.as_object() else {
            continue;
        };
        let turn_id = text_of(fragment, "turnId").unwrap_or("").to_string();
        let index = if let Some(index) = turns.iter().position(|turn| turn.id == turn_id) {
            index
        } else {
            turns.push(ReadTurn {
                id: turn_id,
                status: None,
                started_at: None,
                items: Vec::new(),
                seen: Vec::new(),
            });
            turns.len() - 1
        };
        let turn = &mut turns[index];
        if let Some(status) = fragment.get("status") {
            turn.status = Some(status.clone());
        }
        if let Some(started) = fragment.get("startedAt").filter(|value| value.is_number()) {
            turn.started_at = Some(started.clone());
        }
        if let Some(items) = fragment.get("items").and_then(Value::as_array) {
            for item in items {
                if let Some(id) = item
                    .as_object()
                    .and_then(|item| item.get("id"))
                    .filter(|id| value_truthy(id))
                {
                    if turn.seen.iter().any(|seen| seen == id) {
                        continue;
                    }
                    turn.seen.push(id.clone());
                }
                turn.items.push(item.clone());
            }
        }
    }
    let mut result_turns: Vec<Value> = Vec::new();
    for turn in turns.into_iter().rev() {
        let mut item = Map::new();
        item.insert("id".to_string(), Value::String(turn.id));
        item.insert("items".to_string(), Value::Array(turn.items));
        if let Some(status) = turn.status {
            item.insert("status".to_string(), status);
        }
        if let Some(started) = turn.started_at {
            item.insert("startedAt".to_string(), started);
        }
        result_turns.push(Value::Object(item));
    }
    Ok(json!({ "thread": { "id": thread_id, "turns": result_turns } }))
}

fn op_elicitation_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    let action = text_of(input, "action").unwrap_or("");
    let content = input.get("content").filter(|entry| !entry.is_null());
    if action == "accept" {
        let mut out = Map::new();
        out.insert("outcome".to_string(), Value::String("accept".to_string()));
        if let Some(content) = content {
            out.insert("content".to_string(), content.clone());
        }
        Ok(Value::Object(out))
    } else if action == "decline" {
        Ok(json!({"outcome": "decline"}))
    } else {
        Ok(json!({"outcome": "cancel"}))
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "acpTurnLogic.flavorEnv" => op_flavor_env(input)?,
        "acpTurnLogic.sessionNotificationRoute" => op_session_route(input)?,
        "acpTurnLogic.extNotificationAction" => op_ext_notification_action(input)?,
        "acpTurnLogic.historyReplayBoundary" => op_history_replay_boundary(input)?,
        "acpTurnLogic.historyReplayUpdate" => op_history_replay_update(input)?,
        "acpTurnLogic.mcpLoadFailurePlan" => op_mcp_load_failure_plan(input)?,
        "acpTurnLogic.completeTurnEnv" => op_complete_turn_env(input)?,
        "acpTurnLogic.modelListResponse" => op_model_list_response(input)?,
        "acpTurnLogic.turnUpdateEnv" => op_turn_update_env(input)?,
        "acpTurnLogic.permissionOpenPlan" => op_permission_open_plan(input)?,
        "acpTurnLogic.permissionRequestPlan" => op_permission_request_plan(input)?,
        "acpTurnLogic.permissionOutcome" => op_permission_outcome(input)?,
        "acpTurnLogic.threadReadResult" => op_thread_read_result(input)?,
        "acpTurnLogic.elicitationOutcome" => op_elicitation_outcome(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
