mod decisions;
mod scheduling;

use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn cs_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn cs_op_withdraw_pending(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let requested: HashSet<String> = record
        .get("requestedIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect()
        })
        .unwrap_or_default();
    let assignments = record
        .get("assignments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tasks = record
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let text_of = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let filtered_tasks: Vec<&Value> = tasks
        .iter()
        .filter(|task| requested.contains(&text_of(task, "requestMessageId")))
        .collect();
    let mut request_of: HashMap<String, String> = HashMap::new();
    for task in &filtered_tasks {
        request_of.insert(text_of(task, "id"), text_of(task, "requestMessageId"));
    }
    let ran = |item: &Value| -> bool {
        let state = text_of(item, "state");
        let turn_present = flag_of(item, "turnIdPresent")
            || item.get("turnId").is_some_and(|value| !value.is_null());
        if turn_present || state == "running" || state == "completed" {
            return true;
        }
        let delivery_present = flag_of(item, "deliveryIdPresent")
            || item.get("deliveryId").is_some_and(|value| !value.is_null());
        if !delivery_present {
            return false;
        }
        let status = item
            .get("deliveryStatus")
            .and_then(Value::as_str)
            .or_else(|| {
                let delivery_id = item.get("deliveryId").and_then(Value::as_str)?;
                record
                    .get("deliveryStatuses")
                    .and_then(|statuses| statuses.get(delivery_id))
                    .and_then(Value::as_str)
            });
        status.is_some() && status != Some("queued") && status != Some("cancelled")
    };
    let started = |item: &Value| -> bool {
        let request_message_id = item.get("requestMessageId").and_then(Value::as_str);
        if let Some(request_id) = request_message_id
            && Some(request_id) != request_of.get(&text_of(item, "taskId")).map(|text| text.as_str()) {
            return false;
        }
        ran(item)
    };
    let held: HashSet<String> = assignments
        .iter()
        .filter(|item| started(item))
        .map(|item| text_of(item, "taskId"))
        .collect();
    let mut parent_of: HashMap<String, String> = HashMap::new();
    for task in &tasks {
        parent_of.insert(
            text_of(task, "id"),
            task.get("parentTaskId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        );
    }
    let legacy_ran: HashSet<String> = assignments
        .iter()
        .filter(|item| item.get("requestMessageId").is_none_or(Value::is_null) && ran(item))
        .map(|item| text_of(item, "taskId"))
        .collect();
    let under_legacy_run = |task: &Value| -> bool {
        let mut seen: HashSet<String> = HashSet::new();
        let mut current = task
            .get("parentTaskId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        while !current.is_empty() && !seen.contains(&current) {
            if legacy_ran.contains(&current) {
                return true;
            }
            seen.insert(current.clone());
            current = parent_of.get(&current).cloned().unwrap_or_default();
        }
        false
    };
    let mut begun: HashSet<String> = HashSet::new();
    for task in &filtered_tasks {
        let task_id = text_of(task, "id");
        let state = text_of(task, "state");
        if held.contains(&task_id)
            || (state != "queued" && state != "cancelled")
            || under_legacy_run(task)
        {
            begun.insert(text_of(task, "requestMessageId"));
        }
    }
    for item in &assignments {
        if let Some(request_id) = item.get("requestMessageId").and_then(Value::as_str)
            && requested.contains(request_id) && ran(item) {
            begun.insert(request_id.to_string());
        }
    }
    let mut pending_task_ids: Vec<Value> = Vec::new();
    for task in &filtered_tasks {
        if text_of(task, "state") == "queued"
            && !begun.contains(&text_of(task, "requestMessageId"))
        {
            pending_task_ids.push(Value::String(text_of(task, "id")));
        }
    }
    let mut begun_sorted: Vec<String> = begun.into_iter().collect();
    begun_sorted.sort();
    let begun_ids: Vec<Value> = begun_sorted
        .into_iter()
        .map(Value::String)
        .collect();
    let mut out = Map::new();
    out.insert("pendingTaskIds".to_string(), Value::Array(pending_task_ids));
    out.insert("begunRequestIds".to_string(), Value::Array(begun_ids));
    cs_value_result(Value::Object(out))
}

fn cs_op_event_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let event_type = record
        .get("eventType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let channel_present = flag("channelPresent");
    let code = if event_type == "conversation" {
        "conversation"
    } else if event_type == "turn-progress" && flag("runningTrue") {
        if !channel_present {
            "progressRunningNoChannel"
        } else if flag("loadedAgentMatches") {
            "progressRunningCapture"
        } else {
            "progressRunningSkip"
        }
    } else if event_type == "conversation-delta" {
        if channel_present {
            "deltaCapture"
        } else {
            "deltaNoChannel"
        }
    } else if event_type == "turn-completed" {
        if channel_present {
            "completedChannel"
        } else {
            "completedNoChannel"
        }
    } else if event_type == "turn-started" {
        if !channel_present {
            "startedNoChannel"
        } else if flag("originUnknown") {
            if flag("latePresent") {
                "startedUnknownLate"
            } else {
                "startedUnknown"
            }
        } else if record.get("assignmentDeliveryId").and_then(Value::as_str).is_some()
            && record.get("sessionExternalId").and_then(Value::as_str).is_some()
        {
            "startedAccepted"
        } else {
            "startedPlain"
        }
    } else if event_type == "turn-progress" {
        "progressChannel"
    } else if event_type == "queue-changed" {
        "queueChanged"
    } else {
        "ignore"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    cs_value_result(Value::Object(out))
}

fn cs_stopped_blocker(
    tasks: &[Value],
    task: &Value,
    seen: &mut std::collections::HashSet<String>,
) -> Option<Value> {
    let text_of = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let dependencies: Vec<String> = task
        .get("dependencies")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect()
        })
        .unwrap_or_default();
    for dependency_id in dependencies {
        if seen.contains(&dependency_id) {
            continue;
        }
        seen.insert(dependency_id.clone());
        let Some(dependency) = tasks
            .iter()
            .find(|item| text_of(item, "id") == dependency_id)
        else {
            continue;
        };
        let state = text_of(dependency, "state");
        if state == "failed" || state == "paused" {
            return Some(dependency.clone());
        }
        if let Some(deeper) = cs_stopped_blocker(tasks, dependency, seen) {
            return Some(deeper);
        }
    }
    None
}

fn cs_run_status(tasks: &[Value], has_assignment: bool) -> (String, Option<String>) {
    let text_of = |item: &Value, key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let error_of = |item: &Value| {
        item.get("error")
            .and_then(Value::as_str)
            .map(|text| text.to_string())
    };
    if tasks.is_empty() {
        return ("cancelled".to_string(), None);
    }
    if tasks.iter().any(|task| text_of(task, "state") == "running") {
        return ("running".to_string(), None);
    }
    let open: Vec<&Value> = tasks
        .iter()
        .filter(|task| {
            let state = text_of(task, "state");
            state == "queued" || state == "waiting"
        })
        .collect();
    if !open.is_empty() {
        let mut blockers: Vec<Option<Value>> = Vec::new();
        for task in &open {
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            blockers.push(cs_stopped_blocker(tasks, task, &mut seen));
        }
        if blockers.iter().any(|blocker| blocker.is_none()) {
            return (
                if has_assignment {
                    "running".to_string()
                } else {
                    "queued".to_string()
                },
                None,
            );
        }
        let blocker = blockers
            .iter()
            .flatten()
            .find(|task| text_of(task, "state") == "failed")
            .cloned()
            .or_else(|| blockers.iter().flatten().next().cloned());
        if let Some(blocker) = blocker {
            if text_of(&blocker, "state") == "failed" {
                return ("failed".to_string(), error_of(&blocker));
            }
            return ("needs-attention".to_string(), error_of(&blocker));
        }
    }
    if let Some(failed) = tasks.iter().find(|task| text_of(task, "state") == "failed") {
        return ("failed".to_string(), error_of(failed));
    }
    if let Some(paused) = tasks.iter().find(|task| text_of(task, "state") == "paused") {
        return ("needs-attention".to_string(), error_of(paused));
    }
    if tasks.iter().any(|task| {
        task.get("parentTaskId").is_none_or(Value::is_null) && text_of(task, "state") == "cancelled"
    }) {
        return ("cancelled".to_string(), None);
    }
    if let Some(reported) = tasks
        .iter()
        .find(|task| text_of(task, "state") == "completed" && error_of(task).is_some())
    {
        return ("failed".to_string(), error_of(reported));
    }
    ("succeeded".to_string(), None)
}

fn cs_op_reconcile_runs(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let tasks = record
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut statuses: Vec<Value> = Vec::new();
    if let Some(runs) = record.get("runs").and_then(Value::as_array) {
        for run in runs {
            let request_id = run.get("requestMessageId").and_then(Value::as_str);
            if request_id.is_none() || !flag(run, "committedOk") {
                statuses.push(Value::Null);
                continue;
            }
            let request_id = request_id.unwrap_or("");
            let owned: Vec<Value> = tasks
                .iter()
                .filter(|task| {
                    task.get("requestMessageId").and_then(Value::as_str) == Some(request_id)
                })
                .cloned()
                .collect();
            let (status, error) = cs_run_status(&owned, flag(run, "hasAssignment"));
            let mut entry = Map::new();
            entry.insert("status".to_string(), Value::String(status));
            entry.insert(
                "error".to_string(),
                error.map(Value::String).unwrap_or(Value::Null),
            );
            statuses.push(Value::Object(entry));
        }
    }
    let mut out = Map::new();
    out.insert("statuses".to_string(), Value::Array(statuses));
    cs_value_result(Value::Object(out))
}

fn cs_op_pending_return_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let action = if !flag("returnedFlag") {
        "skipNotReturned"
    } else if flag("handledFlag") {
        "skipHandled"
    } else if flag("pausedNoted") {
        "skipPausedNoted"
    } else if flag("movedFlag") {
        "skipMoved"
    } else if !flag("requestFound") || !flag("requesterFound") {
        "skipNoRequest"
    } else {
        "include"
    };
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    cs_value_result(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "pendingReturnDecision" => cs_op_pending_return_decision(&request),
        "syncQueueHolds" | "workBlocked" | "resourceHolds" | "pageWait" => scheduling::run(&request),
        "reconcileRuns" => cs_op_reconcile_runs(&request),
        "eventDecision" => cs_op_event_decision(&request),
        "withdrawPending" => cs_op_withdraw_pending(&request),
        _ => match decisions::run(&request) {
            Some(result) => result,
            None => Err("invalidRequest".to_string()),
        },
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_channel_service_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_channel_service_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
