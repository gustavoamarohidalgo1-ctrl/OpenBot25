use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn plan_step_status(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) if text == "completed" => "completed".to_string(),
        Some(Value::String(text)) if text == "inProgress" || text == "in_progress" => {
            "inProgress".to_string()
        }
        _ => "pending".to_string(),
    }
}

fn string_field(record: &Map<String, Value>, field: &str) -> Option<String> {
    match record.get(field) {
        Some(Value::String(text)) => Option::Some(text.clone()),
        _ => None,
    }
}

fn null_result() -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("null".to_string()));
    Value::Object(result)
}

fn plan_from_notification(request: &Value) -> Result<Value, String> {
    let params = request.get("params").ok_or_else(invalid)?;
    let Some(params_record) = params.as_object() else {
        return Ok(null_result());
    };
    let Some(Value::Array(entries)) = params_record.get("plan") else {
        return Ok(null_result());
    };
    let mut steps: Vec<Value> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(entry_record) = entry.as_object() else { continue };
        let Some(step_text) = string_field(entry_record, "step") else { continue };
        let mut step = Map::new();
        step.insert("id".to_string(), Value::String(index.to_string()));
        step.insert("text".to_string(), Value::String(step_text));
        step.insert(
            "status".to_string(),
            Value::String(plan_step_status(entry_record.get("status"))),
        );
        if let Some(active) = string_field(entry_record, "activeText")
            && !active.is_empty()
        {
            step.insert("activeText".to_string(), Value::String(active));
        }
        steps.push(Value::Object(step));
    }
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("plan".to_string()));
    result.insert(
        "explanation".to_string(),
        string_field(params_record, "explanation")
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    result.insert("steps".to_string(), Value::Array(steps));
    Ok(Value::Object(result))
}

fn acp_steps_from(entries: &[Value]) -> Vec<Value> {
    let mut steps: Vec<Value> = Vec::new();
    for entry in entries {
        let Some(record) = entry.as_object() else { continue };
        let Some(content) = string_field(record, "content") else { continue };
        let mut step = Map::new();
        step.insert("step".to_string(), Value::String(content));
        step.insert(
            "status".to_string(),
            Value::String(plan_step_status(record.get("status"))),
        );
        steps.push(Value::Object(step));
    }
    steps
}

fn acp_plan_steps(request: &Value) -> Result<Value, String> {
    let entries = request.get("entries").ok_or_else(invalid)?;
    let steps = match entries {
        Value::Array(items) => acp_steps_from(items),
        _ => Vec::new(),
    };
    let mut result = Map::new();
    result.insert("steps".to_string(), Value::Array(steps));
    Ok(Value::Object(result))
}

fn acp_tool_plan_steps(request: &Value) -> Result<Value, String> {
    let raw = request.get("rawOutput").ok_or_else(invalid)?;
    let Some(raw_record) = raw.as_object() else {
        return Ok(null_result());
    };
    let Some(metadata) = raw_record.get("metadata").and_then(Value::as_object) else {
        return Ok(null_result());
    };
    let Some(Value::Array(todos)) = metadata.get("todos") else {
        return Ok(null_result());
    };
    let kept: Vec<Value> = todos
        .iter()
        .filter(|todo| {
            !(matches!(todo, Value::Object(record) if record.get("status") == Some(&Value::String("cancelled".to_string()))))
        })
        .cloned()
        .collect();
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("steps".to_string()));
    result.insert("steps".to_string(), Value::Array(acp_steps_from(&kept)));
    Ok(Value::Object(result))
}

fn set_step(steps: &mut Vec<Value>, id: &str, step: Value) {
    for entry in steps.iter_mut() {
        if let Some(pair) = entry.as_array_mut()
            && pair.first().and_then(Value::as_str) == Some(id)
        {
            if pair.len() > 1 {
                pair[1] = step;
            } else {
                pair.push(step);
            }
            return;
        }
    }
    steps.push(serde_json::json!([id, step]));
}

fn fold_result(kind: &str, steps: Vec<Value>, creates: Vec<Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(serde_json::json!({
        "kind": kind,
        "steps": steps,
        "creates": creates,
    }).to_string()));
    Ok(Value::Object(result))
}

