use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn nullable_string(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(other) => Value::String(js_string(Some(other))),
    }
}

fn js_number(value: Option<&Value>) -> Result<f64, String> {
    match value {
        None => Err("invalidRequest".to_string()),
        Some(Value::Null) => Ok(0.0),
        Some(Value::Bool(flag)) => Ok(if *flag { 1.0 } else { 0.0 }),
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(0.0);
            }
            let parsed: f64 = trimmed.parse().map_err(|_| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        Some(Value::Array(_) | Value::Object(_)) => Err("invalidRequest".to_string()),
    }
}

fn number_value(value: Option<&Value>) -> Result<Value, String> {
    let number = js_number(value)?;
    if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_992.0 {
        return Ok(Value::Number(serde_json::Number::from(number as i64)));
    }
    serde_json::Number::from_f64(number)
        .map(Value::Number)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn row_of(record: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn field_string(out: &mut Map<String, Value>, row: &Map<String, Value>, out_key: &str, row_key: &str) {
    out.insert(
        out_key.to_string(),
        Value::String(js_string(row.get(row_key))),
    );
}

fn link(row: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    field_string(&mut out, row, "id", "link_id");
    field_string(&mut out, row, "routineId", "routine_id");
    field_string(&mut out, row, "fromAgentId", "from_agent_id");
    field_string(&mut out, row, "toAgentId", "to_agent_id");
    field_string(&mut out, row, "instruction", "instruction");
    field_string(&mut out, row, "createdAt", "created_at");
    Value::Object(out)
}

fn step(row: &Map<String, Value>, statuses: &[String]) -> Value {
    let status = match row.get("status") {
        Some(Value::String(text)) if statuses.iter().any(|known| known == text) => text.clone(),
        _ => "failed".to_string(),
    };
    let mut out = Map::new();
    field_string(&mut out, row, "id", "step_id");
    field_string(&mut out, row, "runId", "run_id");
    field_string(&mut out, row, "agentId", "agent_id");
    out.insert(
        "deliveryId".to_string(),
        nullable_string(row.get("delivery_id")),
    );
    field_string(&mut out, row, "input", "input");
    out.insert("output".to_string(), nullable_string(row.get("output")));
    out.insert("status".to_string(), Value::String(status));
    out.insert("error".to_string(), nullable_string(row.get("error")));
    field_string(&mut out, row, "createdAt", "created_at");
    field_string(&mut out, row, "updatedAt", "updated_at");
    Value::Object(out)
}

fn rf_op_connect_problem(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let owner = record.get("ownerAgentId").and_then(Value::as_str).unwrap_or("");
    let from = record.get("fromAgentId").and_then(Value::as_str).unwrap_or("");
    let to = record.get("toAgentId").and_then(Value::as_str).unwrap_or("");
    let links = record.get("links").and_then(Value::as_array).cloned().unwrap_or_default();
    let problem: Option<&str> = if from == to {
        Some("same-agent")
    } else if to == owner {
        Some("into-owner")
    } else if record.get("fromPresent") != Some(&Value::Bool(true)) {
        Some("not-on-path")
    } else if links.iter().any(|link| {
        link.get("fromAgentId").and_then(Value::as_str) == Some(from)
            && link.get("toAgentId").and_then(Value::as_str) == Some(to)
    }) {
        Some("duplicate")
    } else {
        let mut seen: Vec<String> = Vec::new();
        let mut queue: Vec<String> = vec![to.to_string()];
        let mut head = 0usize;
        let mut found = false;
        while head < queue.len() {
            let next = queue[head].clone();
            head += 1;
            if next == from {
                found = true;
                break;
            }
            if seen.contains(&next) {
                continue;
            }
            seen.push(next.clone());
            for link in &links {
                if link.get("fromAgentId").and_then(Value::as_str) == Some(next.as_str()) {
                    if let Some(target) = link.get("toAgentId").and_then(Value::as_str) {
                        queue.push(target.to_string());
                    }
                }
            }
        }
        if found { Some("cycle") } else { None }
    };
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        problem.map(|text| Value::String(text.to_string())).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn run(
    row: &Map<String, Value>,
    sources: &[String],
    statuses: &[String],
) -> Value {
    let kind = match row.get("run_kind") {
        Some(Value::String(text)) if text == "scheduled" => "scheduled",
        _ => "manual",
    };
    let status = match row.get("status") {
        Some(Value::String(text)) if statuses.iter().any(|known| known == text) => text.clone(),
        _ => "failed".to_string(),
    };
    let mut out = Map::new();
    field_string(&mut out, row, "id", "run_id");
    field_string(&mut out, row, "routineId", "routine_id");
    field_string(&mut out, row, "agentId", "agent_id");
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    if let Some(Value::String(text)) = row.get("run_source")
        && sources.iter().any(|known| known == text)
    {
        out.insert("source".to_string(), Value::String(text.clone()));
    }
    field_string(&mut out, row, "routineName", "routine_name");
    field_string(&mut out, row, "scheduledFor", "scheduled_for");
    field_string(&mut out, row, "instruction", "instruction");
    out.insert(
        "deliveryId".to_string(),
        nullable_string(row.get("delivery_id")),
    );
    out.insert("status".to_string(), Value::String(status));
    out.insert("error".to_string(), nullable_string(row.get("error")));
    field_string(&mut out, row, "createdAt", "created_at");
    Value::Object(out)
}

fn rf_value_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn rf_op_flow_depths(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let owner = record.get("ownerAgentId").and_then(Value::as_str).unwrap_or("").to_string();
    let links = record.get("links").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut depths: Vec<(String, i64)> = vec![(owner.clone(), 0)];
    let mut queue: Vec<String> = vec![owner];
    let mut head = 0usize;
    while head < queue.len() {
        let next = queue[head].clone();
        head += 1;
        let current = depths
            .iter()
            .find(|(id, _)| *id == next)
            .map(|(_, depth)| *depth)
            .unwrap_or(0);
        for link in &links {
            if link.get("fromAgentId").and_then(Value::as_str) != Some(next.as_str()) {
                continue;
            }
            let Some(to) = link.get("toAgentId").and_then(Value::as_str) else {
                continue;
            };
            let existing = depths
                .iter()
                .find(|(id, _)| id == to)
                .map(|(_, depth)| *depth)
                .unwrap_or(-1);
            if existing >= current + 1 {
                continue;
            }
            if let Some(slot) = depths.iter_mut().find(|(id, _)| id == to) {
                slot.1 = current + 1;
            } else {
                depths.push((to.to_string(), current + 1));
            }
            queue.push(to.to_string());
        }
    }
    let rendered: Vec<Value> = depths
        .into_iter()
        .map(|(id, depth)| Value::Array(vec![Value::String(id), Value::from(depth)]))
        .collect();
    rf_value_result(&Value::Array(rendered).to_string())
}

fn run_request(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let row = row_of(record)?;
    match record.get("op").and_then(Value::as_str) {
        Some("routineFlowConnectProblem") => rf_op_connect_problem(&request),
        Some("routineFlowDepths") => rf_op_flow_depths(&request),
        Some("link") => {
            let mut out = Map::new();
            out.insert("link".to_string(), link(row));
            Ok(Value::Object(out))
        }
        Some("step") => {
            let statuses = string_list(record, "statuses")?;
            let mut out = Map::new();
            out.insert("step".to_string(), step(row, &statuses));
            Ok(Value::Object(out))
        }
        Some("run") => {
            let sources = string_list(record, "sources")?;
            let statuses = string_list(record, "statuses")?;
            let mut out = Map::new();
            out.insert("run".to_string(), run(row, &sources, &statuses));
            Ok(Value::Object(out))
        }
        Some("position") => {
            let mut out = Map::new();
            out.insert(
                "nodeKey".to_string(),
                Value::String(js_string(row.get("node_key"))),
            );
            out.insert("x".to_string(), number_value(row.get("x"))?);
            out.insert("y".to_string(), number_value(row.get("y"))?);
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_flow_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_flow_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run_request(value) {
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
