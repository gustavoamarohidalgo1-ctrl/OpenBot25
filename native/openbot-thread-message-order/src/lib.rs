use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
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
    if let Some(text) = turn && !text.is_empty() && !turns.contains(text) {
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
        if let Some(text) = &current_turn && !text.is_empty() && !turns.contains(text) {
            turns.push(text.clone());
        } else if current.is_some() && current_turn.as_deref().is_none_or(|text| text.is_empty()) && !singles.contains(&message_id) {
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
    let mut pending: Vec<Unstored> = Vec::new();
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

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "changedOrder" => changed_order_op(&request),
        "orderInputs" => {
            let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut entries: Vec<Value> = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for row_value in &rows {
                let Some(row) = row_value.as_object() else {
                    continue;
                };
                let message_id = row.get("messageId").and_then(Value::as_str).unwrap_or("").to_string();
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
            let rendered = Value::Array(entries);
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "refreshOrderSql" => {
            let filter_text = request.get("filter").and_then(Value::as_str).unwrap_or("").to_string();
            let mut result = String::new();
            result.push_str("WITH ranked AS (\n  SELECT message_id, created_at, ordinal, NULLIF(turn_id, '') AS turn, ");
            result.push_str("CASE\n      WHEN author = 'user' THEN 0\n      WHEN author = 'assistant' THEN CASE WHEN item_type IN ('commentary', 'plan') THEN 1 ELSE 3 END\n      WHEN json_extract(message_json, '$.exchange.direction') = 'incoming' THEN 0\n      ELSE 2\n    END");
            result.push_str(" AS role_rank,\n    ");
            result.push_str("json_extract(message_json, '$.steered') IS 1");
            result.push_str(" AS steered, item_type = 'question_prompt' AS question\n  FROM projection_thread_messages WHERE thread_id = $thread ");
            result.push_str(&filter_text);
            result.push_str("\n), steers AS (\n  SELECT *, role_rank = 0 AND created_at > CASE WHEN steered THEN MIN(created_at) OVER (PARTITION BY turn)\n    ELSE MIN(CASE WHEN question THEN created_at END) OVER (PARTITION BY turn) END AS late_steer\n  FROM ranked\n), keyed AS (\n  SELECT message_id,\n    CASE WHEN turn IS NULL THEN created_at ELSE MIN(created_at) OVER turn_by_time END AS group_start,\n    CASE WHEN turn IS NULL THEN ordinal ELSE FIRST_VALUE(ordinal) OVER turn_by_time END AS group_first,\n    CASE WHEN turn IS NULL THEN 'message:' || message_id ELSE 'turn:' || turn END AS group_id,\n    CASE WHEN turn IS NULL THEN 0\n      WHEN SUM(role_rank = 0) OVER turn_by_time >= 2 OR SUM(late_steer) OVER turn_by_time >= 1 THEN 4\n      ELSE role_rank END AS turn_rank\n  FROM steers\n  WINDOW turn_by_time AS (PARTITION BY turn ORDER BY created_at, ordinal)\n)\nUPDATE projection_thread_messages AS message\nSET group_start = keyed.group_start, group_first = keyed.group_first,\n  group_id = keyed.group_id, turn_rank = keyed.turn_rank\nFROM keyed\nWHERE message.thread_id = $thread AND message.message_id = keyed.message_id\n  AND (message.group_start, message.group_first, message.group_id, message.turn_rank)\n    IS NOT (keyed.group_start, keyed.group_first, keyed.group_id, keyed.turn_rank)");
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(result));
            Ok(Value::Object(out))
        }
        "newMessageTimes" => new_message_times_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_message_order_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_message_order_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
