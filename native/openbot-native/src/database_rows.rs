use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn read_column(row: &Value, key: &str) -> Value {
    let Some(obj) = row.as_object() else {
        return json!({ "kind": "invalid" });
    };
    match obj.get(key) {
        Some(Value::String(text)) => json!({ "kind": "string", "text": text }),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(n) if n.is_finite() => json!({ "kind": "number", "number": n }),
            _ => json!({ "kind": "invalid" }),
        },
        Some(Value::Null) | None => json!({ "kind": "null" }),
        _ => json!({ "kind": "invalid" }),
    }
}

fn read_thread_row(row: &Value) -> Value {
    let Some(obj) = row.as_object() else {
        return json!({ "invalidColumn": "active_turn_id" });
    };
    let active_turn_id = match obj.get("active_turn_id") {
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Null) | None => None,
        _ => return json!({ "invalidColumn": "active_turn_id" }),
    };
    let last_event_sequence = match obj.get("last_event_sequence").and_then(Value::as_f64) {
        Some(n) if n.is_finite() => n,
        _ => return json!({ "invalidColumn": "last_event_sequence" }),
    };
    json!({
        "active_turn_id": active_turn_id,
        "last_event_sequence": last_event_sequence,
    })
}

fn read_event_row(row: &Value) -> Value {
    let Some(obj) = row.as_object() else {
        return json!({ "invalidColumn": "sequence" });
    };
    let sequence = match obj.get("sequence").and_then(Value::as_f64) {
        Some(n) if n.is_finite() => n,
        _ => return json!({ "invalidColumn": "sequence" }),
    };
    let Some(event_type) = obj.get("event_type").and_then(Value::as_str) else {
        return json!({ "invalidColumn": "event_type" });
    };
    let Some(occurred_at) = obj.get("occurred_at").and_then(Value::as_str) else {
        return json!({ "invalidColumn": "occurred_at" });
    };
    let Some(payload_json) = obj.get("payload_json").and_then(Value::as_str) else {
        return json!({ "invalidColumn": "payload_json" });
    };
    json!({
        "sequence": sequence,
        "event_type": event_type,
        "occurred_at": occurred_at,
        "payload_json": payload_json,
    })
}

fn read_agent_row(row: &Value) -> Value {
    let Some(obj) = row.as_object() else {
        return json!({ "invalidColumn": "agent_id" });
    };
    match obj.get("agent_id").and_then(Value::as_str) {
        Some(agent_id) => json!({ "agent_id": agent_id }),
        None => json!({ "invalidColumn": "agent_id" }),
    }
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "validateRows" => {
            let value = request.get("value")?;
            let Some(rows) = value.as_array() else {
                return Some(json!({ "ok": false, "invalidIndex": -1 }));
            };
            for (index, row) in rows.iter().enumerate() {
                if !row.is_object() {
                    return Some(json!({ "ok": false, "invalidIndex": index }));
                }
            }
            Some(json!({ "ok": true }))
        }
        "column" => {
            let row = request.get("row")?;
            let key = request.get("key")?.as_str()?;
            Some(read_column(row, key))
        }
        "threadRow" => Some(read_thread_row(request.get("row")?)),
        "eventRow" => Some(read_event_row(request.get("row")?)),
        "agentRow" => Some(read_agent_row(request.get("row")?)),
        "placeholders" => {
            let count = request.get("count")?.as_u64()? as usize;
            let text = if count == 0 {
                String::new()
            } else {
                let mut out = String::with_capacity(count * 3 - 2);
                for index in 0..count {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    out.push('?');
                }
                out
            };
            Some(json!({ "value": text }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_database_rows_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_rows_in_single_pass() {
        assert_eq!(
            handle(&json!({ "op": "validateRows", "value": [{ "a": 1 }, { "b": "x" }] })).unwrap()
                ["ok"],
            true
        );
        let bad = handle(&json!({ "op": "validateRows", "value": [{ "a": 1 }, 42] })).unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["invalidIndex"], 1);
    }

    #[test]
    fn decodes_thread_event_agent_rows_and_placeholders() {
        let thread = handle(&json!({
            "op": "threadRow",
            "row": { "active_turn_id": "turn-1", "last_event_sequence": 7 }
        }))
        .unwrap();
        assert_eq!(thread["active_turn_id"], "turn-1");
        assert_eq!(thread["last_event_sequence"], 7.0);

        let event = handle(&json!({
            "op": "eventRow",
            "row": {
                "sequence": 1,
                "event_type": "x",
                "occurred_at": "2026-01-01T00:00:00Z",
                "payload_json": "{}"
            }
        }))
        .unwrap();
        assert_eq!(event["event_type"], "x");

        assert_eq!(
            handle(&json!({ "op": "placeholders", "count": 3 })).unwrap()["value"],
            "?, ?, ?"
        );
    }
}
