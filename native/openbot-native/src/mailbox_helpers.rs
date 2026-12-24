use serde_json::{Value, json};
use std::cmp::Ordering;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn compare_queue_order(request: &Value) -> Option<Value> {
    let left_order = request.get("leftOrder")?.as_f64()?;
    let right_order = request.get("rightOrder")?.as_f64()?;
    if !left_order.is_finite() || !right_order.is_finite() {
        return None;
    }
    let value = if left_order != right_order {
        left_order - right_order
    } else {
        let left_created = request.get("leftCreatedAt").and_then(Value::as_str).unwrap_or("");
        let right_created = request.get("rightCreatedAt").and_then(Value::as_str).unwrap_or("");
        match left_created.cmp(right_created) {
            Ordering::Less => -1.0,
            Ordering::Greater => 1.0,
            Ordering::Equal => {
                let left_id = request.get("leftId").and_then(Value::as_str).unwrap_or("");
                let right_id = request.get("rightId").and_then(Value::as_str).unwrap_or("");
                match left_id.cmp(right_id) {
                    Ordering::Less => -1.0,
                    Ordering::Greater => 1.0,
                    Ordering::Equal => 0.0,
                }
            }
        }
    };
    Some(json!({ "value": value }))
}

fn source_turn_id_of_key(request: &Value) -> Option<Value> {
    let key = request.get("key")?.as_str()?;
    let parts: Vec<&str> = key.split(':').collect();
    let value = if parts.len() >= 3 {
        Some(parts[parts.len() - 2])
    } else {
        None
    };
    Some(json!({ "value": value }))
}

fn held_task_id(request: &Value) -> Option<Value> {
    let task_id = request.get("taskId").and_then(Value::as_str);
    let sender_task_id = request.get("senderTaskId").and_then(Value::as_str);
    Some(json!({ "value": task_id.or(sender_task_id) }))
}

fn parse_reaction_row_key(request: &Value) -> Option<Value> {
    let key = request.get("key")?.as_str()?;
    let parsed: Value = serde_json::from_str(key).ok()?;
    let items = parsed.as_array()?;
    if items.len() < 4 {
        return None;
    }
    let mut parts: Vec<Value> = Vec::with_capacity(4);
    for item in items.iter().take(4) {
        parts.push(Value::String(item.as_str()?.to_string()));
    }
    Some(json!({ "parts": parts }))
}

fn compare_reaction_actors(request: &Value) -> Option<Value> {
    let left_actor = request
        .get("left")
        .and_then(Value::as_object)
        .and_then(|reaction| reaction.get("actor"))
        .and_then(Value::as_object);
    let right_actor = request
        .get("right")
        .and_then(Value::as_object)
        .and_then(|reaction| reaction.get("actor"))
        .and_then(Value::as_object);
    let left_kind = left_actor
        .and_then(|actor| actor.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let right_kind = right_actor
        .and_then(|actor| actor.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let value: i64 = if left_kind != right_kind {
        if left_kind == "user" { -1 } else { 1 }
    } else if left_kind == "user" || right_kind == "user" {
        0
    } else {
        let left_agent = left_actor
            .and_then(|actor| actor.get("agentId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let right_agent = right_actor
            .and_then(|actor| actor.get("agentId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        match left_agent.cmp(right_agent) {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        }
    };
    Some(json!({ "value": value }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "waitsPlanContinuation" => {
            let status = request.get("status").and_then(Value::as_str).unwrap_or("");
            let plan_queued = request
                .get("planQueued")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(json!({ "value": status == "queued" && plan_queued }))
        }
        "isActiveDelivery" => {
            let status = request.get("status").and_then(Value::as_str).unwrap_or("");
            Some(json!({ "value": matches!(status, "queued" | "starting" | "running") }))
        }
        "compareQueueOrder" => compare_queue_order(request),
        "sourceTurnIdOfKey" => source_turn_id_of_key(request),
        "heldTaskId" => held_task_id(request),
        "parseReactionRowKey" => parse_reaction_row_key(request),
        "compareReactionActors" => compare_reaction_actors(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mailbox_helpers_v1(input: *const c_char) -> *mut c_char {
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
    fn compares_queue_order_by_order_created_at_and_id() {
        assert_eq!(
            handle(&json!({
                "op": "compareQueueOrder",
                "leftOrder": 1,
                "rightOrder": 3,
                "leftCreatedAt": "2026-01-01T00:00:00Z",
                "rightCreatedAt": "2026-01-01T00:00:00Z",
                "leftId": "a",
                "rightId": "b"
            }))
            .unwrap(),
            json!({ "value": -2.0 })
        );
        assert_eq!(
            handle(&json!({
                "op": "compareQueueOrder",
                "leftOrder": 2,
                "rightOrder": 2,
                "leftCreatedAt": "2026-01-02T00:00:00Z",
                "rightCreatedAt": "2026-01-01T00:00:00Z",
                "leftId": "a",
                "rightId": "b"
            }))
            .unwrap(),
            json!({ "value": 1.0 })
        );
    }

    #[test]
    fn parses_source_turn_id_and_reaction_keys() {
        assert_eq!(
            handle(&json!({ "op": "sourceTurnIdOfKey", "key": "auto-result:turn-42:agent-1" })).unwrap(),
            json!({ "value": "turn-42" })
        );
        assert_eq!(
            handle(&json!({ "op": "parseReactionRowKey", "key": "[\"a1\",\"m1\",\"agent\",\"a2\"]" }))
                .unwrap(),
            json!({ "parts": ["a1", "m1", "agent", "a2"] })
        );
    }

    #[test]
    fn compares_reaction_actors_and_delivery_states() {
        assert_eq!(
            handle(&json!({
                "op": "compareReactionActors",
                "left": { "actor": { "kind": "user" } },
                "right": { "actor": { "kind": "agent", "agentId": "a1" } }
            }))
            .unwrap(),
            json!({ "value": -1 })
        );
        assert_eq!(
            handle(&json!({ "op": "waitsPlanContinuation", "status": "queued", "planQueued": true }))
                .unwrap(),
            json!({ "value": true })
        );
        assert_eq!(
            handle(&json!({ "op": "isActiveDelivery", "status": "running" })).unwrap(),
            json!({ "value": true })
        );
    }
}
