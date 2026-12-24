use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn ph_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn ph_flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

fn ph_text<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn trim_js(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn is_no_update_answer(text: &str) -> bool {
    let answer = trim_js(text);
    answer == "[[no-update]]" || answer.to_lowercase() == "[silent]"
}

fn is_stripped(character: char) -> bool {
    is_js_whitespace(character) || !character.is_alphanumeric()
}

fn filler_phrase(text: &str) -> String {
    let stripped = text.trim_matches(is_stripped);
    let mut result = String::new();
    let mut in_run = false;
    for character in stripped.chars() {
        if is_js_whitespace(character) {
            if !in_run {
                result.push(' ');
                in_run = true;
            }
        } else {
            result.push(character);
            in_run = false;
        }
    }
    result.to_lowercase()
}

fn is_filler_answer(text: &str) -> bool {
    let phrase = filler_phrase(text);
    matches!(
        phrase.as_str(),
        "empty" | "no output" | "no reply" | "no_reply" | "no response" | "no text"
    )
}

fn is_work_note(item_type: Option<&str>) -> bool {
    matches!(item_type, Some("commentary") | Some("plan") | Some("subagents"))
}

fn message_item_type(message: &Map<String, Value>) -> Option<&str> {
    message.get("itemType").and_then(Value::as_str)
}

fn message_attachments_length(message: &Map<String, Value>) -> usize {
    message
        .get("attachments")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

fn message_is_text_answer(message: &Map<String, Value>) -> bool {
    let item_type = message_item_type(message);
    !is_work_note(item_type)
        && item_type != Some("question_prompt")
        && message_attachments_length(message) == 0
        && !js_truthy(message.get("imageGeneration"))
        && !js_truthy(message.get("videoGeneration"))
}

fn kept_quiet_answer(message: &Map<String, Value>, is_text_answer: bool) -> bool {
    let text = message.get("text").and_then(Value::as_str).unwrap_or("");
    is_text_answer && !trim_js(text).is_empty() && !is_no_update_answer(text)
}

fn is_narration_item_id(id: &str, provider: Option<&str>) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let narration = id.rfind(":narration:").is_some_and(|at| digits(&id[at + 11..]));
    let text_seg = id.rfind(":text:").is_some_and(|at| digits(&id[at + 6..]));
    let assistant_exact = id.ends_with(":assistant");
    let assistant_num = id.rfind(":assistant:").is_some_and(|at| digits(&id[at + 11..]));
    if narration || text_seg || assistant_exact || assistant_num {
        return true;
    }
    provider == Some("codex")
        && id.strip_prefix("msg_").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn narration_key(text: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for character in text.chars() {
        if is_js_whitespace(character) {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(character);
            in_run = false;
        }
    }
    trim_js(&out).to_string()
}

fn shows_narration(text: &str, shown: &mut Vec<String>) -> bool {
    let key = narration_key(text);
    let content_count = key.chars().filter(|character| character.is_alphanumeric()).count();
    if content_count < 2 || shown.contains(&key) {
        return false;
    }
    shown.push(key);
    true
}

fn message_is_quiet_narration(
    message: &Map<String, Value>,
    provider: &str,
    shown: &mut Vec<String>,
) -> bool {
    let author = ph_text(message, "author").unwrap_or("");
    let item_type = message_item_type(message);
    let id = ph_text(message, "id").unwrap_or("");
    let text = message.get("text").and_then(Value::as_str).unwrap_or("");
    if author != "assistant" || item_type != Some("commentary") {
        return false;
    }
    if !is_narration_item_id(id, Some(provider)) {
        return false;
    }
    if is_no_update_answer(text) {
        return false;
    }
    shows_narration(text, shown)
}

fn kept_routine_action(
    routine: &str,
    author_assistant: bool,
    is_text_answer: bool,
    is_filler: bool,
    kept_or_narration: bool,
    is_commentary: bool,
    is_no_update: bool,
) -> &'static str {
    let mut action = "keep";
    if author_assistant {
        if routine == "replied" && is_text_answer && is_filler {
            action = "drop";
        } else if routine == "quiet" || routine == "replied" {
            action = if kept_or_narration { "quiet" } else { "drop" };
        } else if routine == "image" {
            action = if is_text_answer { "drop" } else { "keep" };
        } else if is_commentary || !is_no_update {
            action = "keep";
        } else {
            action = "drop";
        }
    }
    action
}

fn qualified_attempt(text: &str) -> Option<String> {
    let allowed = |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-');
    for (index, _) in text.match_indices("__") {
        let prefix = &text[..index];
        let suffix = &text[index + 2..];
        if !prefix.is_empty()
            && !suffix.is_empty()
            && prefix.chars().all(allowed)
            && suffix.chars().all(allowed)
        {
            return Some(format!("{prefix}.{suffix}"));
        }
    }
    None
}

fn qualified_tool_name(text: &str) -> String {
    let trimmed = trim_js(text);
    if let Some(stripped) = trimmed.strip_prefix("mcp__")
        && let Some(qualified) = qualified_attempt(stripped)
    {
        return qualified;
    }
    qualified_attempt(trimmed).unwrap_or_else(|| trimmed.to_string())
}

fn bridged_tool_name(item: &Map<String, Value>) -> Option<String> {
    let string_field = |record: &Map<String, Value>, key: &str| {
        record.get(key).and_then(Value::as_str).map(str::to_string)
    };
    let tool = string_field(item, "tool").or_else(|| string_field(item, "name"));
    match tool.as_deref() {
        Some("tool_call" | "mcp__openbot__tool_call") => {
            let arguments = item.get("arguments").and_then(Value::as_object);
            arguments
                .and_then(|args| string_field(args, "name").or_else(|| string_field(args, "tool")))
                .map(|raw| qualified_tool_name(&raw))
        }
        _ => None,
    }
}

fn is_no_update_tool_call(item: &Map<String, Value>) -> bool {
    let no_update_tool = "routine_no_update";
    let item_type = ph_text(item, "type").unwrap_or("");
    let bridged = bridged_tool_name(item);
    let name = ph_text(item, "name");
    let tool = ph_text(item, "tool");
    bridged.as_deref() == Some(&format!("openbot.{no_update_tool}"))
        || (item_type == "toolCall" && name == Some(&format!("mcp__openbot__{no_update_tool}")))
        || (matches!(item_type, "dynamicToolCall" | "mcpToolCall") && tool == Some(no_update_tool))
}

fn ph_op_routine_page(request: &Value) -> Result<Value, String> {
    let invalid = || "invalidRequest".to_string();
    let mut state = match request.get("state") {
        Some(Value::Null) => serde_json::json!({
            "routineState": "unset", "requestsOnly": true, "replied": true, "markers": 0,
            "reported": false, "filler": false, "failureReported": false,
            "imageGenerated": false, "noUpdateCalled": false, "needsNoUpdate": false
        }),
        Some(value) if value.is_object() => value.clone(),
        _ => return Err(invalid()),
    };
    let items = request
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    for item in items {
        let row = item.as_object().ok_or_else(invalid)?;
        let flag = |key: &str| row.get(key).and_then(Value::as_bool).ok_or_else(invalid);
        if flag("userMessage")? && flag("hasClientId")? {
            let present = flag("deliveryPresent")?;
            let continuing = flag("continuesQuietRun")?;
            if continuing {
                state["needsNoUpdate"] = Value::Bool(true);
            }
            let quiet =
                present && (flag("quietTeamFlag")? || flag("routineSenderQuiet")? || continuing);
            state["routineState"] = Value::from(if quiet { "true" } else { "false" });
            if !present || !flag("requestsOnlyComputed")? {
                state["requestsOnly"] = Value::Bool(false);
            }
            if !present || !flag("repliedFlag")? {
                state["replied"] = Value::Bool(false);
            }
            if flag("deliveryCompleted")? && flag("deliveryErrorPresent")? {
                state["failureReported"] = Value::Bool(true);
            }
        }
        if flag("agentTextPresent")? {
            if flag("textIsNoUpdate")? {
                let markers = state["markers"].as_u64().ok_or_else(invalid)?;
                state["markers"] = Value::from(markers.checked_add(1).ok_or_else(invalid)?);
            } else if flag("textIsFiller")? {
                state["filler"] = Value::Bool(true);
            } else {
                state["reported"] = Value::Bool(true);
            }
        }
        if flag("imageGenerated")? {
            state["imageGenerated"] = Value::Bool(true);
        }
        if flag("noUpdateToolCall")? {
            state["noUpdateCalled"] = Value::Bool(true);
        }
    }
    ph_value_result(state)
}

fn ph_op_routine_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let routine = ph_flag(&record, "routine");
    let needs_no_update = ph_flag(&record, "needsNoUpdate");
    let no_update_called = ph_flag(&record, "noUpdateCalled");
    let failure_reported = ph_flag(&record, "failureReported");
    let image_generated = ph_flag(&record, "imageGenerated");
    let requests_only = ph_flag(&record, "requestsOnly");
    let replied = ph_flag(&record, "replied");
    let filler = ph_flag(&record, "filler");
    let reported = ph_flag(&record, "reported");
    let markers = record.get("markers").and_then(Value::as_i64).unwrap_or(0);
    let stored_report = ph_flag(&record, "storedReport");
    let decision = if !routine || (needs_no_update && !no_update_called) {
        "none"
    } else if failure_reported || (requests_only && stored_report) {
        "answered"
    } else if no_update_called {
        if image_generated {
            "image"
        } else if requests_only && replied && filler {
            "replied"
        } else {
            "quiet"
        }
    } else if requests_only {
        if image_generated || (filler && !replied) {
            "answered"
        } else if filler {
            "replied"
        } else {
            "quiet"
        }
    } else if markers > 0 && !reported && !filler && !image_generated {
        "quiet"
    } else {
        "answered"
    };
    ph_value_result(Value::String(decision.to_string()))
}

