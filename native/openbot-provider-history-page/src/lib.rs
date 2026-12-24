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

fn text_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn set_field(record: &mut Map<String, Value>, key: &str, value: Value) {
    record.insert(key.to_string(), value);
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn page_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let page_indexes = input
        .get("pageIndexes")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let after_index = input.get("afterIndex").and_then(Value::as_i64).ok_or_else(invalid)?;
    let page_limit = input.get("pageLimit").and_then(Value::as_i64).unwrap_or(50);
    let indexes: Vec<i64> = page_indexes.iter().filter_map(Value::as_i64).collect();
    let complete = (indexes.len() as i64) < page_limit;
    let last = indexes.last().copied();
    let repeated = !indexes.is_empty() && last.is_none_or(|value| value <= after_index);
    let item_offset = indexes.first().copied().unwrap_or(after_index + 1);
    let mut out = Map::new();
    set_field(&mut out, "complete", Value::Bool(complete));
    set_field(&mut out, "repeated", Value::Bool(repeated));
    set_field(&mut out, "itemOffset", Value::from(item_offset));
    match last {
        Some(value) => set_field(&mut out, "throughItemIndex", Value::from(value)),
        None => set_field(&mut out, "throughItemIndex", Value::Null),
    }
    Ok(Value::Object(out))
}

fn mark_state(input: &Map<String, Value>) -> Result<Value, String> {
    let should_mark = flag(input, "providerCovered")
        || flag(input, "retired")
        || input.get("currentState").and_then(Value::as_str) == Some("complete");
    if !should_mark {
        return Ok(Value::Null);
    }
    let state = if flag(input, "turnWaits") { "active" } else { "complete" };
    Ok(Value::String(state.to_string()))
}

fn fragment_route(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if !flag(input, "complete") {
        out.insert("action".to_string(), Value::String("continue".to_string()));
        out.insert("providerCovered".to_string(), Value::Bool(false));
        out.insert("turnWaits".to_string(), Value::Bool(false));
        return Ok(Value::Object(out));
    }
    out.insert("providerCovered".to_string(), Value::Bool(true));
    let action = if flag(input, "turnImported") {
        "continue"
    } else if flag(input, "compactedItems") && !flag(input, "rewrittenHas") {
        "wait"
    } else if flag(input, "compactedItems") {
        "drop-compacted"
    } else if flag(input, "recordsOnly") {
        "records"
    } else {
        "import"
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert(
        "turnWaits".to_string(),
        Value::Bool(action == "wait"),
    );
    Ok(Value::Object(out))
}

fn routine_accumulate(input: &Map<String, Value>) -> Result<Value, String> {
    let items = input
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut routine_set = matches!(text_of(input, "routineState"), Some("true") | Some("false"));
    let mut routine_value = text_of(input, "routineState") == Some("true");
    let mut requests_only = flag(input, "requestsOnly");
    let mut replied = flag(input, "replied");
    let mut markers = input.get("markers").and_then(Value::as_i64).unwrap_or(0);
    let mut reported = flag(input, "reported");
    let mut filler = flag(input, "filler");
    let mut failure_reported = flag(input, "failureReported");
    let mut image_generated = flag(input, "imageGenerated");
    let mut no_update_called = flag(input, "noUpdateCalled");
    let mut needs_no_update = flag(input, "needsNoUpdate");
    for item in items {
        let Some(record) = item.as_object() else {
            return Err(invalid());
        };
        if flag(record, "userClient") {
            if flag(record, "continuesQuiet") {
                needs_no_update = true;
            }
            if record.get("routineFlag").is_some() {
                routine_set = true;
                routine_value = flag(record, "routineFlag");
            }
            requests_only = requests_only && flag(record, "requestsOnlyItem");
            replied = replied && flag(record, "repliedItem");
            if flag(record, "failureItem") {
                failure_reported = true;
            }
        }
        match text_of(record, "agentTextKind") {
            Some("marker") => markers += 1,
            Some("filler") => filler = true,
            Some("reported") => reported = true,
            _ => {}
        }
        if flag(record, "imageGeneratedItem") {
            image_generated = true;
        }
        if flag(record, "noUpdateToolCallItem") {
            no_update_called = true;
        }
    }
    let mut out = Map::new();
    out.insert(
        "routineState".to_string(),
        Value::String(
            if !routine_set {
                "unset"
            } else if routine_value {
                "true"
            } else {
                "false"
            }
            .to_string(),
        ),
    );
    out.insert("requestsOnly".to_string(), Value::Bool(requests_only));
    out.insert("replied".to_string(), Value::Bool(replied));
    out.insert("markers".to_string(), Value::from(markers));
    out.insert("reported".to_string(), Value::Bool(reported));
    out.insert("filler".to_string(), Value::Bool(filler));
    out.insert("failureReported".to_string(), Value::Bool(failure_reported));
    out.insert("imageGenerated".to_string(), Value::Bool(image_generated));
    out.insert("noUpdateCalled".to_string(), Value::Bool(no_update_called));
    out.insert("needsNoUpdate".to_string(), Value::Bool(needs_no_update));
    Ok(Value::Object(out))
}

fn live_turn(input: &Map<String, Value>) -> Result<Value, String> {
    if let Some(live) = text_of(input, "fragmentLiveTurnId") {
        return Ok(Value::String(live.to_string()));
    }
    if flag(input, "providerClaude")
        && let Some(stored) = text_of(input, "storedPromptTurnId") {
            return Ok(Value::String(stored.to_string()));
        }
    Ok(Value::String(
        text_of(input, "fragmentTurnId").unwrap_or("").to_string(),
    ))
}

fn turn_rewrite(input: &Map<String, Value>) -> Result<Value, String> {
    let live_turn_id = text_of(input, "liveTurnId").unwrap_or("");
    let fragment_turn_id = text_of(input, "fragmentTurnId").unwrap_or("");
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let Some(mut record) = message.as_object().cloned() else {
            return Err(invalid());
        };
        if live_turn_id != fragment_turn_id
            && record.get("turnId").and_then(Value::as_str) == Some(fragment_turn_id)
        {
            record.insert("turnId".to_string(), Value::String(live_turn_id.to_string()));
        }
        out.push(Value::Object(record));
    }
    Ok(Value::Array(out))
}

