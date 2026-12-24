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

fn text_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn ignore(flush_first: bool) -> Value {
    let mut out = Map::new();
    set_field(&mut out, "action", Value::String("ignore".to_string()));
    set_field(&mut out, "flushFirst", Value::Bool(flush_first));
    Value::Object(out)
}

fn abort(flush_first: bool) -> Value {
    let mut out = Map::new();
    set_field(&mut out, "action", Value::String("abort".to_string()));
    set_field(&mut out, "flushFirst", Value::Bool(flush_first));
    Value::Object(out)
}

fn set_item(
    item: Value,
    flush_first: bool,
    set_user_item_id: Option<Option<String>>,
    set_agent_item_id: Option<Option<String>>,
    flush_item_id: Option<String>,
) -> Value {
    let mut out = Map::new();
    set_field(&mut out, "action", Value::String("set".to_string()));
    set_field(&mut out, "flushFirst", Value::Bool(flush_first));
    set_field(&mut out, "item", item);
    if let Some(user_id) = set_user_item_id {
        match user_id {
            Some(id) => set_field(&mut out, "setUserItemId", Value::String(id)),
            None => set_field(&mut out, "setUserItemId", Value::Null),
        }
    }
    if let Some(agent_id) = set_agent_item_id {
        match agent_id {
            Some(id) => set_field(&mut out, "setAgentItemId", Value::String(id)),
            None => set_field(&mut out, "setAgentItemId", Value::Null),
        }
    }
    if let Some(flush_id) = flush_item_id {
        set_field(&mut out, "flushItemId", Value::String(flush_id));
    }
    Value::Object(out)
}

fn previous_text(previous: &Map<String, Value>) -> String {
    match previous.get("text").and_then(Value::as_str) {
        Some("") => String::new(),
        Some(text) => text.to_string(),
        None => String::new(),
    }
}

fn previous_content_text(previous: &Map<String, Value>) -> String {
    if let Some(parts) = previous.get("content").and_then(Value::as_array) {
        for part in parts {
            if let Some(record) = part.as_object()
                && record.get("type").and_then(Value::as_str) == Some("text")
            {
                return record
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
            }
        }
    }
    String::new()
}

fn merged(previous: &Option<Map<String, Value>>) -> Map<String, Value> {
    match previous {
        Some(record) => record.clone(),
        None => Map::new(),
    }
}

fn previous_of(input: &Map<String, Value>, key: &str) -> Option<Map<String, Value>> {
    input.get(key).and_then(Value::as_object).cloned()
}

