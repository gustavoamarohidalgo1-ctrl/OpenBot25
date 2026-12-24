use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field(record: &Map<String, Value>, name: &str) -> Result<Value, String> {
    record.get(name).cloned().ok_or_else(|| "invalidRequest".to_string())
}

fn check_string(value: &Value) -> Result<(), String> {
    match value {
        Value::String(_) => Ok(()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn check_nullable_string(value: &Value) -> Result<(), String> {
    match value {
        Value::String(_) | Value::Null => Ok(()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn check_number(value: &Value) -> Result<(), String> {
    match value {
        Value::Number(_) => Ok(()),
        _ => Err("invalidRequest".to_string()),
    }
}

enum FieldKind {
    Text,
    NullableText,
    Number,
}

fn pick(record: &Map<String, Value>, fields: &[(&str, FieldKind)]) -> Result<Value, String> {
    let mut out = Map::new();
    for (name, kind) in fields {
        let value = field(record, name)?;
        match kind {
            FieldKind::Text => check_string(&value)?,
            FieldKind::NullableText => check_nullable_string(&value)?,
            FieldKind::Number => check_number(&value)?,
        }
        out.insert(name.to_string(), value);
    }
    Ok(Value::Object(out))
}

fn run_fields() -> Vec<(&'static str, FieldKind)> {
    vec![
        ("id", FieldKind::Text),
        ("workflowId", FieldKind::Text),
        ("number", FieldKind::Number),
        ("triggerNodeId", FieldKind::NullableText),
        ("source", FieldKind::Text),
        ("status", FieldKind::Text),
        ("error", FieldKind::NullableText),
        ("startedAt", FieldKind::Text),
        ("endedAt", FieldKind::NullableText),
    ]
}

fn step_fields() -> Vec<(&'static str, FieldKind)> {
    vec![
        ("id", FieldKind::Text),
        ("workflowId", FieldKind::Text),
        ("runId", FieldKind::NullableText),
        ("nodeId", FieldKind::Text),
        ("attempt", FieldKind::Number),
        ("agentId", FieldKind::NullableText),
        ("status", FieldKind::Text),
        ("output", FieldKind::NullableText),
        ("branch", FieldKind::NullableText),
        ("error", FieldKind::NullableText),
        ("startedAt", FieldKind::NullableText),
        ("endedAt", FieldKind::NullableText),
    ]
}

fn ts_required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn ts_required_number(row: &Map<String, Value>, key: &str) -> Result<f64, String> {
    match row.get(key).and_then(Value::as_f64) {
        Some(value) if value.is_finite() => Ok(value),
        _ => Err("invalidRequest".to_string()),
    }
}

fn ts_optional_string(row: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(Value::Null) => Ok(None),
        _ => Err("invalidRequest".to_string()),
    }
}

fn ts_checked(row: &Map<String, Value>, key: &str, allowed: &[String]) -> Result<String, String> {
    let value = ts_required_string(row, key)?;
    if allowed.contains(&value) {
        Ok(value)
    } else {
        Err("invalidRequest".to_string())
    }
}

fn to_step_op(request: &Value) -> Result<Value, String> {
    let row = request.get("row").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let string_list = |key: &str| -> Vec<String> {
        request
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
            .unwrap_or_default()
    };
    let kinds = string_list("kinds");
    let statuses = string_list("statuses");
    let optional_value = |key: &str| -> Result<Value, String> {
        Ok(ts_optional_string(&row, key)?.map_or(Value::Null, Value::String))
    };
    let rendered = serde_json::json!({
        "id": ts_required_string(&row, "step_id")?,
        "workflowId": ts_required_string(&row, "workflow_id")?,
        "runId": optional_value("run_id")?,
        "nodeId": ts_required_string(&row, "node_id")?,
        "attempt": ts_required_number(&row, "attempt")?,
        "kind": ts_checked(&row, "kind", &kinds)?,
        "agentId": optional_value("agent_id")?,
        "status": ts_checked(&row, "status", &statuses)?,
        "deliveryId": optional_value("delivery_id")?,
        "turnId": optional_value("turn_id")?,
        "input": ts_required_string(&row, "input")?,
        "settings": request.get("settings").cloned().unwrap_or(Value::Null),
        "sources": request.get("sources").cloned().unwrap_or(Value::Null),
        "output": optional_value("output")?,
        "branch": request.get("branch").cloned().unwrap_or(Value::Null),
        "error": optional_value("error")?,
        "startedAt": optional_value("started_at")?,
        "endedAt": optional_value("ended_at")?,
        "createdAt": ts_required_string(&row, "created_at")?,
        "sequence": ts_required_number(&row, "sequence")?,
    });
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(rendered.to_string()));
    Ok(Value::Object(out))
}

fn rs_op_to_run(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let fields = record.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    for key in [
        "id",
        "workflowId",
        "number",
        "triggerNodeId",
        "fromNodeId",
        "source",
        "status",
        "error",
        "startedAt",
        "endedAt",
        "scheduledFor",
        "payload",
    ] {
        out.insert(key.to_string(), fields.get(key).cloned().unwrap_or(Value::Null));
    }
    out.insert(
        "graph".to_string(),
        record.get("graph").cloned().unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn rs_op_to_output(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let fields = record.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    for key in ["stepId", "connectionId", "placeId", "text", "status", "reason"] {
        out.insert(key.to_string(), fields.get(key).cloned().unwrap_or(Value::Null));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("toRun") => rs_op_to_run(&request),
        Some("toOutput") => rs_op_to_output(&request),
        Some("toStep") => to_step_op(&request),
        Some("openStatus") => {
            let status = match record.get("status") {
                Some(Value::String(value)) => value.as_str(),
                _ => return Err("invalidRequest".to_string()),
            };
            let kind = match record.get("kind") {
                Some(Value::String(value)) => value.as_str(),
                _ => return Err("invalidRequest".to_string()),
            };
            let open = match kind {
                "step" => matches!(status, "running" | "approval"),
                "run" => matches!(status, "running" | "approval" | "stopping"),
                _ => return Err("invalidRequest".to_string()),
            };
            let mut out = Map::new();
            out.insert("open".to_string(), Value::Bool(open));
            Ok(Value::Object(out))
        }
        Some("runCursor") => {
            let before = record
                .get("before")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let (started_at, run_id) = match before.rfind('|') {
                Some(bar) => (&before[..bar], &before[bar + 1..]),
                None => (before, ""),
            };
            let mut out = Map::new();
            out.insert("startedAt".to_string(), Value::String(started_at.to_string()));
            out.insert("runId".to_string(), Value::String(run_id.to_string()));
            Ok(Value::Object(out))
        }
        Some("stepSourcesValid") => {
            let is_array = record.get("isArray").and_then(Value::as_bool).unwrap_or(false);
            let flags = record
                .get("flags")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let valid = is_array && flags.iter().all(|flag| flag.as_bool() == Some(true));
            let mut out = Map::new();
            out.insert("valid".to_string(), Value::Bool(valid));
            Ok(Value::Object(out))
        }
        Some("branchPick") => {
            let value = record.get("value").and_then(Value::as_str);
            let branches = record
                .get("branches")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let picked = value.filter(|candidate| {
                branches
                    .iter()
                    .any(|branch| branch.as_str() == Some(*candidate))
            });
            let mut out = Map::new();
            out.insert(
                "branch".to_string(),
                picked.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            Ok(Value::Object(out))
        }
        Some("publicRun") => {
            let run_record = record.get("run").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
            pick(run_record, &run_fields())
        }
        Some("publicStep") => {
            let step_record = record
                .get("step")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            pick(step_record, &step_fields())
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_run_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_run_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
