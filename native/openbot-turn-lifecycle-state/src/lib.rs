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

fn gave_up_entries(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let turn_id = text_of(input, "turnId").ok_or_else(invalid)?.to_string();
    let attempts = input.get("attempts").and_then(Value::as_i64).ok_or_else(invalid)?;
    let limit = input.get("limit").and_then(Value::as_i64).unwrap_or(64);
    let mut pairs: Vec<(String, i64)> = Vec::new();
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let Some(id) = pair[0].as_str() else {
            return Err(invalid());
        };
        let Some(value) = pair[1].as_i64() else {
            return Err(invalid());
        };
        pairs.push((id.to_string(), value));
    }
    pairs.retain(|(id, _)| id != &turn_id);
    pairs.push((turn_id, attempts));
    while pairs.len() as i64 > limit && !pairs.is_empty() {
        pairs.remove(0);
    }
    let out: Vec<Value> = pairs
        .into_iter()
        .map(|(id, value)| Value::Array(vec![Value::String(id), Value::from(value)]))
        .collect();
    Ok(Value::Array(out))
}

fn keep_stop_note(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if flag(input, "turnStopped") {
        set_field(&mut out, "action", Value::String("delete".to_string()));
        return Ok(Value::Object(out));
    }
    let stop = text_of(input, "stop");
    let status = text_of(input, "status").unwrap_or("");
    let keep = stop.is_some()
        && (status != "completed" || stop == Some("quiet"))
        && !flag(input, "isRoutineSession");
    if keep {
        set_field(&mut out, "action", Value::String("set".to_string()));
        set_field(
            &mut out,
            "stop",
            Value::String(stop.unwrap_or("").to_string()),
        );
    } else {
        set_field(&mut out, "action", Value::String("none".to_string()));
    }
    Ok(Value::Object(out))
}

fn clear_stop_note(input: &Map<String, Value>) -> Result<Value, String> {
    let clear = flag(input, "hasSent") && flag(input, "sameNote");
    Ok(Value::Bool(clear))
}

fn keep_turn_timing(input: &Map<String, Value>) -> Result<Value, String> {
    let number_or_null = |key: &str| -> Value {
        input.get(key).cloned().unwrap_or(Value::Null)
    };
    let started_at = input.get("startedAt").and_then(Value::as_i64).ok_or_else(invalid)?;
    let picked_at = input.get("pickedAt").and_then(Value::as_i64);
    let sent_at = input.get("sentAt").and_then(Value::as_i64);
    let first_output_at = input.get("firstOutputAt").and_then(Value::as_i64);
    let queue_wait = match (picked_at, sent_at) {
        (Some(picked), Some(sent)) => Value::from((picked - sent).max(0)),
        _ => Value::Null,
    };
    let start_ms = match picked_at {
        Some(picked) => Value::from((started_at - picked).max(0)),
        None => Value::Null,
    };
    let first_output = match first_output_at {
        Some(first) => Value::from(first - started_at),
        None => Value::Null,
    };
    let mut out = Map::new();
    set_field(&mut out, "contextTokens", number_or_null("contextTokens"));
    set_field(
        &mut out,
        "contextWindowTokens",
        number_or_null("contextWindowTokens"),
    );
    set_field(
        &mut out,
        "compacted",
        Value::Bool(flag(input, "compacted")),
    );
    set_field(&mut out, "queueWaitMs", queue_wait);
    set_field(&mut out, "startMs", start_ms);
    set_field(&mut out, "providerStartMs", number_or_null("providerStartMs"));
    set_field(&mut out, "firstOutputMs", first_output);
    Ok(Value::Object(out))
}

fn earliest_started(input: &Map<String, Value>) -> Result<Value, String> {
    let started = input
        .get("startedAts")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut earliest: Option<i64> = None;
    for value in started {
        if let Some(number) = value.as_i64() {
            earliest = Some(match earliest {
                None => number,
                Some(current) => current.min(number),
            });
        }
    }
    match earliest {
        Some(value) => Ok(Value::from(value)),
        None => Ok(Value::Null),
    }
}

fn plan_continues(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = if input.get("deliveriesCount").and_then(Value::as_i64).unwrap_or(0) == 0
        || !flag(input, "limitPositive")
        || !flag(input, "allEligible")
        || !flag(input, "mayContinue")
    {
        "no"
    } else if flag(input, "waitsForUser") {
        "only"
    } else {
        "allowed"
    };
    Ok(Value::String(mode.to_string()))
}