fn ph_op_kept_routine_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let routine = ph_text(&record, "routine").unwrap_or("");
    let action = kept_routine_action(
        routine,
        ph_flag(&record, "authorAssistant"),
        ph_flag(&record, "isTextAnswer"),
        ph_flag(&record, "isFiller"),
        ph_flag(&record, "keptOrNarration"),
        ph_flag(&record, "isCommentary"),
        ph_flag(&record, "isNoUpdate"),
    );
    ph_value_result(Value::String(action.to_string()))
}

fn pi_op_resume_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text_of = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let mut result = Map::new();
    if flag("stateComplete") && !flag("waiting") {
        result.insert(
            "value".to_string(),
            Value::String(format!("{}:{}", text_of("sessionId"), text_of("createdAt"))),
        );
    } else {
        result.insert("value".to_string(), Value::Null);
    }
    Ok(Value::Object(result))
}

fn ph_op_fragment_route(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let seen_before = ph_flag(record, "seen");
    let rewritten_before = ph_flag(record, "rewritten");
    let seen = true;
    let rewritten = rewritten_before || (!seen_before && ph_flag(record, "rewroteItems"));
    let (action, covered, waits) = if !ph_flag(record, "complete") {
        ("continue", false, false)
    } else {
        let action = if ph_flag(record, "turnImported") {
            "continue"
        } else if ph_flag(record, "compactedItems") && !rewritten {
            "wait"
        } else if ph_flag(record, "compactedItems") {
            "drop-compacted"
        } else if ph_flag(record, "recordsOnly") {
            "records"
        } else {
            "import"
        };
        (action, true, action == "wait")
    };
    ph_value_result(serde_json::json!({
        "action": action,
        "providerCovered": ph_flag(record, "providerCovered") || covered,
        "turnWaits": ph_flag(record, "turnWaits") || waits,
        "seen": seen,
        "rewritten": rewritten,
    }))
}

