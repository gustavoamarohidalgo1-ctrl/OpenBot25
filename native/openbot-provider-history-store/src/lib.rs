use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

pub mod page;
pub mod staging;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn document_reply(value: &Value) -> Result<Value, String> {
    let text = staging::encode_js_json(value)?;
    let mut result = Map::new();
    result.insert("json".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn number_result(value: f64) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Number::from_f64(value)
            .map_or(Value::Null, Value::Number),
    );
    Ok(Value::Object(result))
}

fn req_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn bounded_limit(value: Option<f64>) -> f64 {
    match value {
        Some(value) if value.is_finite() => value.floor().clamp(1.0, 500.0),
        _ => 50.0,
    }
}

fn merge_stored_item(parsed: &Value, decoded: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let decoded_type = decoded.get("type").cloned().ok_or_else(invalid)?;
    out.insert("type".to_string(), decoded_type);
    if let Some(record) = parsed.as_object() {
        for (key, value) in record {
            out.insert(key.clone(), value.clone());
        }
    }
    for (key, value) in decoded {
        out.insert(key.clone(), value.clone());
    }
    Ok(out)
}

fn merged_item(previous: &Map<String, Value>, next: &Map<String, Value>) -> Map<String, Value> {
    let mut out = previous.clone();
    for (key, value) in next {
        out.insert(key.clone(), value.clone());
    }
    let previous_text = previous.get("text").and_then(Value::as_str);
    let next_text = next.get("text").and_then(Value::as_str);
    if let (Some(previous_text), Some(next_text)) = (previous_text, next_text) {
        let text = if next_text.starts_with(previous_text) {
            next_text.to_string()
        } else if previous_text.starts_with(next_text) || previous_text.ends_with(next_text) {
            previous_text.to_string()
        } else {
            format!("{previous_text}{next_text}")
        };
        out.insert("text".to_string(), Value::String(text));
    }
    out
}

