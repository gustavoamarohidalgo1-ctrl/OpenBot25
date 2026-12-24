use ring::digest::{SHA256, digest};
use serde_json::{Map, Number, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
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

fn number_result(value: f64) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Number::from_f64(value).map_or(Value::Null, Value::Number),
    );
    Ok(Value::Object(result))
}

fn req_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn req_number(record: &Map<String, Value>, key: &str) -> Result<Number, String> {
    match record.get(key) {
        Some(Value::Number(number)) => Ok(number.clone()),
        _ => Err(invalid()),
    }
}

fn opt_string(record: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match record.get(key) {
        Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        _ => Err(invalid()),
    }
}

fn opt_number(record: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match record.get(key) {
        Some(Value::Null) => Ok(Value::Null),
        Some(Value::Number(number)) => Ok(Value::Number(number.clone())),
        _ => Err(invalid()),
    }
}

fn string_list(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn bounded_limit(value: Option<f64>) -> f64 {
    match value {
        Some(value) if value.is_finite() => value.floor().clamp(1.0, 500.0),
        _ => 50.0,
    }
}

fn merge_stored_item(
    parsed: &Value,
    decoded: &Map<String, Value>,
) -> Result<Map<String, Value>, String> {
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

fn decode_stored_thread_item(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let decoded = record
        .get("decoded")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "type".to_string(),
        decoded.get("type").cloned().unwrap_or(Value::Null),
    );
    if let Some(stored) = record.get("value").and_then(Value::as_object) {
        for (key, entry) in stored {
            out.insert(key.clone(), entry.clone());
        }
    }
    for (key, entry) in decoded {
        out.insert(key, entry);
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

#[derive(Clone)]
struct OrderSummary {
    turn: Option<String>,
    inputs: String,
    keyed: bool,
}

fn parse_summary(value: &Value) -> Result<Option<OrderSummary>, String> {
    match value {
        Value::Null => Ok(None),
        Value::Object(record) => {
            let turn = match record.get("turn") {
                Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.clone()),
                _ => return Err(invalid()),
            };
            let inputs = match record.get("inputs") {
                Some(Value::String(text)) => text.clone(),
                _ => return Err(invalid()),
            };
            let keyed = match record.get("keyed") {
                Some(Value::Bool(flag)) => *flag,
                _ => return Err(invalid()),
            };
            Ok(Some(OrderSummary {
                turn,
                inputs,
                keyed,
            }))
        }
        _ => Err(invalid()),
    }
}

fn push_turn(turns: &mut Vec<String>, turn: &Option<String>) {
    if let Some(text) = turn
        && !text.is_empty()
        && !turns.contains(text)
    {
        turns.push(text.clone());
    }
}

fn changed_order_op(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut turns: Vec<String> = Vec::new();
    let mut singles: Vec<String> = Vec::new();
    for entry in entries {
        let Value::Object(record) = entry else {
            return Err(invalid());
        };
        let message_id = match record.get("messageId") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let previous = parse_summary(record.get("previous").ok_or_else(invalid)?)?;
        let current = parse_summary(record.get("current").ok_or_else(invalid)?)?;
        if let (Some(before), Some(after)) = (&previous, &current)
            && after.keyed
            && before.inputs == after.inputs
            && before.turn == after.turn
        {
            continue;
        }
        if let Some(before) = &previous {
            push_turn(&mut turns, &before.turn);
        }
        let current_turn: Option<String> = current.as_ref().and_then(|summary| summary.turn.clone());
        if let Some(text) = &current_turn
            && !text.is_empty()
            && !turns.contains(text)
        {
            turns.push(text.clone());
        } else if current.is_some()
            && current_turn.as_deref().is_none_or(|text| text.is_empty())
            && !singles.contains(&message_id)
        {
            singles.push(message_id);
        }
    }
    let mut result = Map::new();
    result.insert(
        "turns".to_string(),
        Value::Array(turns.into_iter().map(Value::String).collect()),
    );
    result.insert(
        "singles".to_string(),
        Value::Array(singles.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn required_integer(record: &Map<String, Value>, field: &str) -> Result<i64, String> {
    match record.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn new_message_times_op(request: &Value) -> Result<Value, String> {
    let floor = match request.get("floorMs") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let stored = match request.get("stored") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let unstored = match request.get("unstored") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut stored_out: Vec<Value> = Vec::new();
    for entry in stored {
        let Value::Object(record) = entry else {
            return Err(invalid());
        };
        let index = required_integer(record, "index")?;
        let stored_at = match record.get("storedAt") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let stored_ms = required_integer(record, "storedAtMs")?;
        let message_ms = required_integer(record, "messageMs")?;
        if stored_ms > message_ms {
            let mut item = Map::new();
            item.insert("index".to_string(), Value::Number(index.into()));
            item.insert("createdAt".to_string(), Value::String(stored_at));
            stored_out.push(Value::Object(item));
        }
    }
    struct Unstored {
        index: i64,
        created_at_ms: i64,
    }
    let mut pending: Vec<Unstored> = Vec::with_capacity(unstored.len());
    for entry in unstored {
        let Value::Object(record) = entry else {
            return Err(invalid());
        };
        pending.push(Unstored {
            index: required_integer(record, "index")?,
            created_at_ms: required_integer(record, "createdAtMs")?,
        });
    }
    pending.sort_by_key(|entry| entry.created_at_ms);
    let mut floor = floor;
    let mut assignments: Vec<Value> = Vec::new();
    for entry in &pending {
        if entry.created_at_ms > floor {
            floor = entry.created_at_ms;
        } else {
            floor += 1;
            let mut item = Map::new();
            item.insert("index".to_string(), Value::Number(entry.index.into()));
            item.insert("epochMs".to_string(), Value::Number(floor.into()));
            assignments.push(Value::Object(item));
        }
    }
    let mut result = Map::new();
    result.insert("stored".to_string(), Value::Array(stored_out));
    result.insert("assignments".to_string(), Value::Array(assignments));
    Ok(Value::Object(result))
}

fn run_request(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "decodeSessionRow" => {
            let providers = string_list(&request, "providers")?;
            let Some(record) = request.get("record").and_then(Value::as_object) else {
                return object_or_null_result(None);
            };
            let provider = req_string(record, "provider")?;
            let state = req_string(record, "state")?;
            if !providers.iter().any(|allowed| allowed == &provider) {
                return Err(invalid());
            }
            if !matches!(state.as_str(), "active" | "inactive" | "failed") {
                return Err(invalid());
            }
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(req_string(record, "id")?));
            out.insert(
                "thread_id".to_string(),
                Value::String(req_string(record, "thread_id")?),
            );
            out.insert("provider".to_string(), Value::String(provider));
            out.insert(
                "external_session_id".to_string(),
                Value::String(req_string(record, "external_session_id")?),
            );
            out.insert(
                "model".to_string(),
                Value::String(req_string(record, "model")?),
            );
            out.insert(
                "effort".to_string(),
                Value::String(req_string(record, "effort")?),
            );
            out.insert("state".to_string(), Value::String(state));
            out.insert(
                "created_at".to_string(),
                Value::String(req_string(record, "created_at")?),
            );
            out.insert(
                "updated_at".to_string(),
                Value::String(req_string(record, "updated_at")?),
            );
            out.insert(
                "resume_cursor".to_string(),
                opt_string(record, "resume_cursor")?,
            );
            object_or_null_result(Some(out))
        }
        "toProviderSession" => {
            let row = request
                .get("row")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(req_string(row, "id")?));
            out.insert(
                "threadId".to_string(),
                Value::String(req_string(row, "thread_id")?),
            );
            out.insert(
                "provider".to_string(),
                Value::String(req_string(row, "provider")?),
            );
            out.insert(
                "externalSessionId".to_string(),
                Value::String(req_string(row, "external_session_id")?),
            );
            out.insert(
                "model".to_string(),
                Value::String(req_string(row, "model")?),
            );
            out.insert(
                "effort".to_string(),
                Value::String(req_string(row, "effort")?),
            );
            out.insert(
                "state".to_string(),
                Value::String(req_string(row, "state")?),
            );
            out.insert(
                "createdAt".to_string(),
                Value::String(req_string(row, "created_at")?),
            );
            out.insert(
                "updatedAt".to_string(),
                Value::String(req_string(row, "updated_at")?),
            );
            out.insert(
                "resumeCursor".to_string(),
                opt_string(row, "resume_cursor")?,
            );
            object_or_null_result(Some(out))
        }
        "prepareBind" => {
            let providers = string_list(&request, "providers")?;
            let thread_id = field_str(&request, "threadId").ok_or_else(invalid)?;
            let provider = field_str(&request, "provider").ok_or_else(invalid)?;
            let external_session_id =
                field_str(&request, "externalSessionId").ok_or_else(invalid)?;
            let model = field_str(&request, "model").ok_or_else(invalid)?;
            let effort = field_str(&request, "effort").ok_or_else(invalid)?;
            let now = field_str(&request, "now").ok_or_else(invalid)?;
            let id = field_str(&request, "id").ok_or_else(invalid)?;
            let event_id = field_str(&request, "eventId").ok_or_else(invalid)?;
            if !providers.iter().any(|allowed| allowed == provider) {
                return Err(invalid());
            }
            let resume_cursor = match request.get("resumeCursor") {
                Some(Value::String(text)) => text.clone(),
                _ => external_session_id.to_string(),
            };
            let mut session = Map::new();
            session.insert("id".to_string(), Value::String(id.to_string()));
            session.insert("threadId".to_string(), Value::String(thread_id.to_string()));
            session.insert("provider".to_string(), Value::String(provider.to_string()));
            session.insert(
                "externalSessionId".to_string(),
                Value::String(external_session_id.to_string()),
            );
            session.insert("model".to_string(), Value::String(model.to_string()));
            session.insert("effort".to_string(), Value::String(effort.to_string()));
            session.insert("state".to_string(), Value::String("active".to_string()));
            session.insert("createdAt".to_string(), Value::String(now.to_string()));
            session.insert("updatedAt".to_string(), Value::String(now.to_string()));
            session.insert("resumeCursor".to_string(), Value::String(resume_cursor));
            let mut result = Map::new();
            result.insert("session".to_string(), Value::Object(session));
            result.insert(
                "commandId".to_string(),
                Value::String(format!(
                    "provider-session:bind:{thread_id}:{provider}:{external_session_id}"
                )),
            );
            result.insert("eventId".to_string(), Value::String(event_id.to_string()));
            result.insert("now".to_string(), Value::String(now.to_string()));
            Ok(Value::Object(result))
        }
        "columnStrings" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let key = field_str(&request, "key").ok_or_else(invalid)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let record = row.as_object().ok_or_else(invalid)?;
                out.push(Value::String(req_string(record, key)?));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        "decodeStoredThreadItem" => decode_stored_thread_item(&request),
        "storedTurnMessages" => {
            let turn_id = request
                .get("turnId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let identity_ids: Vec<String> = request
                .get("identityIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let imported_ids: Vec<String> = request
                .get("importedIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let decoded = request
                .get("decoded")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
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
                let id = message
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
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
            string_result(rendered.to_string())
        }
        "agentRowChanged" => {
            let has_stored = request
                .get("hasStored")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !has_stored {
                return bool_result(true);
            }
            let stored_sort = request.get("storedSortOrder").and_then(Value::as_f64);
            let index = request
                .get("index")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let stored_json = request.get("storedJson").and_then(Value::as_str);
            let json = request
                .get("json")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            bool_result(stored_sort != Some(index) || stored_json != Some(json))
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
                Value::String(format!(
                    "SELECT command_id FROM orchestration_events WHERE {match_older}"
                )),
            );
            result.insert(
                "deleteSql".to_string(),
                Value::String(format!(
                    "DELETE FROM orchestration_events WHERE {match_older}"
                )),
            );
            Ok(Value::Object(result))
        }
        "compactedItemJson" => {
            let item_json = field_str(&request, "itemJson").ok_or_else(invalid)?;
            let hash = digest(&SHA256, item_json.as_bytes());
            let hex: String = hash
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            string_result(format!("\"sha256:{hex}\""))
        }
        "isCompactedItemJson" => {
            let item_json = field_str(&request, "itemJson").ok_or_else(invalid)?;
            bool_result(item_json.starts_with("\"sha256:"))
        }
        "boundedLimit" => number_result(bounded_limit(field_num(&request, "value"))),
        "turnPage" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let bounded = bounded_limit(field_num(&request, "limit"));
            let mut turns = Vec::with_capacity(rows.len());
            for row in rows {
                let record = row.as_object().ok_or_else(invalid)?;
                let mut entry = Map::new();
                entry.insert(
                    "sessionId".to_string(),
                    Value::String(req_string(record, "sessionId")?),
                );
                entry.insert(
                    "turnId".to_string(),
                    Value::String(req_string(record, "turnId")?),
                );
                entry.insert("status".to_string(), opt_string(record, "status")?);
                entry.insert("startedAt".to_string(), opt_number(record, "startedAt")?);
                entry.insert(
                    "complete".to_string(),
                    Value::Bool(req_number(record, "complete")?.as_i64() == Some(1)),
                );
                entry.insert(
                    "imported".to_string(),
                    Value::Bool(req_number(record, "imported")?.as_i64() == Some(1)),
                );
                entry.insert(
                    "updatedAt".to_string(),
                    Value::String(req_string(record, "updatedAt")?),
                );
                turns.push(Value::Object(entry));
            }
            let next_cursor = match (bounded == turns.len() as f64, turns.last()) {
                (true, Some(last)) => {
                    let last_record = last.as_object().ok_or_else(invalid)?;
                    let mut cursor = Map::new();
                    cursor.insert(
                        "startedAt".to_string(),
                        last_record.get("startedAt").cloned().unwrap_or(Value::Null),
                    );
                    cursor.insert(
                        "turnId".to_string(),
                        last_record.get("turnId").cloned().unwrap_or(Value::Null),
                    );
                    Value::Object(cursor)
                }
                _ => Value::Null,
            };
            let mut result = Map::new();
            result.insert("turns".to_string(), Value::Array(turns));
            result.insert("nextCursor".to_string(), next_cursor);
            Ok(Value::Object(result))
        }
        "stagedItems" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut items = Vec::with_capacity(rows.len());
            for row in rows {
                let record = row.as_object().ok_or_else(invalid)?;
                let item_json = req_string(record, "itemJson")?;
                if item_json.starts_with("\"sha256:") {
                    return Err(invalid());
                }
                let mut entry = Map::new();
                entry.insert(
                    "sessionId".to_string(),
                    Value::String(req_string(record, "sessionId")?),
                );
                entry.insert(
                    "turnId".to_string(),
                    Value::String(req_string(record, "turnId")?),
                );
                entry.insert(
                    "itemKey".to_string(),
                    Value::String(req_string(record, "itemKey")?),
                );
                entry.insert(
                    "itemIndex".to_string(),
                    Value::Number(req_number(record, "itemIndex")?),
                );
                let parsed = record.get("parsed").cloned().ok_or_else(invalid)?;
                let decoded = record
                    .get("decoded")
                    .and_then(Value::as_object)
                    .ok_or_else(invalid)?;
                entry.insert(
                    "item".to_string(),
                    Value::Object(merge_stored_item(&parsed, decoded)?),
                );
                entry.insert(
                    "imported".to_string(),
                    Value::Bool(req_number(record, "imported")?.as_i64() == Some(1)),
                );
                entry.insert(
                    "updatedAt".to_string(),
                    Value::String(req_string(record, "updatedAt")?),
                );
                items.push(Value::Object(entry));
            }
            let mut result = Map::new();
            result.insert("items".to_string(), Value::Array(items));
            Ok(Value::Object(result))
        }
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
        "unclaimedThreads" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut out = Vec::with_capacity(rows.len());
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
        "changedOrder" => changed_order_op(&request),
        "orderInputs" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut entries: Vec<Value> = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for row_value in &rows {
                let Some(row) = row_value.as_object() else {
                    continue;
                };
                let message_id = row
                    .get("messageId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if seen.contains(&message_id) {
                    continue;
                }
                seen.push(message_id.clone());
                entries.push(serde_json::json!([
                    message_id,
                    {
                        "turn": row.get("turn").cloned().unwrap_or(Value::Null),
                        "inputs": row.get("inputs").cloned().unwrap_or(Value::Null),
                        "keyed": row.get("keyed").and_then(Value::as_i64) == Some(1),
                    },
                ]));
            }
            string_result(Value::Array(entries).to_string())
        }
        "refreshOrderSql" => {
            let filter_text = request
                .get("filter")
                .and_then(Value::as_str)
                .unwrap_or("");
            let result = format!(
                "WITH ranked AS (\n  SELECT message_id, created_at, ordinal, NULLIF(turn_id, '') AS turn, CASE\n      WHEN author = 'user' THEN 0\n      WHEN author = 'assistant' THEN CASE WHEN item_type IN ('commentary', 'plan') THEN 1 ELSE 3 END\n      WHEN json_extract(message_json, '$.exchange.direction') = 'incoming' THEN 0\n      ELSE 2\n    END AS role_rank,\n    json_extract(message_json, '$.steered') IS 1 AS steered, item_type = 'question_prompt' AS question\n  FROM projection_thread_messages WHERE thread_id = $thread {filter_text}\n), steers AS (\n  SELECT *, role_rank = 0 AND created_at > CASE WHEN steered THEN MIN(created_at) OVER (PARTITION BY turn)\n    ELSE MIN(CASE WHEN question THEN created_at END) OVER (PARTITION BY turn) END AS late_steer\n  FROM ranked\n), keyed AS (\n  SELECT message_id,\n    CASE WHEN turn IS NULL THEN created_at ELSE MIN(created_at) OVER turn_by_time END AS group_start,\n    CASE WHEN turn IS NULL THEN ordinal ELSE FIRST_VALUE(ordinal) OVER turn_by_time END AS group_first,\n    CASE WHEN turn IS NULL THEN 'message:' || message_id ELSE 'turn:' || turn END AS group_id,\n    CASE WHEN turn IS NULL THEN 0\n      WHEN SUM(role_rank = 0) OVER turn_by_time >= 2 OR SUM(late_steer) OVER turn_by_time >= 1 THEN 4\n      ELSE role_rank END AS turn_rank\n  FROM steers\n  WINDOW turn_by_time AS (PARTITION BY turn ORDER BY created_at, ordinal)\n)\nUPDATE projection_thread_messages AS message\nSET group_start = keyed.group_start, group_first = keyed.group_first,\n  group_id = keyed.group_id, turn_rank = keyed.turn_rank\nFROM keyed\nWHERE message.thread_id = $thread AND message.message_id = keyed.message_id\n  AND (message.group_start, message.group_first, message.group_id, message.turn_rank)\n    IS NOT (keyed.group_start, keyed.group_first, keyed.group_id, keyed.turn_rank)"
            );
            string_result(result)
        }
        "newMessageTimes" => new_message_times_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_provider_and_order_store_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run_request(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run_request;
    use serde_json::json;

    #[test]
    fn handles_provider_session_store_ops() {
        let row = json!({
            "id": "s1",
            "thread_id": "th1",
            "provider": "claude",
            "external_session_id": "ext-1",
            "model": "sonnet",
            "effort": "high",
            "state": "active",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:01:00Z",
            "resume_cursor": null
        });
        let decoded = run_request(json!({
            "op": "decodeSessionRow",
            "record": row,
            "providers": ["claude", "codex"]
        }))
        .expect("decodeSessionRow");
        assert_eq!(decoded["value"]["provider"], "claude");

        let session = run_request(json!({
            "op": "toProviderSession",
            "row": decoded["value"]
        }))
        .expect("toProviderSession");
        assert_eq!(session["value"]["externalSessionId"], "ext-1");

        let bound = run_request(json!({
            "op": "prepareBind",
            "threadId": "th1",
            "provider": "claude",
            "externalSessionId": "ext-2",
            "model": "sonnet",
            "effort": "medium",
            "resumeCursor": null,
            "providers": ["claude"],
            "now": "2026-01-01T00:00:00Z",
            "id": "id1",
            "eventId": "ev1"
        }))
        .expect("prepareBind");
        assert_eq!(bound["commandId"], "provider-session:bind:th1:claude:ext-2");
        assert_eq!(bound["session"]["resumeCursor"], "ext-2");

        let cols = run_request(json!({
            "op": "columnStrings",
            "rows": [{ "id": "a" }, { "id": "b" }],
            "key": "id"
        }))
        .expect("columnStrings");
        assert_eq!(cols["value"], json!(["a", "b"]));
    }

    #[test]
    fn handles_provider_history_store_and_roster_ops() {
        let compacted = run_request(json!({
            "op": "compactedItemJson",
            "itemJson": "{\"text\":\"hola café\"}"
        }))
        .expect("compactedItemJson");
        let compacted_str = compacted["value"].as_str().expect("string");
        assert!(compacted_str.starts_with("\"sha256:"));
        assert_eq!(compacted_str.len(), 73);

        let is_compacted = run_request(json!({
            "op": "isCompactedItemJson",
            "itemJson": compacted_str
        }))
        .expect("isCompactedItemJson");
        assert_eq!(is_compacted["value"], true);

        let merged = run_request(json!({
            "op": "mergeHistoryItem",
            "previousOk": true,
            "previous": { "type": "assistant", "text": "Hola " },
            "next": { "type": "assistant", "text": "mundo 🚀" }
        }))
        .expect("mergeHistoryItem");
        assert_eq!(merged["item"]["text"], "Hola mundo 🚀");

        let stale = run_request(json!({
            "op": "staleAgentIds",
            "storedIds": ["a1", "a2", "a3"],
            "keptIds": ["a2"]
        }))
        .expect("staleAgentIds");
        assert_eq!(stale["ids"], json!(["a1", "a3"]));
    }

    #[test]
    fn handles_thread_message_order_ops_with_utf8() {
        let changed = run_request(json!({
            "op": "changedOrder",
            "entries": [
                {
                    "messageId": "m-café",
                    "previous": null,
                    "current": { "turn": "t-🚀", "inputs": "a", "keyed": false }
                },
                {
                    "messageId": "m-solo",
                    "previous": null,
                    "current": { "turn": null, "inputs": "b", "keyed": false }
                }
            ]
        }))
        .expect("changedOrder");
        assert_eq!(changed["turns"], json!(["t-🚀"]));
        assert_eq!(changed["singles"], json!(["m-solo"]));

        let times = run_request(json!({
            "op": "newMessageTimes",
            "floorMs": 1000,
            "stored": [
                { "index": 0, "storedAt": "2026-01-01T00:00:02Z", "storedAtMs": 2000, "messageMs": 1500 }
            ],
            "unstored": [
                { "index": 1, "createdAtMs": 900 },
                { "index": 2, "createdAtMs": 1000 }
            ]
        }))
        .expect("newMessageTimes");
        assert_eq!(times["stored"][0]["index"], 0);
        assert_eq!(times["assignments"][0]["epochMs"], 1001);
        assert_eq!(times["assignments"][1]["epochMs"], 1002);
    }
}
