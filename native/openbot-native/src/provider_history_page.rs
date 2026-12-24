use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn text_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn page_decision(input: &Map<String, Value>) -> Option<Value> {
    let page_indexes = input.get("pageIndexes")?.as_array()?;
    let after_index = input.get("afterIndex")?.as_i64()?;
    let page_limit = input.get("pageLimit").and_then(Value::as_i64).unwrap_or(50);
    let indexes: Vec<i64> = page_indexes.iter().filter_map(Value::as_i64).collect();
    let complete = (indexes.len() as i64) < page_limit;
    let last = indexes.last().copied();
    let repeated = !indexes.is_empty() && last.is_none_or(|value| value <= after_index);
    let item_offset = indexes.first().copied().unwrap_or(after_index + 1);
    let mut out = Map::new();
    out.insert("complete".to_string(), Value::Bool(complete));
    out.insert("repeated".to_string(), Value::Bool(repeated));
    out.insert("itemOffset".to_string(), Value::from(item_offset));
    out.insert(
        "throughItemIndex".to_string(),
        last.map_or(Value::Null, Value::from),
    );
    Some(Value::Object(out))
}

fn mark_state(input: &Map<String, Value>) -> Value {
    let should_mark = flag(input, "providerCovered")
        || flag(input, "retired")
        || text_of(input, "currentState") == Some("complete");
    if !should_mark {
        return Value::Null;
    }
    Value::String(if flag(input, "turnWaits") { "active" } else { "complete" }.to_string())
}