fn ph_op_mark_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let should_mark = ph_flag(record, "providerCovered")
        || ph_flag(record, "retired")
        || ph_text(record, "currentState") == Some("complete");
    if !should_mark {
        return ph_value_result(Value::Null);
    }
    let state = if ph_flag(record, "turnWaits") {
        "active"
    } else {
        "complete"
    };
    ph_value_result(Value::String(state.to_string()))
}

fn ph_op_stored_report_sql() -> Result<Value, String> {
    ph_value_result(Value::String(
        "SELECT 1 AS found FROM projection_thread_messages\n       WHERE thread_id = ? AND turn_id = ? AND author = 'assistant'\n         AND (item_type = 'question_prompt' OR json_array_length(message_json, '$.attachments') > 0)\n       LIMIT 1".to_string(),
    ))
}

fn ph_op_live_turn_id(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    if let Some(live) = ph_text(record, "fragmentLiveTurnId") {
        return ph_value_result(Value::String(live.to_string()));
    }
    if ph_flag(record, "providerClaude")
        && let Some(stored) = ph_text(record, "storedPromptTurnId")
    {
        return ph_value_result(Value::String(stored.to_string()));
    }
    let fallback = ph_text(record, "fragmentTurnId").unwrap_or("").to_string();
    ph_value_result(Value::String(fallback))
}