fn fold_claude_plan(request: &Value) -> Result<Value, String> {
    let empty_steps: Vec<Value> = Vec::new();
    let steps_in = request.get("steps").and_then(Value::as_array).unwrap_or(&empty_steps);
    let mut steps: Vec<Value> = steps_in.clone();
    let empty_creates: Vec<Value> = Vec::new();
    let mut creates: Vec<Value> = request.get("creates").and_then(Value::as_array).cloned().unwrap_or_else(|| empty_creates.clone());
    let call_name = string_field(request.as_object().ok_or_else(invalid)?, "callName").unwrap_or_default();
    let call_id = string_field(request.as_object().ok_or_else(invalid)?, "callId").unwrap_or_default();
    let empty_input = serde_json::Map::new();
    let input = request
        .get("input")
        .and_then(Value::as_object)
        .unwrap_or(&empty_input);
    if call_name == "TodoWrite" {
        let Some(todos) = input.get("todos").and_then(Value::as_array) else {
            return fold_result("null", Vec::new(), Vec::new());
        };
        steps.clear();
        creates.clear();
        for (index, todo) in todos.iter().enumerate() {
            let Some(todo_record) = todo.as_object() else {
                continue;
            };
            let Some(content) = string_field(todo_record, "content") else {
                continue;
            };
            let mut step = serde_json::json!({
                "step": content,
                "status": plan_step_status(todo_record.get("status")),
            });
            if let Some(active) = string_field(todo_record, "activeForm")
                && let Some(record) = step.as_object_mut()
            {
                record.insert("activeText".to_string(), Value::String(active));
            }
            steps.push(serde_json::json!([format!("todo-{index}"), step]));
        }
        return fold_result("steps", steps, creates);
    }
    if call_name == "TaskCreate" {
        let Some(subject) = string_field(input, "subject") else {
            return fold_result("null", Vec::new(), Vec::new());
        };
        let mut step = serde_json::json!({ "step": subject, "status": "pending" });
        if let Some(active) = string_field(input, "activeForm")
            && let Some(record) = step.as_object_mut()
        {
            record.insert("activeText".to_string(), Value::String(active));
        }
        set_step(&mut steps, &call_id, step);
        creates.push(Value::String(call_id.clone()));
        return fold_result("steps", steps, creates);
    }
    if call_name == "TaskUpdate" {
        let Some(task_id) = string_field(input, "taskId") else {
            return fold_result("null", Vec::new(), Vec::new());
        };
        let existing = steps.iter().find(|entry| {
            entry.as_array().and_then(|pair| pair.first()).and_then(Value::as_str) == Some(task_id.as_str())
        });
        let current: Value = match existing {
            Some(entry) => entry.as_array().and_then(|pair| pair.get(1)).cloned().unwrap_or(Value::Null),
            None => match string_field(input, "subject") {
                Some(subject) => serde_json::json!({ "step": subject, "status": "pending" }),
                None => return fold_result("untracked", Vec::new(), Vec::new()),
            },
        };
        if input.get("status").and_then(Value::as_str) == Some("deleted") {
            steps.retain(|entry| {
                entry.as_array().and_then(|pair| pair.first()).and_then(Value::as_str) != Some(task_id.as_str())
            });
            return fold_result("steps", steps, creates);
        }
        let current_step = current.get("step").and_then(Value::as_str).unwrap_or("").to_string();
        let step_text = string_field(input, "subject").unwrap_or(current_step);
        let status = if input.get("status").is_none() {
            current.get("status").and_then(Value::as_str).unwrap_or("pending").to_string()
        } else {
            plan_step_status(input.get("status"))
        };
        let mut step = serde_json::json!({ "step": step_text, "status": status });
        let active_text = string_field(input, "activeForm")
            .or_else(|| current.get("activeText").and_then(Value::as_str).map(|text| text.to_string()));
        if let Some(active) = active_text
            && let Some(record) = step.as_object_mut()
        {
            record.insert("activeText".to_string(), Value::String(active));
        }
        set_step(&mut steps, &task_id, step);
        return fold_result("steps", steps, creates);
    }
    fold_result("null", Vec::new(), Vec::new())
}

fn pu_op_fold_claude_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut result = Map::new();
    if record.get("createsHas") != Some(&Value::Bool(true)) {
        result.insert("value".to_string(), Value::String("noop".to_string()));
        return Ok(Value::Object(result));
    }
    let Some(task_id) = record.get("taskId").and_then(Value::as_str) else {
        result.insert("value".to_string(), Value::String("noop".to_string()));
        return Ok(Value::Object(result));
    };
    let tool_use_id = record.get("toolUseId").and_then(Value::as_str).unwrap_or("");
    if task_id == tool_use_id || record.get("stepsHas") != Some(&Value::Bool(true)) {
        result.insert("value".to_string(), Value::String("noop".to_string()));
        return Ok(Value::Object(result));
    }
    let steps = record.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
    let renamed: Vec<Value> = steps
        .iter()
        .map(|entry| {
            let items = entry.as_array().cloned().unwrap_or_default();
            let id = items.first().and_then(Value::as_str).unwrap_or("").to_string();
            let next_id = if id == tool_use_id {
                task_id.to_string()
            } else {
                id
            };
            Value::Array(vec![
                Value::String(next_id),
                items.get(1).cloned().unwrap_or(Value::Null),
            ])
        })
        .collect();
    let mut out = Map::new();
    out.insert("value".to_string(), Value::Array(renamed));
    Ok(Value::Object(out))
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "foldClaudePlanResult" => pu_op_fold_claude_plan(&request),
        "planFromNotification" => plan_from_notification(&request),
        "acpPlanSteps" => acp_plan_steps(&request),
        "acpToolPlanSteps" => acp_tool_plan_steps(&request),
        "foldClaudePlan" => fold_claude_plan(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_plan_updates_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_plan_updates_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