fn partial_record(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "turnId".to_string(),
        Value::String(text_of(input, "turnId").unwrap_or("").to_string()),
    );
    if let Some(status) = text_of(input, "status") {
        out.insert("status".to_string(), Value::String(status.to_string()));
    }
    if let Some(started_at) = input.get("startedAt")
        && !started_at.is_null() {
            out.insert("startedAt".to_string(), started_at.clone());
        }
    out.insert(
        "itemOffset".to_string(),
        Value::from(input.get("itemOffset").and_then(Value::as_i64).unwrap_or(0)),
    );
    out.insert(
        "baseTime".to_string(),
        input.get("baseTime").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "complete".to_string(),
        Value::Bool(flag(input, "complete")),
    );
    out.insert(
        "messages".to_string(),
        input.get("messages").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    Ok(Value::Object(out))
}

fn page_messages(input: &Map<String, Value>) -> Result<Value, String> {
    let live_turn_id = text_of(input, "liveTurnId").unwrap_or("");
    let fragment_turn_id = text_of(input, "fragmentTurnId").unwrap_or("");
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let Some(mut record) = message.as_object().cloned() else {
            return Err(invalid());
        };
        if !flag(&record, "keep") {
            continue;
        }
        if live_turn_id != fragment_turn_id
            && record.get("turnId").and_then(Value::as_str) == Some(fragment_turn_id)
        {
            record.insert("turnId".to_string(), Value::String(live_turn_id.to_string()));
        }
        out.push(Value::Object(record));
    }
    Ok(Value::Array(out))
}

fn stored_report_sql() -> String {
    "SELECT 1 AS found FROM projection_thread_messages\n       WHERE thread_id = ? AND turn_id = ? AND author = 'assistant'\n         AND (item_type = 'question_prompt' OR json_array_length(message_json, '$.attachments') > 0)\n       LIMIT 1"
        .to_string()
}


fn routine_turn_item_flags(request: &Value) -> Result<Value, String> {
    let items = request
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let flag = |record: &Map<String, Value>, key: &str| record.get(key).and_then(Value::as_bool) == Some(true);
    let mut out: Vec<Value> = Vec::new();
    for item in items {
        let Some(record) = item.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let delivery_present = flag(record, "deliveryPresent");
        let continues_quiet = flag(record, "continuesQuietRun");
        let routine_flag = if delivery_present {
            if flag(record, "quietTeamFlag") || flag(record, "routineSenderQuiet") || continues_quiet {
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        } else {
            Value::Null
        };
        let agent_text_kind = if flag(record, "agentTextPresent") {
            if flag(record, "textIsNoUpdate") {
                "marker"
            } else if flag(record, "textIsFiller") {
                "filler"
            } else {
                "reported"
            }
        } else {
            ""
        };
        let mut entry = Map::new();
        entry.insert(
            "userClient".to_string(),
            Value::Bool(flag(record, "userMessage") && flag(record, "hasClientId")),
        );
        entry.insert("continuesQuiet".to_string(), Value::Bool(continues_quiet));
        entry.insert("routineFlag".to_string(), routine_flag);
        entry.insert(
            "requestsOnlyItem".to_string(),
            Value::Bool(delivery_present && flag(record, "requestsOnlyComputed")),
        );
        entry.insert(
            "repliedItem".to_string(),
            Value::Bool(delivery_present && flag(record, "repliedFlag")),
        );
        entry.insert(
            "failureItem".to_string(),
            Value::Bool(flag(record, "deliveryCompleted") && flag(record, "deliveryErrorPresent")),
        );
        entry.insert(
            "agentTextKind".to_string(),
            if agent_text_kind.is_empty() {
                Value::Null
            } else {
                Value::String(agent_text_kind.to_string())
            },
        );
        entry.insert(
            "imageGeneratedItem".to_string(),
            Value::Bool(flag(record, "imageGenerated")),
        );
        entry.insert(
            "noUpdateToolCallItem".to_string(),
            Value::Bool(flag(record, "noUpdateToolCall")),
        );
        out.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Array(out).to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
"providerHistoryStoredReportSqlAll" => {
            value_result(Value::String(stored_report_sql()))
        }
        "providerHistoryPageAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(page_decision(input)?)
        }
"providerHistoryPageMessagesAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(page_messages(input)?)
        }
        "providerHistoryLiveTurnAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(live_turn(input)?)
        }
        "providerHistoryPartialAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(partial_record(input)?)
        }
        "providerHistoryTurnRewriteAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(turn_rewrite(input)?)
        }
        "routineTurnItemFlags" => routine_turn_item_flags(&request),
        "providerHistoryRoutineAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(routine_accumulate(input)?)
        }
        "providerHistoryFragmentAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(fragment_route(input)?)
        }
        "providerHistoryMarkAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(mark_state(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_history_page_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_history_page_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
