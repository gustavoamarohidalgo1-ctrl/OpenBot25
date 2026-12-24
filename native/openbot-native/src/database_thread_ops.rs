use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn number_field(record: &Map<String, Value>, key: &str) -> f64 {
    record.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn checkpoint_result(message: &Value) -> Value {
    let mut result = Map::new();
    match message {
        Value::Object(map) => {
            result.insert("failure".to_string(), map.get("failure").cloned().unwrap_or(Value::Null));
            result.insert(
                "frames".to_string(),
                Value::from(map.get("frames").and_then(Value::as_f64).unwrap_or(0.0)),
            );
        }
        Value::Array(_) => {
            result.insert("failure".to_string(), Value::Null);
            result.insert("frames".to_string(), Value::from(0.0));
        }
        _ => {
            result.insert(
                "failure".to_string(),
                Value::String("Invalid checkpoint result".to_string()),
            );
            result.insert("frames".to_string(), Value::from(0.0));
        }
    }
    Value::Object(result)
}

fn adapt_commits(frames: f64, commits_since: f64) -> f64 {
    if !frames.is_finite() || !commits_since.is_finite() {
        return 64.0;
    }
    let frames_per_commit = frames / commits_since.max(1.0);
    let commits = if frames_per_commit > 0.0 {
        (2000.0 / frames_per_commit).floor()
    } else {
        64.0
    };
    commits.clamp(1.0, 64.0)
}

fn is_deleted(value: Option<&Value>, mode: &str, message_id: &str) -> bool {
    let Some(Value::Object(record)) = value else {
        return false;
    };
    let Some(Value::String(id)) = record.get("id") else {
        return false;
    };
    mode == "message" || id == message_id
}

fn filtered_messages(messages: &[Value], mode: &str, message_id: &str) -> Vec<Value> {
    messages
        .iter()
        .filter(|message| !is_deleted(Some(message), mode, message_id))
        .cloned()
        .collect()
}

fn scrub_payload_op(record: &Map<String, Value>) -> Option<Value> {
    let payload = record.get("payload")?.as_object()?;
    let mode = record.get("mode")?.as_str()?;
    if mode != "deleted" && mode != "message" {
        return None;
    }
    let message_id = record.get("messageId")?.as_str()?;
    let mut next = payload.clone();
    let mut changed = false;
    if let Some(Value::Object(snapshot)) = payload.get("snapshot")
        && let Some(Value::Array(messages)) = snapshot.get("messages")
        && messages
            .iter()
            .any(|message| is_deleted(Some(message), mode, message_id))
    {
        let mut next_snapshot = snapshot.clone();
        next_snapshot.insert(
            "messages".to_string(),
            Value::Array(filtered_messages(messages, mode, message_id)),
        );
        next.insert("snapshot".to_string(), Value::Object(next_snapshot));
        changed = true;
    }
    if let Some(Value::Array(messages)) = payload.get("changedMessages")
        && messages
            .iter()
            .any(|message| is_deleted(Some(message), mode, message_id))
    {
        next.insert(
            "changedMessages".to_string(),
            Value::Array(filtered_messages(messages, mode, message_id)),
        );
        changed = true;
    }
    for key in ["appendedMessage", "streamedMessage", "importedMessage"] {
        if !is_deleted(payload.get(key), mode, message_id) {
            continue;
        }
        next.shift_remove(key);
        if !matches!(next.get("changedMessages"), Some(Value::Array(_))) {
            next.insert("changedMessages".to_string(), Value::Array(Vec::new()));
        }
        changed = true;
    }
    let mut result = Map::new();
    result.insert("changed".to_string(), Value::Bool(changed));
    result.insert(
        "payload".to_string(),
        if changed { Value::Object(next) } else { Value::Null },
    );
    Some(Value::Object(result))
}

fn bad_column(column: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("badColumn".to_string()));
    result.insert("column".to_string(), Value::String(column.to_string()));
    Value::Object(result)
}

fn pinner_value(kind: &str, by_id: Option<&str>, by_name: Option<&str>) -> Value {
    let mut pinner = Map::new();
    if kind == "agent"
        && let Some(id) = by_id.filter(|id| !id.is_empty())
    {
        pinner.insert("kind".to_string(), Value::String("agent".to_string()));
        pinner.insert("agentId".to_string(), Value::String(id.to_string()));
        return Value::Object(pinner);
    }
    pinner.insert("kind".to_string(), Value::String("person".to_string()));
    let sender = match (by_id, by_name) {
        (Some(id), Some(name)) if !id.is_empty() => {
            let mut sender = Map::new();
            sender.insert("id".to_string(), Value::String(id.to_string()));
            sender.insert("name".to_string(), Value::String(name.to_string()));
            Value::Object(sender)
        }
        _ => Value::Null,
    };
    pinner.insert("sender".to_string(), sender);
    Value::Object(pinner)
}

