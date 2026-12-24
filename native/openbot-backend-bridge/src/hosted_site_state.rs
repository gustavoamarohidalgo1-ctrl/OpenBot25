use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, HostedSiteState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, HostedSiteState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn instance_id(input: &Map<String, Value>) -> Result<u64, String> {
    input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)
}

struct HostedSiteState {
    pending_events: IndexMap<String, Value>,
    pending_deliveries: HashSet<String>,
}

impl HostedSiteState {
    fn new() -> Self {
        Self {
            pending_events: IndexMap::new(),
            pending_deliveries: HashSet::new(),
        }
    }

    fn record_pending(&mut self, key: String, event: Value, has_delivery: bool) {
        self.pending_events.insert(key.clone(), event);
        if has_delivery {
            self.pending_deliveries.insert(key);
        }
    }

    fn restore_pending(&mut self, events: Vec<Value>) {
        for event in events {
            let Some(key) = event.get("markerCommandId").and_then(Value::as_str) else {
                continue;
            };
            self.pending_events.insert(key.to_string(), event);
        }
    }

    fn entries(&self) -> Vec<Value> {
        self.pending_events
            .iter()
            .map(|(key, event)| {
                json!({
                    "key": key,
                    "event": event,
                })
            })
            .collect()
    }

    fn finish_flush_entry(&mut self, key: &str, record_ok: bool, try_record_ok: bool) -> Value {
        let delete_pending = try_record_ok;
        let deliver = record_ok || try_record_ok;
        if delete_pending {
            self.pending_events.shift_remove(key);
        }
        let run_delivery = deliver && self.pending_deliveries.remove(key);
        json!({
            "deletePending": delete_pending,
            "deliver": deliver,
            "runDelivery": run_delivery,
            "hasPending": !self.pending_events.is_empty(),
        })
    }

    fn forget_agent(&mut self, agent_id: &str) -> bool {
        let removed: Vec<String> = self
            .pending_events
            .iter()
            .filter(|(_, event)| event.get("agentId").and_then(Value::as_str) == Some(agent_id))
            .map(|(key, _)| key.clone())
            .collect();
        for key in removed {
            self.pending_events.shift_remove(&key);
            self.pending_deliveries.remove(&key);
        }
        self.pending_events.is_empty()
    }

    fn clear(&mut self) {
        self.pending_events.clear();
        self.pending_deliveries.clear();
    }

    fn reconcile_contexts(&self, active_events: &[Value]) -> Vec<Value> {
        let pending_ops: HashSet<(&str, &str)> = self
            .pending_events
            .values()
            .filter_map(|event| {
                Some((
                    event.get("agentId").and_then(Value::as_str)?,
                    event.get("operationId").and_then(Value::as_str)?,
                ))
            })
            .collect();
        let mut contexts = Vec::new();
        for active in active_events {
            let Some(agent_id) = active.get("agentId").and_then(Value::as_str) else {
                continue;
            };
            let Some(operation_id) = active.get("operationId").and_then(Value::as_str) else {
                continue;
            };
            if pending_ops.contains(&(agent_id, operation_id)) {
                continue;
            }
            contexts.push(json!({
                "agentId": agent_id,
                "operationId": operation_id,
                "action": active.get("action").cloned().unwrap_or(Value::Null),
                "params": {
                    "threadId": active.get("threadId").cloned().unwrap_or(Value::Null),
                    "turnId": active.get("turnId").cloned().unwrap_or(Value::Null),
                },
                "eventDetails": active.get("details").cloned().unwrap_or_else(|| json!({})),
            }));
        }
        contexts
    }
}

fn tool_failure_response(message: &str) -> Value {
    let text = json!({ "error": message }).to_string();
    json!({
        "success": false,
        "contentItems": [
            {
                "type": "inputText",
                "text": text,
            }
        ],
    })
}

fn terminal_event_value(
    context: &Map<String, Value>,
    status: &str,
    details: &Value,
    thread_id: &str,
    created_at: &str,
) -> Result<Value, String> {
    let agent_id = text_field(context, "agentId")?;
    let operation_id = text_field(context, "operationId")?;
    let action = context.get("action").cloned().unwrap_or(Value::Null);
    let turn_id = context
        .get("params")
        .and_then(|params| params.get("turnId"))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({
        "markerCommandId": format!("hosted-site:{operation_id}:{status}"),
        "agentId": agent_id,
        "operationId": operation_id,
        "threadId": thread_id,
        "turnId": turn_id,
        "action": action,
        "status": status,
        "details": details,
        "createdAt": created_at,
    }))
}

fn terminal_context_value(event: &Map<String, Value>) -> Value {
    json!({
        "agentId": event.get("agentId").cloned().unwrap_or(Value::Null),
        "operationId": event.get("operationId").cloned().unwrap_or(Value::Null),
        "action": event.get("action").cloned().unwrap_or(Value::Null),
        "params": {
            "threadId": event.get("threadId").cloned().unwrap_or(Value::Null),
            "turnId": event.get("turnId").cloned().unwrap_or(Value::Null),
        },
        "eventDetails": event.get("details").cloned().unwrap_or_else(|| json!({})),
    })
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let suffix = op.strip_prefix("hostedSiteState.").ok_or_else(invalid)?;
    if suffix == "create" {
        let id = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(id, HostedSiteState::new());
        return value_result(json!({ "instance": id }));
    }
    if suffix == "drop" {
        instances()?.remove(&instance_id(input)?);
        return value_result(Value::Null);
    }
    if suffix == "toolFailure" {
        let message = text_field(input, "message")?;
        return value_result(tool_failure_response(message));
    }
    if suffix == "terminalEvent" {
        let context = input
            .get("context")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let status = text_field(input, "status")?;
        let details = input.get("details").ok_or_else(invalid)?;
        let thread_id = text_field(input, "threadId")?;
        let created_at = text_field(input, "createdAt")?;
        return value_result(terminal_event_value(context, status, details, thread_id, created_at)?);
    }
    if suffix == "terminalContext" {
        let event = input
            .get("event")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        return value_result(terminal_context_value(event));
    }
    let id = instance_id(input)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&id).ok_or_else(invalid)?;
    let value = match suffix {
        "recordPending" => {
            let key = text_field(input, "key")?.to_string();
            let event = input.get("event").cloned().ok_or_else(invalid)?;
            let has_delivery = input
                .get("hasDelivery")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.record_pending(key, event, has_delivery);
            Value::Null
        }
        "restorePending" => {
            let events = input
                .get("events")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(invalid)?;
            state.restore_pending(events);
            Value::Null
        }
        "entries" => Value::Array(state.entries()),
        "finishFlushEntry" => {
            let key = text_field(input, "key")?;
            let record_ok = input
                .get("recordOk")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let try_record_ok = input
                .get("tryRecordOk")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.finish_flush_entry(key, record_ok, try_record_ok)
        }
        "forgetAgent" => {
            let agent_id = text_field(input, "agentId")?;
            Value::Bool(state.forget_agent(agent_id))
        }
        "hasPending" => Value::Bool(!state.pending_events.is_empty()),
        "clear" => {
            state.clear();
            Value::Null
        }
        "reconcileContexts" => {
            let active_events = input
                .get("activeEvents")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            Value::Array(state.reconcile_contexts(active_events))
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
