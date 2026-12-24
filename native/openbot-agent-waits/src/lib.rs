use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn record_of<'a>(value: &'a Value, field: &str) -> Result<&'a Map<String, Value>, String> {
    match value.get(field) {
        Some(Value::Object(record)) => Ok(record),
        _ => Err(invalid()),
    }
}

fn map_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    match record.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn map_optional_string(
    record: &Map<String, Value>,
    field: &str,
) -> Result<Option<String>, String> {
    match record.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn map_bool(record: &Map<String, Value>, field: &str) -> Result<bool, String> {
    match record.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn pending_status_op(request: &Value) -> Result<Value, String> {
    let status = optional_string(request, "status")?;
    let pending = matches!(status.as_deref(), Some("queued" | "starting" | "running"));
    let mut result = Map::new();
    result.insert("pending".to_string(), Value::Bool(pending));
    Ok(Value::Object(result))
}

fn wait_summary_op(request: &Value) -> Result<Value, String> {
    let wait = record_of(request, "wait")?;
    let mut summary = Map::new();
    summary.insert(
        "waitId".to_string(),
        Value::String(map_string(wait, "id")?),
    );
    summary.insert(
        "note".to_string(),
        Value::String(map_string(wait, "note")?),
    );
    summary.insert(
        "openedAt".to_string(),
        Value::String(map_string(wait, "createdAt")?),
    );
    summary.insert(
        "routineId".to_string(),
        map_optional_string(wait, "routineId")?.map_or(Value::Null, Value::String),
    );
    summary.insert(
        "wokenAt".to_string(),
        map_optional_string(wait, "wokenAt")?.map_or(Value::Null, Value::String),
    );
    let mut result = Map::new();
    result.insert("summary".to_string(), Value::Object(summary));
    Ok(Value::Object(result))
}

fn prompt_text_op(request: &Value) -> Result<Value, String> {
    let waits = match request.get("waits") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let await_tool = required_string(request, "awaitTool")?;
    let close_tool = required_string(request, "closeTool")?;
    let text: Option<String> = if waits.is_empty() {
        None
    } else {
        let mut lines: Vec<String> = vec![
            "--- open waits that this run wakes ---".to_string(),
            format!(
                "You opened these waits with openbot.{await_tool}. Continue each request with what this run brings. When a request is done, or can no longer be done, tell the user and call openbot.{close_tool} with its wait id. To wait for the next run again, leave the wait open."
            ),
        ];
        for item in &waits {
            let Value::Object(wait) = item else {
                return Err(invalid());
            };
            lines.push(String::new());
            lines.push(format!("Wait ID: {}", map_string(wait, "id")?));
            lines.push(format!("Opened: {}", map_string(wait, "createdAt")?));
            lines.push(format!("Your note: {}", map_string(wait, "note")?));
            lines.push("The request it continues:".to_string());
            lines.push(map_string(wait, "requestText")?);
        }
        lines.push("--- end of open waits ---".to_string());
        Some(lines.join("\n"))
    };
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        text.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn wake_partition_op(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let run_task_id = optional_string(request, "runTaskId")?;
    let mut in_run: Vec<String> = Vec::new();
    let mut group_keys: Vec<Option<String>> = Vec::new();
    let mut group_ids: Vec<Vec<String>> = Vec::new();
    for item in &entries {
        let Value::Object(entry) = item else {
            return Err(invalid());
        };
        let id = map_string(entry, "id")?;
        let pending = map_bool(entry, "pending")?;
        if pending {
            continue;
        }
        let has_chat = map_bool(entry, "hasChat")?;
        if !has_chat {
            in_run.push(id);
            continue;
        }
        let chat = map_optional_string(entry, "requestChat")?;
        if chat == run_task_id {
            in_run.push(id);
            continue;
        }
        match group_keys.iter().position(|key| key == &chat) {
            Some(index) => group_ids[index].push(id),
            None => {
                group_keys.push(chat);
                group_ids.push(vec![id]);
            }
        }
    }
    let groups: Vec<Value> = group_keys
        .into_iter()
        .zip(group_ids)
        .map(|(key, ids)| {
            let mut group = Map::new();
            group.insert(
                "chat".to_string(),
                key.map_or(Value::Null, Value::String),
            );
            group.insert(
                "ids".to_string(),
                Value::Array(ids.into_iter().map(Value::String).collect()),
            );
            Value::Object(group)
        })
        .collect();
    let mut result = Map::new();
    result.insert(
        "inRun".to_string(),
        Value::Array(in_run.into_iter().map(Value::String).collect()),
    );
    result.insert("groups".to_string(), Value::Array(groups));
    Ok(Value::Object(result))
}

fn side_thread_op(request: &Value) -> Result<Value, String> {
    let exists = required_bool(request, "exists")?;
    let pending = required_bool(request, "pending")?;
    let task_id = optional_string(request, "taskId")?;
    let is_side = required_bool(request, "isSideThread")?;
    let selected: Option<String> = if !exists || pending {
        None
    } else {
        match task_id {
            Some(task) if is_side => Some(task),
            _ => None,
        }
    };
    let mut result = Map::new();
    result.insert(
        "taskId".to_string(),
        selected.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn aw_op_await_event_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let continued_count = record
        .get("continuedCount")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let code = if !flag("parseOk") {
        "parseFail"
    } else if flag("inExecutionThread") {
        "ownChat"
    } else if continued_count > 0.0 {
        "continued"
    } else if !flag("requestFound") {
        "noRequest"
    } else if flag("routineBlocked") {
        "routineGone"
    } else if !flag("hasRoutine") {
        "noRoutine"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "awaitEventDecision" => aw_op_await_event_decision(&request),
        "pendingStatus" => pending_status_op(&request),
        "waitSummary" => wait_summary_op(&request),
        "promptText" => prompt_text_op(&request),
        "wakePartition" => wake_partition_op(&request),
        "sideThread" => side_thread_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_waits_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_waits_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