fn ph_op_page_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let page_indexes = record
        .get("pageIndexes")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let after_index = record
        .get("afterIndex")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let page_limit = record.get("pageLimit").and_then(Value::as_i64).unwrap_or(50);
    let indexes: Vec<i64> = page_indexes.iter().filter_map(Value::as_i64).collect();
    let complete = (indexes.len() as i64) < page_limit;
    let last = indexes.last().copied();
    let repeated = !indexes.is_empty() && last.is_none_or(|value| value <= after_index);
    let item_offset = indexes.first().copied().unwrap_or(after_index + 1);
    let through_item_index = match last {
        Some(value) => Value::from(value),
        None => Value::Null,
    };
    ph_value_result(serde_json::json!({
        "complete": complete,
        "repeated": repeated,
        "itemOffset": item_offset,
        "throughItemIndex": through_item_index,
    }))
}

fn ph_op_partial_record(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "turnId".to_string(),
        Value::String(ph_text(record, "turnId").unwrap_or("").to_string()),
    );
    if let Some(status) = ph_text(record, "status") {
        out.insert("status".to_string(), Value::String(status.to_string()));
    }
    if let Some(started_at) = record.get("startedAt")
        && !started_at.is_null()
    {
        out.insert("startedAt".to_string(), started_at.clone());
    }
    out.insert(
        "itemOffset".to_string(),
        Value::from(record.get("itemOffset").and_then(Value::as_i64).unwrap_or(0)),
    );
    out.insert(
        "baseTime".to_string(),
        record.get("baseTime").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "complete".to_string(),
        Value::Bool(ph_flag(record, "complete")),
    );
    out.insert(
        "messages".to_string(),
        record
            .get("messages")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    ph_value_result(Value::Object(out))
}

fn ph_op_page_messages(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let live_turn_id = ph_text(record, "liveTurnId").unwrap_or("");
    let fragment_turn_id = ph_text(record, "fragmentTurnId").unwrap_or("");
    let messages = record
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let Some(mut entry) = message.as_object().cloned() else {
            return Err(invalid());
        };
        if !ph_flag(&entry, "keep") {
            continue;
        }
        if live_turn_id != fragment_turn_id
            && entry.get("turnId").and_then(Value::as_str) == Some(fragment_turn_id)
        {
            entry.insert(
                "turnId".to_string(),
                Value::String(live_turn_id.to_string()),
            );
        }
        out.push(Value::Object(entry));
    }
    ph_value_result(Value::Array(out))
}

fn ph_op_retired_needs_history_read(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let state = match record.get("state") {
        Some(Value::Null) | None => None,
        Some(Value::String(text)) => Some(text.as_str()),
        _ => return Err(invalid()),
    };
    let updated_at = match record.get("updatedAt") {
        Some(Value::Null) | None => None,
        Some(Value::String(text)) => Some(text.as_str()),
        _ => return Err(invalid()),
    };
    let retired_at = ph_text(record, "retiredAt").ok_or_else(invalid)?;
    let result = match (state, updated_at) {
        (Some("complete"), Some(updated)) => updated < retired_at,
        _ => true,
    };
    ph_value_result(Value::Bool(result))
}