fn answers_user(input: &Map<String, Value>) -> Result<Value, String> {
    let answers = text_of(input, "outcome") == Some("completed")
        && flag(input, "firstSenderAgent")
        && !flag(input, "awaitsTeammate")
        && flag(input, "hasUserRequest");
    Ok(Value::Bool(answers))
}

fn user_request_common(input: &Map<String, Value>) -> Result<Value, String> {
    let origins = input
        .get("originDeliveryIds")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let first = origins.first().and_then(Value::as_str);
    let common = match first {
        Some(id) if origins.iter().all(|origin| origin.as_str() == Some(id)) => Some(id.to_string()),
        _ => None,
    };
    match common {
        Some(id) => Ok(Value::String(id)),
        None => Ok(Value::Null),
    }
}

fn may_continue(input: &Map<String, Value>) -> Result<Value, String> {
    let allowed = !flag(input, "turnStopped")
        && !flag(input, "hasOpenWait")
        && !flag(input, "hasAttention")
        && input.get("laneQueuedCount").and_then(Value::as_i64).unwrap_or(1) == 0;
    Ok(Value::Bool(allowed))
}

fn chat_lines(messages: &[Value], context_limit: usize) -> Vec<Value> {
    let kept: Vec<&Value> = messages
        .iter()
        .filter(|message| {
            message
                .as_object()
                .and_then(|record| record.get("keep"))
                .and_then(Value::as_bool)
                == Some(true)
        })
        .collect();
    let skip = kept.len().saturating_sub(context_limit);
    kept.iter()
        .skip(skip)
        .map(|message| {
            let record = message.as_object().cloned().unwrap_or_default();
            let mut line = Map::new();
            line.insert(
                "author".to_string(),
                record.get("author").cloned().unwrap_or(Value::String("user".to_string())),
            );
            line.insert(
                "text".to_string(),
                record.get("text").cloned().unwrap_or(Value::Null),
            );
            Value::Object(line)
        })
        .collect()
}