fn optional_string(record: &Map<String, Value>, field: &str) -> Option<Option<String>> {
    match record.get(field) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "checkpointResult" => {
            result.insert("value".to_string(), checkpoint_result(record.get("message")?));
        }
        "adaptCommitsPerCheckpoint" => {
            let frames = number_field(record, "frames");
            let since = number_field(record, "commitsSinceCheckpoint");
            result.insert("value".to_string(), Value::from(adapt_commits(frames, since)));
        }
        "checkpointPages" => {
            let backstop = record.get("backstop").and_then(Value::as_bool).unwrap_or(false);
            result.insert("value".to_string(), Value::from(if backstop { 8000 } else { 2000 }));
        }
        "isRunningState" => {
            let state = record.get("state")?.as_i64()?;
            result.insert("value".to_string(), Value::Bool(state == 1));
        }
        "messageIdNeedle" => {
            let message_id = record.get("messageId").and_then(Value::as_str).unwrap_or("");
            let encoded = serde_json::to_string(message_id).unwrap_or_default();
            let needle = encoded
                .strip_prefix('"')
                .and_then(|text| text.strip_suffix('"'))
                .unwrap_or("");
            result.insert("value".to_string(), Value::String(needle.to_string()));
        }
        "scrubPayload" => return scrub_payload_op(record),
        "keptIndexes" => {
            let ids = record.get("ids")?.as_array()?;
            let deleted = record.get("deleted")?.as_array()?;
            let mut deleted_set = Vec::with_capacity(deleted.len());
            for item in deleted {
                deleted_set.push(item.as_str()?);
            }
            let mut kept = Vec::new();
            for (index, item) in ids.iter().enumerate() {
                let id = item.as_str()?;
                if !deleted_set.contains(&id) {
                    kept.push(Value::from(index as i64));
                }
            }
            result.insert("indexes".to_string(), Value::Array(kept));
        }
        "columnStrings" => {
            let values = record.get("values")?.as_array()?;
            for value in values {
                if !value.is_string() {
                    return Some(bad_column("message_id"));
                }
            }
            result.insert("kind".to_string(), Value::String("ok".to_string()));
            result.insert("values".to_string(), Value::Array(values.clone()));
        }
        "messageIdColumn" => match record.get("value") {
            Some(Value::String(text)) => {
                result.insert("kind".to_string(), Value::String("ok".to_string()));
                result.insert("value".to_string(), Value::String(text.clone()));
            }
            _ => return Some(bad_column("message_id")),
        },
        "pinnedRowHead" => {
            let Some(thread_id) = record.get("threadId").and_then(Value::as_str) else {
                return Some(bad_column("thread_id"));
            };
            let Some(message_json) = record.get("messageJson").and_then(Value::as_str) else {
                return Some(bad_column("message_json"));
            };
            result.insert("kind".to_string(), Value::String("ok".to_string()));
            result.insert("threadId".to_string(), Value::String(thread_id.to_string()));
            result.insert("messageJson".to_string(), Value::String(message_json.to_string()));
        }
        "pinnedRowTail" => {
            let Some(pinned_at) = record.get("pinnedAt").and_then(Value::as_str) else {
                return Some(bad_column("pinned_at"));
            };
            let Some(kind) = record.get("kind").and_then(Value::as_str) else {
                return Some(bad_column("pinned_by_kind"));
            };
            let by_id = record.get("byId").and_then(Value::as_str);
            let by_name = record.get("byName").and_then(Value::as_str);
            result.insert("kind".to_string(), Value::String("ok".to_string()));
            result.insert("pinnedAt".to_string(), Value::String(pinned_at.to_string()));
            result.insert("pinner".to_string(), pinner_value(kind, by_id, by_name));
        }
        "pinner" => {
            let Some(kind) = record.get("kind").and_then(Value::as_str) else {
                return Some(bad_column("pinned_by_kind"));
            };
            let by_id = record.get("byId").and_then(Value::as_str);
            let by_name = record.get("byName").and_then(Value::as_str);
            result.insert("kind".to_string(), Value::String("ok".to_string()));
            result.insert("pinner".to_string(), pinner_value(kind, by_id, by_name));
        }
        "pinColumns" => {
            let kind = record.get("kind")?.as_str()?;
            let agent_id = optional_string(record, "agentId")?;
            let sender_id = optional_string(record, "senderId")?;
            let sender_name = optional_string(record, "senderName")?;
            let (id, name) = if kind == "agent" {
                (agent_id, None)
            } else {
                (sender_id, sender_name)
            };
            result.insert("id".to_string(), id.map_or(Value::Null, Value::String));
            result.insert("name".to_string(), name.map_or(Value::Null, Value::String));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_thread_ops_v1(input: *const c_char) -> *mut c_char {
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
    fn handles_wal_deleted_scrub_and_utf8_pinned_rows() {
        let adapt = dispatch(&serde_json::json!({
            "op": "adaptCommitsPerCheckpoint",
            "frames": 1000.0,
            "commitsSinceCheckpoint": 2.0
        }))
        .unwrap();
        assert_eq!(adapt["value"], 4.0);

        let scrubbed = dispatch(&serde_json::json!({
            "op": "scrubPayload",
            "mode": "deleted",
            "messageId": "m-ñ",
            "payload": {
                "appendedMessage": { "id": "m-ñ", "text": "café" },
                "snapshot": { "messages": [{ "id": "m-1" }, { "id": "m-ñ" }] }
            }
        }))
        .unwrap();
        assert_eq!(scrubbed["changed"], true);
        assert_eq!(scrubbed["payload"]["snapshot"]["messages"], serde_json::json!([{ "id": "m-1" }]));

        let tail = dispatch(&serde_json::json!({
            "op": "pinnedRowTail",
            "pinnedAt": "2026-12-14T00:00:00Z",
            "kind": "person",
            "byId": "u1",
            "byName": "José"
        }))
        .unwrap();
        assert_eq!(tail["kind"], "ok");
        assert_eq!(tail["pinner"]["sender"]["name"], "José");
    }
}