fn history_decision(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "itemsNone") {
        return Ok(ignore(false));
    }
    let session_update = text_of(input, "sessionUpdate").unwrap_or("");
    let content_type = text_of(input, "contentType");
    let has_text_content = content_type == Some("text");
    let effective_text = text_of(input, "effectiveText");
    let turn_id = text_of(input, "currentTurnId");
    let queue_limit = input.get("queueLimit").and_then(Value::as_i64).unwrap_or(256);
    let items_size = input.get("itemsSize").and_then(Value::as_i64).unwrap_or(0);
    let stopped = flag(input, "stopped") || flag(input, "error");
    if session_update == "user_message_chunk"
        && has_text_content
        && flag(input, "hasTurnContextBlock")
        && effective_text.is_none_or(|text| text.is_empty())
    {
        return Ok(ignore(false));
    }
    if (session_update == "agent_message_chunk" || session_update == "user_message_chunk")
        && has_text_content
        && effective_text.is_some_and(|text| !text.is_empty())
    {
        let Some(turn_id) = turn_id else {
            return Ok(ignore(false));
        };
        let is_user = session_update == "user_message_chunk";
        let previous_id = if is_user {
            text_of(input, "currentUserItemId")
        } else {
            text_of(input, "currentAgentItemId")
        };
        let id = text_of(input, "messageId")
            .map(str::to_string)
            .or_else(|| previous_id.map(str::to_string))
            .unwrap_or_else(|| format!("{turn_id}:{session_update}"));
        let previous = previous_of(input, "chunkPrevious");
        let flush_first = previous.is_none();
        if stopped {
            return Ok(ignore(flush_first));
        }
        if previous.is_none() && items_size >= queue_limit {
            return Ok(abort(flush_first));
        }
        let text = effective_text.unwrap_or("");
        let mut item = merged(&previous);
        set_field(&mut item, "id", Value::String(id.clone()));
        set_field(
            &mut item,
            "type",
            Value::String(if is_user { "userMessage" } else { "agentMessage" }.to_string()),
        );
        if !is_user {
            set_field(&mut item, "phase", Value::String("final_answer".to_string()));
        }
        if is_user {
            let prior = previous.as_ref().map_or_else(String::new, previous_content_text);
            let mut part = Map::new();
            set_field(&mut part, "type", Value::String("text".to_string()));
            set_field(&mut part, "text", Value::String(format!("{prior}{text}")));
            set_field(&mut item, "content", Value::Array(vec![Value::Object(part)]));
        }
        let prior_text = previous.as_ref().map_or_else(String::new, previous_text);
        set_field(&mut item, "text", Value::String(format!("{prior_text}{text}")));
        let set_user = is_user.then(|| Some(id.clone()));
        let set_agent = (!is_user).then(|| Some(id.clone()));
        return Ok(set_item(Value::Object(item), flush_first, set_user, set_agent, None));
    }
    if session_update == "agent_thought_chunk" && has_text_content && effective_text.is_some_and(|t| !t.is_empty()) {
        let Some(turn_id) = turn_id else {
            return Ok(ignore(false));
        };
        let previous = previous_of(input, "thoughtPrevious");
        let text = effective_text.unwrap_or("");
        let mut item = merged(&previous);
        set_field(&mut item, "id", Value::String(format!("{turn_id}:thought")));
        set_field(&mut item, "type", Value::String("agentMessage".to_string()));
        set_field(&mut item, "phase", Value::String("commentary".to_string()));
        let prior_text = previous.as_ref().map_or_else(String::new, previous_text);
        set_field(&mut item, "text", Value::String(format!("{prior_text}{text}")));
        return Ok(set_item(Value::Object(item), false, None, Some(None), None));
    }
    if session_update == "tool_call" || session_update == "tool_call_update" {
        let Some(_turn_id) = turn_id else {
            return Ok(ignore(false));
        };
        let Some(tool_call_id) = text_of(input, "toolCallId") else {
            return Ok(ignore(false));
        };
        let previous = previous_of(input, "toolPrevious");
        let flush_first = previous.is_none();
        if stopped {
            return Ok(ignore(flush_first));
        }
        if previous.is_none() && items_size >= queue_limit {
            return Ok(abort(flush_first));
        }
        let mut item = merged(&previous);
        set_field(&mut item, "id", Value::String(tool_call_id.to_string()));
        set_field(&mut item, "type", Value::String("toolCall".to_string()));
        let name = text_of(input, "updateName")
            .or_else(|| text_of(input, "updateTitle"))
            .map(str::to_string)
            .or_else(|| {
                previous
                    .as_ref()
                    .and_then(|record| record.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        if let Some(name) = name {
            set_field(&mut item, "name", Value::String(name));
        }
        let tool_kind = text_of(input, "updateKind")
            .map(str::to_string)
            .or_else(|| {
                previous
                    .as_ref()
                    .and_then(|record| record.get("toolKind"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        if let Some(kind) = tool_kind {
            set_field(&mut item, "toolKind", Value::String(kind));
        }
        let status = text_of(input, "updateStatus")
            .map(str::to_string)
            .or_else(|| {
                previous
                    .as_ref()
                    .and_then(|record| record.get("status"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        if let Some(status) = &status {
            set_field(&mut item, "status", Value::String(status.clone()));
        }
        if flag(input, "hasRawInput") {
            set_field(&mut item, "arguments", input.get("rawInput").cloned().unwrap_or(Value::Null));
        }
        if flag(input, "hasRawOutput") {
            set_field(&mut item, "result", input.get("rawOutput").cloned().unwrap_or(Value::Null));
        }
        let flush_item = match status.as_deref() {
            Some("completed") | Some("failed") => Some(tool_call_id.to_string()),
            _ => None,
        };
        return Ok(set_item(Value::Object(item), flush_first, None, Some(None), flush_item));
    }
    Ok(ignore(false))
}

fn chunk_failure(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let text_empty = flag(input, "textEmpty");
    let answer_optional = flag(input, "answerOptional");
    let action = if flag(input, "isNoise") {
        "ignore"
    } else if flag(input, "isSignInLost") {
        "signInLost"
    } else if flag(input, "isPlanUsedUp") {
        "planUsedUp"
    } else if flag(input, "isConnectionLost") {
        "connectionLost"
    } else if text_empty && flag(input, "isEmptyReply") && answer_optional {
        "ignore"
    } else if text_empty && flag(input, "isEmptyReply") {
        "emptyReply"
    } else if input.get("quota").and_then(Value::as_str).is_some_and(|q| !q.is_empty()) {
        "quota"
    } else {
        "continue"
    };
    set_field(&mut out, "action", Value::String(action.to_string()));
    if action != "continue" && action != "ignore" {
        set_field(&mut out, "receivedOutput", Value::Bool(true));
        let failure = match action {
            "signInLost" => "authentication",
            "planUsedUp" | "quota" => "usage_limit",
            "connectionLost" => "network",
            _ => "empty_answer",
        };
        set_field(&mut out, "failureCause", Value::String(failure.to_string()));
    }
    Ok(Value::Object(out))
}

fn thought_chunk_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let action = if flag(input, "isHarnessError") {
        "harnessError"
    } else if flag(input, "resumesReport") {
        "resumesThought"
    } else {
        "continue"
    };
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(out))
}

fn copy_snapshot_fields(input: &Map<String, Value>) -> Result<Value, String> {
    let source = input
        .get("source")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    for key in ["threadId", "activeTurnId", "revision", "messages"] {
        out.insert(key.to_string(), source.get(key).cloned().unwrap_or(Value::Null));
    }
    Ok(Value::Object(out))
}

fn acp_tool_item(input: &Map<String, Value>) -> Result<Value, String> {
    let previous = input.get("previousItem").and_then(Value::as_object).cloned();
    let tool_call_id = text_of(input, "toolCallId").ok_or_else(invalid)?.to_string();
    let name = text_of(input, "name").ok_or_else(invalid)?.to_string();
    let tool_kind = text_of(input, "toolKind").unwrap_or("other").to_string();
    let swept = flag(input, "swept");
    let update_status = text_of(input, "updateStatus").map(str::to_string);
    let previous_status = previous
        .as_ref()
        .and_then(|record| record.get("status"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let reported: Option<String> = if swept {
        Some("completed".to_string())
    } else {
        update_status.clone()
    };
    let status = reported.clone().or(previous_status);
    let mut item = previous.clone().unwrap_or_default();
    item.insert("id".to_string(), Value::String(tool_call_id));
    item.insert("type".to_string(), Value::String("toolCall".to_string()));
    item.insert("name".to_string(), Value::String(name));
    item.insert("toolKind".to_string(), Value::String(tool_kind));
    if let Some(status_text) = &status {
        item.insert("status".to_string(), Value::String(status_text.clone()));
    }
    let arguments = if flag(input, "hasRawInput") {
        input.get("rawInput").cloned().unwrap_or(Value::Null)
    } else {
        previous
            .as_ref()
            .and_then(|record| record.get("arguments"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    item.insert("arguments".to_string(), arguments);
    let result = if flag(input, "hasRawOutput") && !swept {
        input.get("rawOutput").cloned().unwrap_or(Value::Null)
    } else {
        previous
            .as_ref()
            .and_then(|record| record.get("result"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    item.insert("result".to_string(), result);
    if reported.as_deref() == Some("failed")
        && let Some(content) = input.get("content")
            && !content.is_null() {
                item.insert("error".to_string(), content.clone());
            }
    let mut out = Map::new();
    out.insert("item".to_string(), Value::Object(item));
    match reported {
        Some(text) => {
            out.insert("reported".to_string(), Value::String(text));
        }
        None => {
            out.insert("reported".to_string(), Value::Null);
        }
    }
    match status {
        Some(text) => {
            out.insert("status".to_string(), Value::String(text));
        }
        None => {
            out.insert("status".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(out))
}

fn retry_notices_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let text_present = flag(input, "textPresent");
    let attempt = text_of(input, "attempt");
    if text_present && attempt.is_some() {
        out.insert("action".to_string(), Value::String("retryNotice".to_string()));
        out.insert(
            "attempt".to_string(),
            Value::String(attempt.unwrap_or("").to_string()),
        );
        return Ok(Value::Object(out));
    }
    if flag(input, "hasRetryNotices") && !flag(input, "isSessionState") {
        let action = if text_present && flag(input, "answerIsFailure") {
            "recoverFailure"
        } else {
            "recoverProgress"
        };
        out.insert("action".to_string(), Value::String(action.to_string()));
        return Ok(Value::Object(out));
    }
    out.insert("action".to_string(), Value::String("none".to_string()));
    Ok(Value::Object(out))
}

fn shown_tail_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if !flag(input, "hasTaskTurns") {
        out.insert("action".to_string(), Value::String("none".to_string()));
        return Ok(Value::Object(out));
    }
    let entry_id = text_of(input, "entryId");
    let action = match entry_id {
        None => "updateTail",
        Some(_) if !flag(input, "idShown") => "resetTail",
        _ => "keep",
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    if action == "keep"
        && let Some(id) = entry_id {
            out.insert("addId".to_string(), Value::String(id.to_string()));
        }
    if entry_id.is_some() && action != "updateTail" {
        out.insert(
            "addId".to_string(),
            Value::String(entry_id.unwrap_or("").to_string()),
        );
    }
    Ok(Value::Object(out))
}

fn turn_head_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "releaseHeldToolFailures".to_string(),
        Value::Bool(!flag(input, "isSessionState") && !flag(input, "heldFailure")),
    );
    out.insert(
        "clearAcceptedSteers".to_string(),
        Value::Bool(flag(input, "isSteerRead")),
    );
    out.insert(
        "markAnswered".to_string(),
        Value::Bool(!flag(input, "isSessionState")),
    );
    Ok(Value::Object(out))
}

fn thought_chunk_live_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "reasoned".to_string(),
        Value::Bool(text_of(input, "text").is_some_and(|text| !text.trim().is_empty())),
    );
    Ok(Value::Object(out))
}

fn peek_message_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let action = if !flag(input, "isRecordMessage") || !flag(input, "hasMethod") || !flag(input, "paramsRecord") {
        "ignore"
    } else if flag(input, "methodIsPermission") {
        "permission"
    } else if flag(input, "methodIsCancel") {
        "cancel"
    } else if !flag(input, "hasEvent")
        || !flag(input, "hasTurn")
        || flag(input, "turnCompleting")
        || flag(input, "turnStopped")
    {
        "ignore"
    } else {
        "pushEvent"
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(out))
}

fn catch_own_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let proceed = flag(input, "wakeCommandsPresent")
        && !flag(input, "openingHas")
        && !flag(input, "needsResume")
        && flag(input, "threadMatches")
        && !flag(input, "ownStepNull");
    Ok(Value::Bool(proceed))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "historyUpdateItemsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(history_decision(input)?)
        }
        "isEmptyTextAll" => {
            let text = request.get("text").and_then(Value::as_str);
            value_result(Value::Bool(text.is_none_or(|value| value.is_empty())))
        }
        "acpRetryNoticesAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(retry_notices_decision(input)?)
        }
        "acpShownTailAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(shown_tail_decision(input)?)
        }
        "acpTurnHeadAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(turn_head_decision(input)?)
        }
"acpCatchOwnAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(catch_own_decision(input)?)
        }
        "acpPeekMessageAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(peek_message_decision(input)?)
        }
        "acpThoughtChunkLiveAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(thought_chunk_live_decision(input)?)
        }
        "acpToolItemAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(acp_tool_item(input)?)
        }
        "previousTextAll" => {
            let previous = request.get("previous").and_then(Value::as_object);
            let text = previous
                .and_then(|record| record.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            value_result(Value::String(text.to_string()))
        }
        "copySnapshotAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(copy_snapshot_fields(input)?)
        }
        "acpThoughtChunkAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(thought_chunk_decision(input)?)
        }
        "acpChunkFailureAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(chunk_failure(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_history_replay_items_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_history_replay_items_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
