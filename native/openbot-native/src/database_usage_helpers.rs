use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

mod storage;

fn bad_column(column: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("badColumn".to_string()));
    result.insert("column".to_string(), Value::String(column.to_string()));
    Value::Object(result)
}

fn as_string(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

fn thread_row_op(record: &Map<String, Value>) -> Value {
    let Some(thread_id) = as_string(record.get("threadId")) else {
        return bad_column("thread_id");
    };
    let Some(agent_id) = as_string(record.get("agentId")) else {
        return bad_column("agent_id");
    };
    let Some(title) = as_string(record.get("title")) else {
        return bad_column("title");
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("threadId".to_string(), Value::String(thread_id));
    result.insert("agentId".to_string(), Value::String(agent_id));
    result.insert("title".to_string(), Value::String(title));
    Value::Object(result)
}

fn thread_size_op(record: &Map<String, Value>) -> Value {
    let Some(message_count) = record.get("messageCount").filter(|v| v.is_number()).cloned() else {
        return bad_column("message_count");
    };
    let Some(bytes) = record.get("bytes").filter(|v| v.is_number()).cloned() else {
        return bad_column("bytes");
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("messageCount".to_string(), message_count);
    result.insert("bytes".to_string(), bytes);
    Value::Object(result)
}

fn placement_page_op(record: &Map<String, Value>) -> Option<Value> {
    let rows = record.get("rows")?.as_array()?;
    let limit = record.get("limit")?.as_u64()?;
    let mut placements: Vec<Value> = Vec::new();
    let mut last_row_id: Option<String> = None;
    for row in rows {
        let entry = row.as_object()?;
        let Some(row_id) = as_string(entry.get("attachmentId")) else {
            return Some(bad_column("attachment_id"));
        };
        last_row_id = Some(row_id.clone());
        let Some(owner_id) = as_string(entry.get("ownerId")) else {
            return Some(bad_column("owner_id"));
        };
        let Some(separator) = owner_id.find(':') else {
            continue;
        };
        if separator == 0 || !row_id.starts_with(&format!("{owner_id}:")) {
            continue;
        }
        let attachment_id = &row_id[owner_id.len() + 1..];
        let message_id = &owner_id[separator + 1..];
        if attachment_id.is_empty() || message_id.is_empty() {
            continue;
        }
        let Some(created_at) = as_string(entry.get("createdAt")) else {
            return Some(bad_column("created_at"));
        };
        let mut placement = Map::new();
        placement.insert("attachmentId".to_string(), Value::String(attachment_id.to_string()));
        placement.insert(
            "threadId".to_string(),
            Value::String(owner_id[..separator].to_string()),
        );
        placement.insert("messageId".to_string(), Value::String(message_id.to_string()));
        placement.insert("createdAt".to_string(), Value::String(created_at));
        placements.push(Value::Object(placement));
    }
    let next_id: Value = if (rows.len() as u64) < limit {
        Value::Null
    } else {
        last_row_id.map_or(Value::Null, Value::String)
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("placements".to_string(), Value::Array(placements));
    result.insert("nextId".to_string(), next_id);
    Some(Value::Object(result))
}

fn optional_string(record: &Map<String, Value>, field: &str) -> Option<Option<String>> {
    match record.get(field) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn record_usage_op(record: &Map<String, Value>) -> Option<Value> {
    let author = record.get("author")?.as_str()?;
    let status = record.get("status")?.as_str()?;
    let has_item_type = record.get("hasItemType")?.as_bool()?;
    let item_type = optional_string(record, "itemType")?;
    let agent_id = record.get("agentId")?.as_str()?;
    let message_id = record.get("messageId")?.as_str()?;
    let turn_id = optional_string(record, "turnId")?;
    let provider = record.get("provider")?.as_str()?;
    let model = record.get("model")?.as_str()?;
    let created_at = record.get("createdAt")?.as_str()?;
    let author_ok = author == "user" || author == "assistant";
    let assistant_ok = if author == "assistant" {
        let item_bad = has_item_type
            && item_type
                .as_deref()
                .is_some_and(|item| !item.is_empty() && item != "agentMessage" && item != "final_answer");
        status == "completed" && !item_bad
    } else {
        true
    };
    let should_record = author_ok && assistant_ok;
    let mut result = Map::new();
    result.insert("record".to_string(), Value::Bool(should_record));
    if should_record {
        let params = vec![
            Value::String(agent_id.to_string()),
            Value::String(format!("message:{message_id}")),
            Value::String(turn_id.unwrap_or_default()),
            Value::String(provider.to_string()),
            Value::String(model.to_string()),
            Value::String(author.to_string()),
            Value::String(created_at.to_string()),
            Value::String(created_at.to_string()),
        ];
        result.insert("params".to_string(), Value::Array(params));
    }
    Some(Value::Object(result))
}

fn cost_basis_op(record: &Map<String, Value>) -> Option<Value> {
    let provider = record.get("provider")?.as_str()?;
    let key_only_items = record.get("keyOnlyProviders")?.as_array()?;
    let mut key_only = Vec::with_capacity(key_only_items.len());
    for item in key_only_items {
        key_only.push(item.as_str()?);
    }
    let text = if provider == "opencode" {
        "OpenCode session cost report; API-equivalent rates, not subscription charges"
    } else if provider == "grok" {
        "Grok CLI prompt cost report"
    } else if provider == "pi" || key_only.contains(&provider) {
        "Pi session cost report; rates of Pi's model list, not subscription charges"
    } else if provider == "acp" {
        "Custom agent session cost report"
    } else {
        "Claude SDK list-price estimate; https://platform.claude.com/docs/en/about-claude/pricing; verified 2026-09-07"
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text.to_string()));
    Some(Value::Object(result))
}

const TOKEN_KEYS: [&str; 4] = ["uncachedInput", "cachedInput", "cacheCreation", "output"];

fn token_counts(tokens: &Value) -> Option<[Option<u64>; 4]> {
    let mut counts = [None; 4];
    for (slot, key) in counts.iter_mut().zip(TOKEN_KEYS) {
        let value = tokens.get(key)?;
        if !value.is_null() {
            *slot = Some(value.as_u64()?);
        }
    }
    Some(counts)
}

fn token_object<T: Into<Value>>(counts: [Option<T>; 4]) -> Value {
    let mut tokens = Map::new();
    for (key, count) in TOKEN_KEYS.into_iter().zip(counts) {
        tokens.insert(key.to_string(), count.map_or(Value::Null, Into::into));
    }
    Value::Object(tokens)
}

fn read_cost(value: &Value) -> Option<Option<f64>> {
    if value.is_null() {
        return Some(None);
    }
    Some(Some(value.as_str()?.parse().ok()?))
}

fn cost_text(value: f64) -> String {
    if value == f64::INFINITY {
        "Infinity".to_string()
    } else if value == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else {
        value.to_string()
    }
}

fn counter_plan(request: &Value) -> Option<Value> {
    let baseline = request.get("baseline")?.as_bool()?;
    let stored = request.get("stored")?;
    let before = if !stored.is_null() {
        Some(token_counts(stored)?)
    } else if !baseline && !request["previous"].is_null() {
        Some(token_counts(&request["previous"])?)
    } else {
        None
    };
    let mut checkpoint = token_counts(request.get("tokens")?)?;
    let mut delta = checkpoint;
    if let Some(previous) = before {
        for (index, prior) in previous.into_iter().enumerate() {
            let current = checkpoint[index];
            delta[index] = current.zip(prior).map(|(now, old)| now.saturating_sub(old));
            checkpoint[index] = current.max(prior);
        }
    }
    let separate = request.get("separate")?.as_bool()?;
    let reported = read_cost(request.get("reportedCost")?)?;
    let previous = read_cost(request.get("previousCost")?)?;
    let cost = reported.map_or(previous, |current| {
        Some(if current.is_nan() { current } else { current.max(previous.unwrap_or(0.0)) })
    });
    let zero_unpriced = request.get("zeroCostUnpriced")?.as_bool()?;
    let probe_session = separate && reported.is_some() && previous.is_none();
    let reported_delta = reported
        .filter(|_| separate || before.is_none() || previous.is_some())
        .map(|current| {
            let difference = current - previous.unwrap_or(0.0);
            if difference < 0.0 { 0.0 } else { difference }
        })
        .filter(|delta| !zero_unpriced || *delta != 0.0);
    let record = (before.is_some() || !baseline) && request.get("turn")?.as_str()? != "baseline";
    Some(serde_json::json!({
        "checkpoint": token_object(checkpoint),
        "delta": token_object(delta),
        "includeCost": !separate,
        "writeCost": separate && reported.is_some(),
        "probeSession": probe_session,
        "record": record,
        "cost": cost.map(cost_text),
        "reportedDelta": reported_delta.map(cost_text),
    }))
}

fn turn_models(request: &Value) -> Option<Value> {
    let mut positions = std::collections::HashMap::new();
    let mut models = Vec::new();
    for row in request.get("rows")?.as_array()? {
        let provider = row.get("provider")?.as_str()?;
        let model = row.get("model")?.as_str()?;
        let index = *positions.entry((provider, model)).or_insert_with(|| {
            models.push((provider, model, [Some(0.0_f64); 4]));
            models.len() - 1
        });
        let counts = token_counts(row.get("tokens")?)?;
        for (total, count) in models[index].2.iter_mut().zip(counts) {
            *total = total.zip(count).map(|(sum, count)| sum + count as f64);
        }
    }
    let models: Vec<_> = models.into_iter().map(|(provider, model, counts)| {
        serde_json::json!({ "provider": provider, "model": model, "tokens": token_object(counts) })
    }).collect();
    Some(serde_json::json!({ "models": models }))
}

fn turn_totals(request: &Value) -> Option<Value> {
    let mut tokens = 0.0;
    let mut cached = 0.0;
    let mut cost = Some(0.0);
    for row in request.get("rows")?.as_array()? {
        let counts = token_counts(row.get("tokens")?)?;
        for value in counts.iter().flatten() {
            tokens += *value as f64;
        }
        cached += counts[1].unwrap_or(0) as f64;
        cost = cost.zip(read_cost(row.get("cost")?)?).map(|(sum, value)| sum + value);
    }
    Some(serde_json::json!({ "tokens": tokens, "cachedInput": cached, "cost": cost.map(cost_text) }))
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    match op {
        "threadsSql" => {
            let has_agent = record.get("hasAgent").and_then(Value::as_bool).unwrap_or(false);
            let filter = if has_agent { "AND agent_id = ?" } else { "" };
            let sql = format!(
                "SELECT thread_id, agent_id, title FROM projection_threads\n     WHERE thread_id NOT IN (SELECT thread_id FROM projection_channel_contexts) {filter}\n     ORDER BY thread_id"
            );
            let mut result = Map::new();
            result.insert("sql".to_string(), Value::String(sql));
            Some(Value::Object(result))
        }
        "threadRow" => Some(thread_row_op(record)),
        "threadSize" => Some(thread_size_op(record)),
        "placementPage" => placement_page_op(record),
        "storageAccounting" => storage::account(request),
        "storageLibrary" => storage::library(request),
        "storageFileSelection" => storage::file_selection(request),
        "storageFileRows" => storage::file_rows(request),
        "storagePlacementGroups" => storage::placement_groups(request),
        "recordUsage" => record_usage_op(record),
        "costBasis" => cost_basis_op(record),
        "counterPlan" => counter_plan(request),
        "turnModels" => turn_models(request),
        "turnTotals" => turn_totals(request),
        "workerDataValid" => {
            let ok = record.get("isRecord").and_then(Value::as_bool).unwrap_or(false)
                && record.get("databasePathIsString").and_then(Value::as_bool).unwrap_or(false)
                && record.get("hasCancelFlag").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(ok));
            Some(Value::Object(result))
        }
        "pragmaSql" => {
            let busy = record.get("busyTimeoutMs")?.as_i64()?;
            let cache = record.get("cacheSizeKib")?.as_i64()?;
            let mut result = Map::new();
            result.insert("busySql".to_string(), Value::String(format!("PRAGMA busy_timeout = {busy}")));
            result.insert(
                "cacheSql".to_string(),
                Value::String(format!("PRAGMA cache_size = {}", -cache.abs())),
            );
            Some(Value::Object(result))
        }
        "failedMessage" => {
            let message = record.get("message").and_then(Value::as_str).unwrap_or("");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(message.to_string()));
            Some(Value::Object(result))
        }
        "liveCheck" => {
            let flag = record.get("flag")?.as_i64()?;
            let running = record.get("runningId")?.as_i64()?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(flag == running));
            Some(Value::Object(result))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_usage_helpers_v1(input: *const c_char) -> *mut c_char {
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
    fn decodes_utf8_storage_rows_usage_and_search_worker_pragmas() {
        let row = dispatch(&serde_json::json!({
            "op": "threadRow",
            "threadId": "th-1",
            "agentId": "ag-ñ",
            "title": "Revisión de código"
        }))
        .unwrap();
        assert_eq!(row["kind"], "ok");
        assert_eq!(row["title"], "Revisión de código");

        let usage = dispatch(&serde_json::json!({
            "op": "recordUsage",
            "author": "assistant",
            "status": "completed",
            "hasItemType": true,
            "itemType": "agentMessage",
            "agentId": "ag-ñ",
            "messageId": "m1",
            "turnId": "t1",
            "provider": "claude",
            "model": "claude-sonnet",
            "createdAt": "2026-12-14T00:00:00Z"
        }))
        .unwrap();
        assert_eq!(usage["record"], true);
        assert_eq!(usage["params"][1], "message:m1");

        let pragmas = dispatch(&serde_json::json!({
            "op": "pragmaSql",
            "busyTimeoutMs": 5000,
            "cacheSizeKib": 8192
        }))
        .unwrap();
        assert_eq!(pragmas["busySql"], "PRAGMA busy_timeout = 5000");
        assert_eq!(pragmas["cacheSql"], "PRAGMA cache_size = -8192");
    }

    #[test]
    fn selects_storage_files_and_builds_rows_like_the_typescript_scanner() {
        let files = serde_json::json!([
            {
                "attachment": {"id": "a1", "name": "one.png", "bytes": 10},
                "path": "/tmp/a1",
                "source": "attachment",
                "messageId": "m1",
                "agentId": null,
                "createdAt": null
            },
            {
                "attachment": {"id": "a1", "name": "one.png", "bytes": 10},
                "path": "/tmp/a1-again",
                "source": "attachment",
                "messageId": "m1",
                "agentId": null,
                "createdAt": null
            },
            {
                "attachment": {"id": "a2", "name": "two.png", "bytes": 20},
                "path": "/tmp/a2",
                "source": "generated",
                "messageId": null,
                "agentId": "ag1",
                "createdAt": null
            },
            {
                "attachment": {"id": "a3", "name": "three.png", "bytes": 30},
                "path": "/tmp/a3",
                "source": "attachment",
                "messageId": "m3",
                "agentId": "ag2",
                "createdAt": null
            }
        ]);
        let placements = serde_json::json!([
            {"attachmentId": "a1", "threadId": "th1", "messageId": "m1", "createdAt": "2026-01-02T00:00:00Z"},
            {"attachmentId": "a1", "threadId": "th2", "messageId": "m2", "createdAt": "2026-01-01T00:00:00Z"}
        ]);
        let threads = serde_json::json!([
            {"threadId": "th1", "agentId": "ag1", "title": "Conversación larga"},
            {"threadId": "th2", "agentId": "ag2", "title": "Charla"}
        ]);
        let selection = dispatch(&serde_json::json!({
            "op": "storageFileSelection",
            "scope": "host",
            "agentId": null,
            "files": files,
            "placements": placements,
            "threads": threads,
            "channelMessages": []
        }))
        .unwrap();
        let selected = selection["selected"].as_array().unwrap();
        assert_eq!(selected.len(), 3);
        assert_eq!(selected[0]["stored"]["attachment"]["id"], "a1");
        assert_eq!(selected[0]["placement"]["threadId"], "th2");
        assert_eq!(selected[0]["threadIds"], serde_json::json!(["th2", "th1"]));
        assert_eq!(selected[0]["agentId"], "ag2");
        assert_eq!(selected[1]["stored"]["attachment"]["id"], "a2");
        assert_eq!(selected[1]["placement"], Value::Null);
        assert_eq!(selected[1]["agentId"], "ag1");
        assert_eq!(selected[2]["stored"]["attachment"]["id"], "a3");

        let agent_selection = dispatch(&serde_json::json!({
            "op": "storageFileSelection",
            "scope": "agent",
            "agentId": "ag1",
            "files": files,
            "placements": placements,
            "threads": threads,
            "channelMessages": []
        }))
        .unwrap();
        assert_eq!(agent_selection["selected"].as_array().unwrap().len(), 2);

        let rows = dispatch(&serde_json::json!({
            "op": "storageFileRows",
            "scannedAt": "2026-01-03T00:00:00Z",
            "limits": {"title": 5, "identifier": 8},
            "files": [
                {
                    "stored": selected[0]["stored"],
                    "placement": selected[0]["placement"],
                    "channelMessageId": null,
                    "agentId": "ag2",
                    "status": "available",
                    "modifiedAt": "2026-01-04T00:00:00Z"
                },
                {
                    "stored": selected[1]["stored"],
                    "placement": null,
                    "channelMessageId": "msg-chan",
                    "agentId": "ag1",
                    "status": "missing",
                    "modifiedAt": null
                }
            ],
            "threads": threads,
            "workflows": [{
                "attachmentId": "a2",
                "workflow": {"id": "w1", "name": "Flow", "folder": null},
                "createdAt": "2026-01-05T00:00:00Z"
            }]
        }))
        .unwrap();
        let built = rows["rows"].as_array().unwrap();
        assert_eq!(built.len(), 2);
        assert_eq!(built[0]["id"], "a1");
        assert_eq!(built[0]["agentId"], "ag2");
        assert_eq!(built[0]["conversation"], serde_json::json!({"id": "th2", "title": "Charl"}));
        assert_eq!(built[0]["messageId"], "m2");
        assert_eq!(built[0]["createdAt"], "2026-01-01T00:00:00Z");
        assert_eq!(built[0]["status"], "available");
        assert_eq!(built[0]["deletable"], true);
        assert_eq!(built[1]["conversation"], Value::Null);
        assert_eq!(built[1]["messageId"], "msg-chan");
        assert_eq!(built[1]["createdAt"], "2026-01-05T00:00:00Z");
        assert_eq!(built[1]["workflow"]["id"], "w1");
        assert_eq!(built[1]["status"], "missing");

        let groups = dispatch(&serde_json::json!({
            "op": "storagePlacementGroups",
            "placements": [
                {"attachmentId": "a1", "threadId": "th1", "messageId": "m1", "createdAt": "2026-01-01T00:00:00Z"},
                {"attachmentId": "a2", "threadId": "th9", "messageId": "m9", "createdAt": "2026-01-01T00:00:00Z"},
                {"attachmentId": "a1", "threadId": "th2", "messageId": "m2", "createdAt": "2026-01-02T00:00:00Z"}
            ],
            "threadIds": ["th1", "th2"]
        }))
        .unwrap();
        let grouped = groups["groups"].as_array().unwrap();
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0][0], "a1");
        assert_eq!(grouped[0][1].as_array().unwrap().len(), 2);
        assert_eq!(grouped[0][1][1]["threadId"], "th2");
    }
}