fn fragment_route(input: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    if !flag(input, "complete") {
        out.insert("action".to_string(), Value::String("continue".to_string()));
        out.insert("providerCovered".to_string(), Value::Bool(false));
        out.insert("turnWaits".to_string(), Value::Bool(false));
        return Value::Object(out);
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
    out.insert("turnWaits".to_string(), Value::Bool(action == "wait"));
    Value::Object(out)
}

fn routine_accumulate(input: &Map<String, Value>) -> Option<Value> {
    let items = input.get("items")?.as_array()?;
    let mut routine_set = matches!(text_of(input, "routineState"), Some("true" | "false"));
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
        let record = item.as_object()?;
        if flag(record, "userClient") {
            if flag(record, "continuesQuiet") {
                needs_no_update = true;
            }
            if record.get("routineFlag").is_some_and(|v| !v.is_null()) {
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
    Some(Value::Object(out))
}

fn live_turn(input: &Map<String, Value>) -> Value {
    if let Some(live) = text_of(input, "fragmentLiveTurnId") {
        return Value::String(live.to_string());
    }
    if flag(input, "providerClaude")
        && let Some(stored) = text_of(input, "storedPromptTurnId")
    {
        return Value::String(stored.to_string());
    }
    Value::String(text_of(input, "fragmentTurnId").unwrap_or("").to_string())
}

fn turn_rewrite(input: &Map<String, Value>) -> Option<Value> {
    let live_turn_id = text_of(input, "liveTurnId").unwrap_or("");
    let fragment_turn_id = text_of(input, "fragmentTurnId").unwrap_or("");
    let messages = input.get("messages")?.as_array()?;
    let mut out = Vec::with_capacity(messages.len());
    for message in messages {
        let mut record = message.as_object()?.clone();
        if live_turn_id != fragment_turn_id
            && record.get("turnId").and_then(Value::as_str) == Some(fragment_turn_id)
        {
            record.insert("turnId".to_string(), Value::String(live_turn_id.to_string()));
        }
        out.push(Value::Object(record));
    }
    Some(Value::Array(out))
}

fn partial_record(input: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    out.insert(
        "turnId".to_string(),
        Value::String(text_of(input, "turnId").unwrap_or("").to_string()),
    );
    if let Some(status) = text_of(input, "status") {
        out.insert("status".to_string(), Value::String(status.to_string()));
    }
    if let Some(started_at) = input.get("startedAt")
        && !started_at.is_null()
    {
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
    out.insert("complete".to_string(), Value::Bool(flag(input, "complete")));
    out.insert(
        "messages".to_string(),
        input.get("messages").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    Value::Object(out)
}

fn page_messages(input: &Map<String, Value>) -> Option<Value> {
    let live_turn_id = text_of(input, "liveTurnId").unwrap_or("");
    let fragment_turn_id = text_of(input, "fragmentTurnId").unwrap_or("");
    let messages = input.get("messages")?.as_array()?;
    let mut out = Vec::new();
    for message in messages {
        let mut record = message.as_object()?.clone();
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
    Some(Value::Array(out))
}

fn routine_turn_item_flags(record: &Map<String, Value>) -> Option<Value> {
    let items = record.get("items")?.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let entry_in = item.as_object()?;
        let delivery_present = flag(entry_in, "deliveryPresent");
        let continues_quiet = flag(entry_in, "continuesQuietRun");
        let routine_flag = if delivery_present {
            Value::Bool(
                flag(entry_in, "quietTeamFlag") || flag(entry_in, "routineSenderQuiet") || continues_quiet,
            )
        } else {
            Value::Null
        };
        let agent_text_kind = if flag(entry_in, "agentTextPresent") {
            if flag(entry_in, "textIsNoUpdate") {
                Value::String("marker".to_string())
            } else if flag(entry_in, "textIsFiller") {
                Value::String("filler".to_string())
            } else {
                Value::String("reported".to_string())
            }
        } else {
            Value::Null
        };
        let mut entry = Map::new();
        entry.insert(
            "userClient".to_string(),
            Value::Bool(flag(entry_in, "userMessage") && flag(entry_in, "hasClientId")),
        );
        entry.insert("continuesQuiet".to_string(), Value::Bool(continues_quiet));
        entry.insert("routineFlag".to_string(), routine_flag);
        entry.insert(
            "requestsOnlyItem".to_string(),
            Value::Bool(delivery_present && flag(entry_in, "requestsOnlyComputed")),
        );
        entry.insert(
            "repliedItem".to_string(),
            Value::Bool(delivery_present && flag(entry_in, "repliedFlag")),
        );
        entry.insert(
            "failureItem".to_string(),
            Value::Bool(flag(entry_in, "deliveryCompleted") && flag(entry_in, "deliveryErrorPresent")),
        );
        entry.insert("agentTextKind".to_string(), agent_text_kind);
        entry.insert(
            "imageGeneratedItem".to_string(),
            Value::Bool(flag(entry_in, "imageGenerated")),
        );
        entry.insert(
            "noUpdateToolCallItem".to_string(),
            Value::Bool(flag(entry_in, "noUpdateToolCall")),
        );
        out.push(Value::Object(entry));
    }
    Some(Value::String(Value::Array(out).to_string()))
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    let value = match op {
        "providerHistoryStoredReportSqlAll" => Value::String(
            "SELECT 1 AS found FROM projection_thread_messages\n       WHERE thread_id = ? AND turn_id = ? AND author = 'assistant'\n         AND (item_type = 'question_prompt' OR json_array_length(message_json, '$.attachments') > 0)\n       LIMIT 1"
                .to_string(),
        ),
        "providerHistoryPageAll" => page_decision(record.get("input")?.as_object()?)?,
        "providerHistoryPageMessagesAll" => page_messages(record.get("input")?.as_object()?)?,
        "providerHistoryLiveTurnAll" => live_turn(record.get("input")?.as_object()?),
        "providerHistoryPartialAll" => partial_record(record.get("input")?.as_object()?),
        "providerHistoryTurnRewriteAll" => turn_rewrite(record.get("input")?.as_object()?)?,
        "routineTurnItemFlags" => routine_turn_item_flags(record)?,
        "providerHistoryRoutineAll" => routine_accumulate(record.get("input")?.as_object()?)?,
        "providerHistoryFragmentAll" => fragment_route(record.get("input")?.as_object()?),
        "providerHistoryMarkAll" => mark_state(record.get("input")?.as_object()?),
        _ => return None,
    };
    result.insert("value".to_string(), value);
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_provider_history_page_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_fragments_pages_and_routine_flags() {
        let frag = dispatch(&serde_json::json!({
            "op": "providerHistoryFragmentAll",
            "input": { "complete": true, "turnImported": false, "compactedItems": true, "rewrittenHas": false }
        }))
        .unwrap();
        assert_eq!(frag["value"]["action"], "wait");
        assert_eq!(frag["value"]["turnWaits"], true);

        let page = dispatch(&serde_json::json!({
            "op": "providerHistoryPageAll",
            "input": { "pageIndexes": [0, 1, 2], "afterIndex": -1, "pageLimit": 50 }
        }))
        .unwrap();
        assert_eq!(page["value"]["complete"], true);
        assert_eq!(page["value"]["throughItemIndex"], 2);

        let flags = dispatch(&serde_json::json!({
            "op": "routineTurnItemFlags",
            "items": [{ "userMessage": true, "hasClientId": true, "deliveryPresent": true, "quietTeamFlag": true }]
        }))
        .unwrap();
        let parsed: Value = serde_json::from_str(flags["value"].as_str().unwrap()).unwrap();
        assert_eq!(parsed[0]["routineFlag"], true);
    }
}
