use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn optional_string(record: &Map<String, Value>, field: &str) -> Option<Option<String>> {
    match record.get(field) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn reserve_sequence(record: &Map<String, Value>) -> Value {
    let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let stored = number("stored");
    let reserved_through = number("reservedThrough");
    let last_reserved = number("lastReserved");
    let base = if stored > reserved_through {
        stored
    } else {
        last_reserved
    };
    let next = base + 1.0;
    let needs_update = next > reserved_through;
    let through = if needs_update {
        next + number("blockSize") - 1.0
    } else {
        reserved_through
    };
    let mut out = Map::new();
    out.insert("next".to_string(), Value::from(next));
    out.insert("through".to_string(), Value::from(through));
    out.insert("needsUpdate".to_string(), Value::Bool(needs_update));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Value::Object(result)
}

fn stored_sequence_decision(record: &Map<String, Value>) -> Value {
    let found = record.get("rowFound") == Some(&Value::Bool(true));
    let seq = record.get("seqValue").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert(
        "sequence".to_string(),
        if found { Value::from(seq) } else { Value::from(0) },
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Value::Object(result)
}

fn stop_decision(record: &Map<String, Value>) -> Option<Value> {
    let activities = record.get("activities")?.as_u64()?;
    let tombstones = record.get("tombstones")?.as_u64()?;
    let elapsed_ms = record.get("elapsedMs")?.as_f64()?;
    let rows_per_delete = record.get("rowsPerDelete")?.as_u64()?;
    let batch_ms = record.get("batchMs")?.as_f64()?;
    let kind = if activities >= rows_per_delete || tombstones >= rows_per_delete {
        "rows"
    } else if elapsed_ms >= batch_ms {
        "time"
    } else {
        "continue"
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Some(Value::Object(result))
}

fn owner_before(record: &Map<String, Value>) -> Option<Value> {
    let owners_arr = record.get("owners")?.as_array()?;
    let mut owners = Vec::with_capacity(owners_arr.len());
    for item in owners_arr {
        owners.push(item.as_str()?);
    }
    let owner_id = record.get("ownerId")?.as_str()?;
    let after = optional_string(record, "afterOwnerId")?;
    let result_owner = match owners.iter().position(|owner| *owner == owner_id) {
        Some(index) if index > 0 => Some(owners[index - 1].to_string()),
        _ => after,
    };
    let mut result = Map::new();
    result.insert(
        "ownerId".to_string(),
        result_owner.map_or(Value::Null, Value::String),
    );
    Some(Value::Object(result))
}

fn final_next(record: &Map<String, Value>) -> Option<Value> {
    let scope = record.get("scope")?.as_str()?;
    if scope != "thread" && scope != "channel" {
        return None;
    }
    let owners_length = record.get("ownersLength")?.as_u64()?;
    let owners_per_batch = record.get("ownersPerBatch")?.as_u64()?;
    let last = optional_string(record, "lastOwnerId")?;
    let next = if owners_length == owners_per_batch {
        match last {
            Some(last_id) => {
                let mut cursor = Map::new();
                cursor.insert("scope".to_string(), Value::String(scope.to_string()));
                cursor.insert("afterOwnerId".to_string(), Value::String(last_id));
                Value::Object(cursor)
            }
            None => Value::Null,
        }
    } else if scope == "thread" {
        let mut cursor = Map::new();
        cursor.insert("scope".to_string(), Value::String("channel".to_string()));
        cursor.insert("afterOwnerId".to_string(), Value::Null);
        Value::Object(cursor)
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("next".to_string(), next);
    Some(Value::Object(result))
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    match op {
        "storedSequenceDecision" => Some(stored_sequence_decision(record)),
        "reserveSequence" => Some(reserve_sequence(record)),
        "chunkRanges" => {
            let count = record.get("count")?.as_u64()?;
            let size = record.get("size")?.as_u64()?;
            if size == 0 {
                return None;
            }
            let mut ranges = Vec::new();
            let mut offset = 0u64;
            while offset < count {
                let end = (offset + size).min(count);
                ranges.push(Value::Array(vec![Value::from(offset), Value::from(end)]));
                offset = end;
            }
            let mut result = Map::new();
            result.insert("ranges".to_string(), Value::Array(ranges));
            Some(Value::Object(result))
        }
        "placeholders" => {
            let count = record.get("count")?.as_u64()?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(vec!["?"; count as usize].join(", ")));
            Some(Value::Object(result))
        }
        "threadAttachmentBounds" => {
            let thread_id = record.get("threadId")?.as_str()?;
            let mut bounds = Map::new();
            bounds.insert("low".to_string(), Value::String(format!("{thread_id}:")));
            bounds.insert("high".to_string(), Value::String(format!("{thread_id};")));
            let mut result = Map::new();
            result.insert("bounds".to_string(), Value::Object(bounds));
            Some(Value::Object(result))
        }
        "receiptRowValid" => {
            let ok = record.get("isRecord").and_then(Value::as_bool).unwrap_or(false)
                && record.get("hasSeq").and_then(Value::as_bool).unwrap_or(false)
                && record.get("hasResult").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(ok));
            Some(Value::Object(result))
        }
        "prunePlan" => {
            let cutoff = record.get("boundarySequence").cloned().unwrap_or(Value::Null);
            let mut result = Map::new();
            result.insert("cutoffSequence".to_string(), cutoff);
            Some(Value::Object(result))
        }
        "ownersSql" => {
            let scope = record.get("scope")?.as_str()?;
            let has_after = record.get("hasAfter").and_then(Value::as_bool).unwrap_or(false);
            let (table, column) = match scope {
                "thread" => ("projection_threads", "thread_id"),
                "channel" => ("projection_channels", "channel_id"),
                _ => return None,
            };
            let sql = if has_after {
                format!("SELECT {column} FROM {table} WHERE {column} > ? ORDER BY {column} LIMIT ?")
            } else {
                format!("SELECT {column} FROM {table} ORDER BY {column} LIMIT ?")
            };
            let mut result = Map::new();
            result.insert("sql".to_string(), Value::String(sql));
            result.insert("column".to_string(), Value::String(column.to_string()));
            Some(Value::Object(result))
        }
        "stopDecision" => stop_decision(record),
        "ownerBefore" => owner_before(record),
        "finalNext" => final_next(record),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_core_ops_v1(input: *const c_char) -> *mut c_char {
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
    fn handles_sequence_reservation_chunks_and_utf8_retention_cursors() {
        let seq = dispatch(&serde_json::json!({
            "op": "reserveSequence",
            "stored": 10,
            "reservedThrough": 10,
            "lastReserved": 10,
            "blockSize": 32
        }))
        .unwrap();
        assert_eq!(seq["value"]["next"], 11.0);
        assert_eq!(seq["value"]["through"], 42.0);
        assert_eq!(seq["value"]["needsUpdate"], true);

        let ranges = dispatch(&serde_json::json!({ "op": "chunkRanges", "count": 5, "size": 2 })).unwrap();
        assert_eq!(ranges["ranges"], serde_json::json!([[0, 2], [2, 4], [4, 5]]));

        let before = dispatch(&serde_json::json!({
            "op": "ownerBefore",
            "owners": ["hilo-ñ", "hilo-2"],
            "ownerId": "hilo-2",
            "afterOwnerId": null
        }))
        .unwrap();
        assert_eq!(before["ownerId"], "hilo-ñ");

        let next = dispatch(&serde_json::json!({
            "op": "finalNext",
            "scope": "thread",
            "ownersLength": 1,
            "ownersPerBatch": 5,
            "lastOwnerId": "hilo-ñ"
        }))
        .unwrap();
        assert_eq!(next["next"]["scope"], "channel");
    }
}