fn synthesize_finish_input(input: &Map<String, Value>) -> Result<Option<Map<String, Value>>, String> {
    if input.contains_key("messages") {
        return Ok(None);
    }
    let raw_messages = input.get("rawMessages").and_then(Value::as_array).ok_or_else(invalid)?;
    let texts: Vec<String> = input
        .get("texts")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let completed_forms: Vec<Value> = input
        .get("completedForms")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let routine_ids: std::collections::HashSet<String> = input
        .get("routineDeliveryIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let mut out = input.clone();
    let mut lines: Vec<Value> = Vec::new();
    for (index, message) in raw_messages.iter().enumerate() {
        let Some(record) = message.as_object() else {
            return Err(invalid());
        };
        let delivery_id = record
            .get("delivery")
            .and_then(|delivery| delivery.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let author_raw = record.get("author").and_then(Value::as_str).unwrap_or("");
        let author = if delivery_id.as_ref().is_some_and(|id| routine_ids.contains(id)) {
            "routine run"
        } else {
            author_raw
        };
        let raw_text = record.get("text").and_then(Value::as_str).unwrap_or("");
        let item_type = record.get("itemType").and_then(Value::as_str).unwrap_or("");
        let keep = !raw_text.trim().is_empty()
            && (author_raw == "user" || (author_raw == "assistant" && item_type != "commentary"));
        let mut line = Map::new();
        line.insert("author".to_string(), Value::String(author.to_string()));
        line.insert("keep".to_string(), Value::Bool(keep));
        line.insert(
            "text".to_string(),
            Value::String(texts.get(index).cloned().unwrap_or_default()),
        );
        line.insert(
            "deliveryId".to_string(),
            delivery_id.map_or(Value::Null, Value::String),
        );
        line.insert(
            "turnId".to_string(),
            record.get("turnId").cloned().unwrap_or(Value::Null),
        );
        line.insert(
            "completedForm".to_string(),
            completed_forms.get(index).cloned().unwrap_or(Value::Null),
        );
        lines.push(Value::Object(line));
    }
    out.insert("messages".to_string(), Value::Array(lines));
    let mut candidates: Vec<Value> = Vec::new();
    if let Some(ids) = input.get("earlierTurnIds").and_then(Value::as_array) {
        for id_value in ids {
            let Some(id) = id_value.as_str() else {
                continue;
            };
            let found = raw_messages.iter().enumerate().rev().find(|(_, message)| {
                message.get("turnId").and_then(Value::as_str) == Some(id)
                    && message.get("author").and_then(Value::as_str) == Some("assistant")
                    && !matches!(
                        message.get("itemType").and_then(Value::as_str),
                        Some("commentary" | "question_prompt" | "plan" | "subagents" | "routine_quiet_answer")
                    )
                    && !message.get("text").and_then(Value::as_str).unwrap_or("").trim().is_empty()
            });
            if let Some((index, _)) = found {
                candidates.push(serde_json::json!({
                    "turnId": id,
                    "index": index,
                    "text": texts.get(index).cloned().unwrap_or_default(),
                }));
            }
        }
    }
    out.insert("earlierCandidates".to_string(), Value::Array(candidates));
    Ok(Some(out))
}

fn finish_check_input(input: &Map<String, Value>) -> Result<Value, String> {
    let synthesized = synthesize_finish_input(input)?;
    let owned;
    let input = if let Some(map) = &synthesized {
        owned = map;
        owned
    } else {
        input
    };
    let texts_of = |key: &str| -> Vec<String> {
        input
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    };
    let origin_texts = texts_of("originTexts");
    let delivery_texts = texts_of("deliveryTexts");
    let linked = !origin_texts.is_empty();
    let request: Vec<String> = if linked {
        origin_texts.clone()
    } else {
        delivery_texts.clone()
    };
    let mut out = Map::new();
    if request.is_empty() {
        out.insert("skip".to_string(), Value::Bool(true));
        return Ok(Value::Object(out));
    }
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let delivery_ids: Vec<String> = texts_of("deliveryIds");
    let index_of = |ids: &[String]| -> i64 {
        for (index, message) in messages.iter().enumerate() {
            let Some(record) = message.as_object() else {
                continue;
            };
            if let Some(delivery_id) = record.get("deliveryId").and_then(Value::as_str)
                && ids.iter().any(|id| id == delivery_id) {
                    return index as i64;
                }
        }
        -1
    };
    let reply_index = index_of(&delivery_ids);
    let origin_id = text_of(input, "originDeliveryId").map(str::to_string);
    let request_index = if linked
        && let Some(origin) = &origin_id
    {
        index_of(std::slice::from_ref(origin))
    } else {
        reply_index
    };
    let context_limit = input.get("contextLimit").and_then(Value::as_i64).unwrap_or(6).max(0) as usize;
    let slice_of = |from: i64, to: Option<i64>| -> Vec<Value> {
        let start = if from < 0 { 0 } else { from as usize };
        let end = match to {
            Some(value) if value >= 0 => (value as usize).min(messages.len()),
            _ => messages.len(),
        };
        if start >= end {
            Vec::new()
        } else {
            messages[start..end].to_vec()
        }
    };
    let context_source = if request_index < 0 {
        Vec::new()
    } else {
        slice_of(0, Some(request_index))
    };
    let context = chat_lines(&context_source, context_limit);
    let later = if linked {
        let later_end = if reply_index < 0 { None } else { Some(reply_index) };
        chat_lines(&slice_of(request_index + 1, later_end), context_limit)
    } else {
        Vec::new()
    };
    let turn_id = text_of(input, "turnId").unwrap_or("");
    let mut earlier_turn_ids: Vec<String> = Vec::new();
    for id in texts_of("planContinuationTurnIds") {
        if id != turn_id && !earlier_turn_ids.contains(&id) {
            earlier_turn_ids.push(id);
        }
    }
    let candidates = input
        .get("earlierCandidates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut earlier_pairs: Vec<(i64, String)> = Vec::new();
    for candidate in candidates {
        let Some(record) = candidate.as_object() else {
            continue;
        };
        let candidate_turn = record.get("turnId").and_then(Value::as_str).unwrap_or("");
        let candidate_text = record.get("text").and_then(Value::as_str).unwrap_or("");
        let candidate_index = record.get("index").and_then(Value::as_i64).unwrap_or(0);
        if earlier_turn_ids.iter().any(|id| id == candidate_turn) && !candidate_text.trim().is_empty() {
            earlier_pairs.push((candidate_index, candidate_text.to_string()));
        }
    }
    earlier_pairs.sort_by_key(|(index, _)| *index);
    let earlier_answers: Vec<Value> = earlier_pairs
        .into_iter()
        .map(|(_, text)| Value::String(text))
        .collect();
    let mut request_turn_ids = earlier_turn_ids.clone();
    request_turn_ids.push(turn_id.to_string());
    let mut completed_forms: Vec<Value> = Vec::new();
    for message in &messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        let message_turn = record.get("turnId").and_then(Value::as_str).unwrap_or("");
        if request_turn_ids.iter().any(|id| id == message_turn)
            && let Some(form) = record.get("completedForm")
                && !form.is_null() {
                    completed_forms.push(form.clone());
                }
    }
    out.insert("skip".to_string(), Value::Bool(false));
    out.insert(
        "request".to_string(),
        Value::Array(request.into_iter().map(Value::String).collect()),
    );
    if flag(input, "requestFromUser") {
        out.insert("requestFromUser".to_string(), Value::Bool(true));
    }
    if linked && !delivery_texts.is_empty() {
        out.insert(
            "replies".to_string(),
            Value::Array(delivery_texts.into_iter().map(Value::String).collect()),
        );
    }
    if !later.is_empty() {
        out.insert("later".to_string(), Value::Array(later));
    }
    out.insert("context".to_string(), Value::Array(context));
    out.insert("steps".to_string(), input.get("steps").cloned().unwrap_or(Value::Null));
    out.insert("plan".to_string(), input.get("plan").cloned().unwrap_or(Value::Null));
    out.insert(
        "answer".to_string(),
        Value::String(text_of(input, "answer").unwrap_or("").to_string()),
    );
    if !earlier_answers.is_empty() {
        out.insert("earlierAnswers".to_string(), Value::Array(earlier_answers));
    }
    let earlier_gaps = texts_of("earlierGaps");
    if !earlier_gaps.is_empty() {
        out.insert(
            "earlierGaps".to_string(),
            Value::Array(earlier_gaps.into_iter().map(Value::String).collect()),
        );
    }
    if !completed_forms.is_empty() {
        out.insert("completedForms".to_string(), Value::Array(completed_forms));
    }
    out.insert(
        "continuations".to_string(),
        Value::from(input.get("continuations").and_then(Value::as_i64).unwrap_or(0)),
    );
    if flag(input, "awaitsTeammate") {
        out.insert("awaitsTeammate".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(out))
}

fn finish_result(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if !flag(input, "resultPresent") || !flag(input, "mayContinue") {
        out.insert("action".to_string(), Value::String("null".to_string()));
        out.insert("logRoutineOnly".to_string(), Value::Bool(false));
        return Ok(Value::Object(out));
    }
    let gap = text_of(input, "gapText");
    let suppress = gap.is_some() && flag(input, "userTurn") && flag(input, "gapIsRoutineOnlyTool");
    out.insert(
        "action".to_string(),
        Value::String(if suppress { "null" } else { "gap" }.to_string()),
    );
    out.insert("logRoutineOnly".to_string(), Value::Bool(suppress));
    match gap {
        Some(text) => {
            out.insert("gap".to_string(), Value::String(text.to_string()));
        }
        None => {
            out.insert("gap".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(out))
}

fn started_task(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Bool(flag(input, "hasRunningTurn")))
}

fn take_timing(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let turn_id = text_of(input, "turnId").ok_or_else(invalid)?;
    let mut found: Option<Value> = None;
    let mut remaining: Vec<Value> = Vec::new();
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let Some(id) = pair[0].as_str() else {
            return Err(invalid());
        };
        if id == turn_id && found.is_none() {
            found = Some(pair[1].clone());
        } else {
            remaining.push(entry.clone());
        }
    }
    let mut out = Map::new();
    out.insert("value".to_string(), found.unwrap_or(Value::Null));
    out.insert("entries".to_string(), Value::Array(remaining));
    Ok(Value::Object(out))
}

fn task_runs(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "taskOpen") {
        return Ok(Value::Bool(false));
    }
    if flag(input, "taskReporting") {
        return Ok(Value::Bool(true));
    }
    let matches = input
        .get("threadTaskMatches")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Bool(matches.iter().any(|value| value.as_bool() == Some(true))))
}

fn lane_for(input: &Map<String, Value>) -> Result<Value, String> {
    if let Some(task_id) = text_of(input, "taskId") {
        return Ok(Value::String(task_id.to_string()));
    }
    if let Some(channel_lane) = text_of(input, "channelLaneValue") {
        return Ok(Value::String(channel_lane.to_string()));
    }
    if flag(input, "inMessagingLane") {
        return Ok(Value::String(
            text_of(input, "messagingLane").unwrap_or("").to_string(),
        ));
    }
    Ok(Value::Null)
}

fn deliveries_starting(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let ids = input
        .get("deliveryIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let start = input.get("start").cloned().unwrap_or(Value::Null);
    let limit = input.get("limit").and_then(Value::as_i64).unwrap_or(64);
    let mut pairs: Vec<Value> = Vec::new();
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let Some(id) = pair[0].as_str() else {
            return Err(invalid());
        };
        pairs.push(Value::Array(vec![Value::String(id.to_string()), pair[1].clone()]));
    }
    for id in &ids {
        let Some(text) = id.as_str() else {
            return Err(invalid());
        };
        pairs.retain(|pair| pair.as_array().and_then(|items| items.first()).and_then(Value::as_str) != Some(text));
        pairs.push(Value::Array(vec![Value::String(text.to_string()), start.clone()]));
        while pairs.len() as i64 > limit && !pairs.is_empty() {
            pairs.remove(0);
        }
    }
    Ok(Value::Array(pairs))
}

fn show_command_wait(input: &Map<String, Value>) -> Result<Value, String> {
    let shown = flag(input, "shown");
    let should_emit = flag(input, "alreadyShown") != shown;
    let mut out = Map::new();
    out.insert("shouldEmit".to_string(), Value::Bool(should_emit));
    Ok(Value::Object(out))
}

fn open_steps(input: &Map<String, Value>) -> Result<Value, String> {
    let steps = input
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let earlier: Vec<String> = input
        .get("earlierStepKeys")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for step in steps {
        let Some(record) = step.as_object() else {
            return Err(invalid());
        };
        if record.get("status").and_then(Value::as_str) == Some("completed") {
            continue;
        }
        let key = serde_json::to_string(&Value::Array(vec![
            record.get("text").cloned().unwrap_or(Value::Null),
            record.get("status").cloned().unwrap_or(Value::Null),
        ]))
        .map_err(|_| invalid())?;
        if earlier.iter().any(|seen| seen == &key) {
            continue;
        }
        out.push(step.clone());
    }
    Ok(Value::Array(out))
}

fn stop_note(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let thread_id = text_of(input, "threadId").unwrap_or("");
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        if pair[0].as_str() == Some(thread_id) {
            return Ok(pair[1].clone());
        }
    }
    Ok(Value::Null)
}