fn ph_op_compaction_step(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let rows = record.get("rows").and_then(Value::as_i64).ok_or_else(invalid)?;
    let bytes = record.get("bytes").and_then(Value::as_i64).ok_or_else(invalid)?;
    let batches = record
        .get("batches")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let after_row_id = record
        .get("afterRowId")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let last_row_id = match record.get("lastRowId") {
        Some(Value::Null) => None,
        Some(value) => Some(value.as_i64().ok_or_else(invalid)?),
        None => return Err(invalid()),
    };
    let batch_rows = record
        .get("batchRows")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let batch_bytes = record
        .get("batchBytes")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    if let Some(last) = last_row_id {
        let next_rows = rows.checked_add(batch_rows).ok_or_else(invalid)?;
        let next_bytes = bytes.checked_add(batch_bytes).ok_or_else(invalid)?;
        let next_batches = batches.checked_add(1).ok_or_else(invalid)?;
        ph_value_result(serde_json::json!({
            "done": false,
            "rows": next_rows,
            "bytes": next_bytes,
            "batches": next_batches,
            "afterRowId": last,
        }))
    } else {
        ph_value_result(serde_json::json!({
            "done": true,
            "rows": rows,
            "bytes": bytes,
            "batches": batches,
            "afterRowId": after_row_id,
        }))
    }
}

fn ph_string_ids(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    match record.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
            .collect(),
        _ => Err(invalid()),
    }
}

fn ph_push_unique(ids: &mut Vec<String>, id: String) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

fn ph_op_stored_turn_query(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let turn_id = ph_text(record, "turnId").ok_or_else(invalid)?;
    let identity_ids = ph_string_ids(record, "identityIds")?;
    let imported_ids = ph_string_ids(record, "importedIds")?;
    let mut ids: Vec<String> = Vec::new();
    ph_push_unique(&mut ids, format!("{turn_id}:assistant"));
    ph_push_unique(&mut ids, format!("{turn_id}:reasoning"));
    for id in identity_ids {
        ph_push_unique(&mut ids, id);
    }
    for id in imported_ids {
        ph_push_unique(&mut ids, id);
    }
    let placeholders = ids
        .iter()
        .map(|_| "?")
        .collect::<Vec<&str>>()
        .join(", ");
    ph_value_result(serde_json::json!({
        "ids": ids,
        "placeholders": placeholders,
    }))
}

fn ph_op_stored_turn_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let decoded = record
        .get("decoded")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut order: Vec<(String, usize)> = Vec::new();
    for (index, message) in decoded.iter().enumerate() {
        let Some(entry) = message.as_object() else {
            continue;
        };
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if let Some(found) = order.iter_mut().find(|(known, _)| known == &id) {
            found.1 = index;
        } else {
            order.push((id, index));
        }
    }
    let indexes: Vec<Value> = order
        .into_iter()
        .map(|(_, index)| Value::from(index))
        .collect();
    ph_value_result(Value::Array(indexes))
}

fn ph_op_turn_messages_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let live_turn_id = ph_text(record, "liveTurnId").ok_or_else(invalid)?;
    let fragment_turn_id = ph_text(record, "fragmentTurnId").ok_or_else(invalid)?;
    let routine = match record.get("routine") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.as_str()),
        _ => return Err(invalid()),
    };
    let provider = ph_text(record, "provider").unwrap_or("");
    let mut shown: Vec<String> = Vec::new();
    match record.get("narrationShown") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            for item in items {
                let key = item.as_str().ok_or_else(invalid)?.to_string();
                if !shown.contains(&key) {
                    shown.push(key);
                }
            }
        }
        _ => return Err(invalid()),
    }
    let messages = record
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut actions: Vec<Value> = Vec::with_capacity(messages.len());
    let mut rewrites: Vec<Value> = Vec::with_capacity(messages.len());
    let mut redacts: Vec<Value> = Vec::with_capacity(messages.len());
    for message in messages {
        let msg = message.as_object().ok_or_else(invalid)?;
        let author = ph_text(msg, "author").unwrap_or("");
        let text = msg.get("text").and_then(Value::as_str).unwrap_or("");
        let action = if let Some(routine_name) = routine {
            let author_assistant = author == "assistant";
            let is_text_answer = message_is_text_answer(msg);
            let is_filler = routine_name == "replied" && is_text_answer && is_filler_answer(text);
            let kept_quiet = kept_quiet_answer(msg, is_text_answer);
            let kept_or_narration = if kept_quiet {
                true
            } else {
                message_is_quiet_narration(msg, provider, &mut shown)
            };
            let is_commentary = message_item_type(msg) == Some("commentary");
            let is_no_update = is_no_update_answer(text);
            kept_routine_action(
                routine_name,
                author_assistant,
                is_text_answer,
                is_filler,
                kept_or_narration,
                is_commentary,
                is_no_update,
            )
        } else {
            "keep"
        };
        let kept = action != "drop";
        let source_turn_matches =
            msg.get("turnId").and_then(Value::as_str) == Some(fragment_turn_id);
        let rewrite = kept && live_turn_id != fragment_turn_id && source_turn_matches;
        let redact = kept && author == "assistant" && !text.is_empty();
        actions.push(Value::String(action.to_string()));
        rewrites.push(Value::Bool(rewrite));
        redacts.push(Value::Bool(redact));
    }
    ph_value_result(serde_json::json!({
        "actions": actions,
        "rewrites": rewrites,
        "redacts": redacts,
        "narrationShown": shown,
    }))
}

