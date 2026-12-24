use serde_json::{Map, Value};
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

fn req_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

pub fn bounded_limit(value: Option<f64>) -> f64 {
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

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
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