fn consume_handoff(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let thread_id = text_of(input, "threadId").unwrap_or("");
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        if pair[0].as_str() == Some(thread_id) {
            return Ok(pair[1].clone());
        }
    }
    Ok(Value::Null)
}

fn forget_ended(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let turn_id = text_of(input, "turnId").unwrap_or("");
    let mut out: Vec<Value> = Vec::new();
    for entry in entries {
        let Some(text) = entry.as_str() else {
            return Err(invalid());
        };
        if text != turn_id {
            out.push(Value::String(text.to_string()));
        }
    }
    Ok(Value::Array(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "finishResultAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(finish_result(input)?)
        }
        "finishCheckInputAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(finish_check_input(input)?)
        }
        "turnLifecycleStateAll" => {
            let field = request.get("field").and_then(Value::as_str).ok_or_else(invalid)?;
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            match field {
                "gaveUpEntries" => value_result(gave_up_entries(input)?),
                "keepStopNote" => value_result(keep_stop_note(input)?),
                "clearStopNote" => value_result(clear_stop_note(input)?),
                "keepTurnTiming" => value_result(keep_turn_timing(input)?),
                "finishCheckInput" => value_result(finish_check_input(input)?),
                "finishResult" => value_result(finish_result(input)?),
                "deliveriesStarting" => value_result(deliveries_starting(input)?),
"forgetEnded" => value_result(forget_ended(input)?),
                "takeTiming" => value_result(take_timing(input)?),
                "taskRuns" => value_result(task_runs(input)?),
                "laneFor" => value_result(lane_for(input)?),
"openSteps" => value_result(open_steps(input)?),
"consumeHandoff" => value_result(consume_handoff(input)?),
                "stopNote" => value_result(stop_note(input)?),
                "showCommandWait" => value_result(show_command_wait(input)?),
                "startedTask" => value_result(started_task(input)?),
                "mayContinue" => value_result(may_continue(input)?),
                "planContinues" => value_result(plan_continues(input)?),
                "answersUser" => value_result(answers_user(input)?),
                "userRequestCommon" => value_result(user_request_common(input)?),
                "earliestStarted" => value_result(earliest_started(input)?),
                _ => Err(invalid()),
            }
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_turn_lifecycle_state_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_turn_lifecycle_state_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