fn ph_op_routine_turn_step(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let entries = record
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let quiet_thread = ph_flag(record, "quietTeammateThread");
    let page_limit = record.get("pageLimit").and_then(Value::as_i64).unwrap_or(50);
    let after_index = record.get("afterIndex").and_then(Value::as_i64).unwrap_or(-1);
    let mut flags: Vec<Value> = Vec::with_capacity(entries.len());
    let mut last_index: Option<i64> = None;
    for entry_value in entries {
        let entry = entry_value.as_object().ok_or_else(invalid)?;
        last_index = entry.get("itemIndex").and_then(Value::as_i64);
        let item = entry
            .get("item")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let item_type = ph_text(item, "type").unwrap_or("");
        let has_client_id = item.get("clientId").is_some_and(Value::is_string);
        let user_message = item_type == "userMessage";
        let delivery = if user_message && has_client_id {
            match entry.get("delivery") {
                Some(Value::Object(object)) => Some(object),
                None | Some(Value::Null) => None,
                Some(_) => return Err(invalid()),
            }
        } else {
            None
        };
        let delivery_present = delivery.is_some();
        let sender = delivery
            .and_then(|value| value.get("sender"))
            .and_then(Value::as_object);
        let sender_kind = sender
            .and_then(|value| value.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let sender_agent_id = if sender_kind == "agent" {
            sender
                .and_then(|value| value.get("agentId"))
                .and_then(Value::as_str)
                .unwrap_or("")
        } else {
            ""
        };
        let recipient_agent_id = delivery
            .and_then(|value| value.get("recipientAgentId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let expects_reply_value = delivery.and_then(|value| value.get("expectsReply"));
        let expects_reply_true = expects_reply_value == Some(&Value::Bool(true));
        let expects_reply_not_false = expects_reply_value != Some(&Value::Bool(false));
        let has_reply_to =
            js_truthy(delivery.and_then(|value| value.get("replyToMessageId")));
        let request = delivery_present
            && sender_kind == "agent"
            && sender_agent_id != recipient_agent_id
            && expects_reply_not_false
            && !has_reply_to;
        let answered = ph_flag(entry, "answered");
        let continues = ph_flag(entry, "continues");
        let replied = ph_flag(entry, "replied");
        let routine_quiet = ph_flag(entry, "routineQuiet");
        let follows_up = ph_flag(entry, "followsUp");
        let status_completed = delivery
            .and_then(|value| value.get("status"))
            .and_then(Value::as_str)
            == Some("completed");
        let answered_request = request && status_completed && quiet_thread && answered;
        let continues_quiet_run = delivery_present && quiet_thread && continues;
        let quiet_team_flag = if request {
            answered_request
        } else {
            delivery_present
                && quiet_thread
                && sender_kind == "agent"
                && sender_agent_id != recipient_agent_id
                && !expects_reply_true
                && (!has_reply_to || follows_up)
        };
        let routine_sender_quiet = delivery_present && sender_kind == "routine" && routine_quiet;
        let replied_flag = delivery_present && replied;
        let delivery_completed = status_completed;
        let delivery_error_present = delivery_present
            && delivery
                .and_then(|value| value.get("error"))
                .is_none_or(|value| !value.is_null());
        let text = if item_type == "agentMessage" {
            item.get("text")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
        } else {
            None
        };
        let phase_commentary =
            item.get("phase").and_then(Value::as_str) == Some("commentary");
        let agent_text_present = text.is_some() && !phase_commentary;
        let text_is_no_update = text.is_some_and(is_no_update_answer);
        let text_is_filler = text.is_some_and(is_filler_answer);
        let image_generated = matches!(
            item_type,
            "image_generation_call" | "imageGeneration" | "videoGeneration"
        );
        let no_update_tool_call = is_no_update_tool_call(item);
        flags.push(serde_json::json!({
            "userMessage": user_message,
            "hasClientId": has_client_id,
            "deliveryPresent": delivery_present,
            "continuesQuietRun": continues_quiet_run,
            "quietTeamFlag": quiet_team_flag,
            "routineSenderQuiet": routine_sender_quiet,
            "requestsOnlyComputed": answered_request,
            "repliedFlag": replied_flag,
            "deliveryCompleted": delivery_completed,
            "deliveryErrorPresent": delivery_error_present,
            "agentTextPresent": agent_text_present,
            "textIsNoUpdate": text_is_no_update,
            "textIsFiller": text_is_filler,
            "imageGenerated": image_generated,
            "noUpdateToolCall": no_update_tool_call,
        }));
    }
    let state_input = match record.get("state") {
        None | Some(Value::Null) => Value::Null,
        Some(value) if value.is_object() => value.clone(),
        _ => return Err(invalid()),
    };
    let page_request = serde_json::json!({
        "state": state_input,
        "items": flags,
    });
    let page_result = ph_op_routine_page(&page_request)?;
    let new_state = page_result
        .get("value")
        .cloned()
        .ok_or_else(invalid)?;
    let routine_state = new_state
        .get("routineState")
        .and_then(Value::as_str)
        .unwrap_or("");
    let (action, next_after) = if routine_state == "false" {
        ("none", after_index)
    } else if (entries.len() as i64) < page_limit
        || last_index.is_none_or(|index| index <= after_index)
    {
        ("stop", after_index)
    } else {
        ("continue", last_index.unwrap_or(after_index))
    };
    ph_value_result(serde_json::json!({
        "action": action,
        "state": new_state,
        "afterIndex": next_after,
    }))
}

fn ph_op_routine_answer_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let state = record
        .get("state")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut decision_request = Map::new();
    for key in [
        "needsNoUpdate",
        "noUpdateCalled",
        "failureReported",
        "imageGenerated",
        "requestsOnly",
        "replied",
        "filler",
        "reported",
    ] {
        decision_request.insert(
            key.to_string(),
            state.get(key).cloned().unwrap_or(Value::Bool(false)),
        );
    }
    decision_request.insert(
        "markers".to_string(),
        state.get("markers").cloned().unwrap_or(Value::from(0)),
    );
    decision_request.insert(
        "routine".to_string(),
        Value::Bool(ph_text(state, "routineState") == Some("true")),
    );
    decision_request.insert(
        "storedReport".to_string(),
        Value::Bool(ph_flag(record, "storedReport")),
    );
    ph_op_routine_decision(&Value::Object(decision_request))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "importResumeKey" => pi_op_resume_key(&request),
        "routinePage" => ph_op_routine_page(&request),
        "routineDecision" => ph_op_routine_decision(&request),
        "keptRoutineMessage" => ph_op_kept_routine_message(&request),
        "fragmentRoute" => ph_op_fragment_route(&request),
        "markState" => ph_op_mark_state(&request),
        "storedReportSql" => ph_op_stored_report_sql(),
        "liveTurnId" => ph_op_live_turn_id(&request),
        "pagePlan" => ph_op_page_plan(&request),
        "partialRecord" => ph_op_partial_record(&request),
        "pageMessages" => ph_op_page_messages(&request),
        "retiredNeedsHistoryRead" => ph_op_retired_needs_history_read(&request),
        "compactionStep" => ph_op_compaction_step(&request),
        "storedTurnQuery" => ph_op_stored_turn_query(&request),
        "storedTurnPlan" => ph_op_stored_turn_plan(&request),
        "turnMessagesPlan" => ph_op_turn_messages_plan(&request),
        "routineTurnStep" => ph_op_routine_turn_step(&request),
        "routineAnswerDecision" => ph_op_routine_answer_decision(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_history_import_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_provider_history_import_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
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