fn history_fragment_op(request: &Value) -> Result<Value, String> {
    let fragment = request.get("fragment").and_then(Value::as_object).ok_or_else(invalid)?;
    let turn_id = match fragment.get("turnId") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let complete = match fragment.get("complete") {
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid()),
    };
    let item_offset = match fragment.get("itemOffset") {
        Some(Value::Number(value)) => Some(Value::Number(value.clone())),
        Some(Value::Null) | None => None,
        _ => return Err(invalid()),
    };
    let started_at = match fragment.get("startedAt") {
        Some(Value::Number(value)) => Some(Value::Number(value.clone())),
        Some(Value::Null) | None => None,
        _ => return Err(invalid()),
    };
    let status = match fragment.get("status") {
        Some(Value::String(text)) => Some(Value::String(text.clone())),
        Some(Value::Null) | None => None,
        _ => return Err(invalid()),
    };
    let items = match fragment.get("items") {
        Some(Value::Array(values)) => values,
        _ => return Err(invalid()),
    };
    let mut mapped_items = Vec::with_capacity(items.len());
    for item in items {
        let record = item.as_object().ok_or_else(invalid)?;
        let kind = match record.get("type") {
            Some(Value::String(text)) => Value::String(text.clone()),
            _ => return Err(invalid()),
        };
        let mut entry = Map::new();
        if let Some(id) = record.get("id").filter(|value| !value.is_null()) {
            entry.insert("id".to_string(), id.clone());
        }
        entry.insert("kind".to_string(), kind);
        entry.insert(
            "json".to_string(),
            Value::String(staging::encode_js_json(item)?),
        );
        mapped_items.push(Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert("turnId".to_string(), Value::String(turn_id));
    if let Some(value) = status {
        out.insert("status".to_string(), value);
    }
    if let Some(value) = started_at {
        out.insert("startedAt".to_string(), value);
    }
    out.insert("complete".to_string(), Value::Bool(complete));
    if let Some(value) = item_offset {
        out.insert("itemOffset".to_string(), value);
    }
    out.insert("items".to_string(), Value::Array(mapped_items));
    document_reply(&Value::Object(out))
}

fn plan_fragment_document_op(request: Value) -> Result<Value, String> {
    let plan = staging::plan_fragment(request)?;
    let fields = plan.as_object().ok_or_else(invalid)?;
    let mut ordered = Map::new();
    for key in ["state", "changed", "turnImported", "rewroteItems", "writes"] {
        ordered.insert(key.to_string(), fields.get(key).cloned().ok_or_else(invalid)?);
    }
    document_reply(&Value::Object(ordered))
}

fn merge_fragment_item_op(request: &Value) -> Result<Value, String> {
    let previous = field_str(request, "previous").ok_or_else(invalid)?;
    let incoming = field_str(request, "incoming").ok_or_else(invalid)?;
    let item = staging::merge(previous, incoming)?;
    let text = match item {
        None => incoming.to_string(),
        Some(merged) => {
            if merged.get("type").and_then(Value::as_str).is_none() {
                return Err(invalid());
            }
            staging::encode_js_json(&Value::Object(merged))?
        }
    };
    string_result(text)
}

fn merge_history_item_document_op(request: &Value) -> Result<Value, String> {
    let next = request
        .get("next")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let merged = if field_bool(request, "previousOk").unwrap_or(false) {
        let previous = request
            .get("previous")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        merged_item(previous, next)
    } else {
        next.clone()
    };
    let item_type = merged.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
    let mut ordered = Map::new();
    ordered.insert("type".to_string(), Value::String(item_type.to_string()));
    for (key, value) in &merged {
        if key != "type" {
            ordered.insert(key.clone(), value.clone());
        }
    }
    document_reply(&Value::Object(ordered))
}

fn ph_op_decode_stored(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let decoded = record.get("decoded").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "type".to_string(),
        decoded.get("type").cloned().unwrap_or(Value::Null),
    );
    if let Some(stored) = record.get("value").and_then(Value::as_object) {
        for (key, entry) in stored.iter() {
            out.insert(key.clone(), entry.clone());
        }
    }
    for (key, entry) in decoded.iter() {
        out.insert(key.clone(), entry.clone());
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "planFragment" => staging::plan_fragment(request),
        "planFragmentDocument" => plan_fragment_document_op(request),
        "historyFragment" => history_fragment_op(&request),
        "mergeFragmentItem" => {
            let previous = field_str(&request, "previous").ok_or_else(invalid)?;
            let incoming = field_str(&request, "incoming").ok_or_else(invalid)?;
            let item = staging::merge(previous, incoming)?;
            let mut result = Map::new();
            result.insert("item".to_owned(), item.map_or(Value::Null, Value::Object));
            Ok(Value::Object(result))
        }
        "mergeFragmentItemDocument" => merge_fragment_item_op(&request),
        "turnQuery" => staging::turn_query(&request),
        "itemQuery" => staging::item_query(&request),
        "decodeStoredThreadItem" => ph_op_decode_stored(&request),
        "storedTurnMessages" => {
            let turn_id = request.get("turnId").and_then(Value::as_str).unwrap_or("").to_string();
            let identity_ids: Vec<String> = request
                .get("identityIds")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let imported_ids: Vec<String> = request
                .get("importedIds")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let decoded = request.get("decoded").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut ids: Vec<String> = Vec::new();
            let push_unique = |ids: &mut Vec<String>, id: String| {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            };
            push_unique(&mut ids, format!("{turn_id}:assistant"));
            push_unique(&mut ids, format!("{turn_id}:reasoning"));
            for id in identity_ids {
                push_unique(&mut ids, id);
            }
            for id in imported_ids {
                push_unique(&mut ids, id);
            }
            let mut messages: Vec<(String, Value)> = Vec::new();
            for message_value in &decoded {
                let Some(message) = message_value.as_object() else {
                    continue;
                };
                let id = message.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                if let Some(entry) = messages.iter_mut().find(|(known, _)| known == &id) {
                    entry.1 = Value::Object(message.clone());
                } else {
                    messages.push((id, Value::Object(message.clone())));
                }
            }
            let rendered = serde_json::json!({
                "ids": ids,
                "messages": messages.into_iter().map(|(_, value)| value).collect::<Vec<Value>>(),
            });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "agentRowChanged" => {
            let has_stored = request.get("hasStored").and_then(Value::as_bool).unwrap_or(false);
            if !has_stored {
                let mut result = Map::new();
                result.insert("value".to_string(), Value::Bool(true));
                return Ok(Value::Object(result));
            }
            let stored_sort = request.get("storedSortOrder").and_then(Value::as_f64);
            let index = request.get("index").and_then(Value::as_f64).ok_or_else(invalid)?;
            let stored_json = request.get("storedJson").and_then(Value::as_str);
            let json = request.get("json").and_then(Value::as_str).ok_or_else(invalid)?;
            let changed = stored_sort != Some(index) || stored_json != Some(json);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(changed));
            Ok(Value::Object(result))
        }
        "staleAgentIds" => {
            let stored_ids = request
                .get("storedIds")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let kept_ids = request
                .get("keptIds")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let kept: Vec<&str> = kept_ids.iter().filter_map(Value::as_str).collect();
            let stale: Vec<Value> = stored_ids
                .iter()
                .filter(|id| id.as_str().is_some_and(|name| !kept.contains(&name)))
                .cloned()
                .collect();
            let mut result = Map::new();
            result.insert("ids".to_string(), Value::Array(stale));
            Ok(Value::Object(result))
        }
        "distinctAggregateTypesSql" => {
            let mut result = Map::new();
            result.insert(
                "sql".to_string(),
                Value::String(
                    "WITH RECURSIVE types(t) AS (\n           SELECT MIN(aggregate_type) FROM orchestration_events\n           UNION ALL\n           SELECT (SELECT MIN(aggregate_type) FROM orchestration_events WHERE aggregate_type > t)\n           FROM types WHERE t IS NOT NULL\n         )\n         SELECT t AS aggregate_type FROM types WHERE t IS NOT NULL"
                        .to_string(),
                ),
            );
            Ok(Value::Object(result))
        }
        "pruneRosterSql" => {
            let match_older = "\n    aggregate_type = 'agents' AND aggregate_id = 'agents' AND sequence < ?\n      AND event_type <> 'agent.model-changed'";
            let mut result = Map::new();
            result.insert(
                "selectSql".to_string(),
                Value::String(format!("SELECT command_id FROM orchestration_events WHERE {match_older}")),
            );
            result.insert(
                "deleteSql".to_string(),
                Value::String(format!("DELETE FROM orchestration_events WHERE {match_older}")),
            );
            Ok(Value::Object(result))
        }
        "compactedItemJson" => {
            let item_json = field_str(&request, "itemJson").ok_or_else(invalid)?;
            string_result(staging::digest(item_json))
        }
        "isCompactedItemJson" => {
            let item_json = field_str(&request, "itemJson").ok_or_else(invalid)?;
            bool_result(staging::is_compacted(item_json))
        }
        "boundedLimit" => number_result(bounded_limit(field_num(&request, "value"))),
        "turnPage" => page::turns(request["rows"].as_array().ok_or_else(invalid)?,field_num(&request,"limit")),
        "stagedItems" => page::items(request["rows"].as_array().ok_or_else(invalid)?),
        "mergeHistoryItem" => {
            let next = request
                .get("next")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let merged = if field_bool(&request, "previousOk").unwrap_or(false) {
                let previous = request
                    .get("previous")
                    .and_then(Value::as_object)
                    .ok_or_else(invalid)?;
                merged_item(previous, next)
            } else {
                next.clone()
            };
            let mut result = Map::new();
            result.insert("item".to_string(), Value::Object(merged));
            Ok(Value::Object(result))
        }
        "mergeHistoryItemDocument" => merge_history_item_document_op(&request),
        "unclaimedThreads" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut out = Vec::new();
            for row in rows {
                let record = row.as_object().ok_or_else(invalid)?;
                let mut entry = Map::new();
                entry.insert(
                    "threadId".to_string(),
                    Value::String(req_string(record, "threadId")?),
                );
                entry.insert(
                    "agentId".to_string(),
                    Value::String(req_string(record, "agentId")?),
                );
                out.push(Value::Object(entry));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        "latestAgents" => {
            let payload_json = field_str(&request, "payloadJson").ok_or_else(invalid)?;
            let parsed: Value = serde_json::from_str(payload_json).map_err(|_| invalid())?;
            let agents = match parsed.as_object().and_then(|record| record.get("agents")) {
                Some(Value::Array(items)) => Value::Array(items.clone()),
                _ => Value::Array(Vec::new()),
            };
            let mut result = Map::new();
            result.insert("value".to_string(), agents);
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_history_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_history_store_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
