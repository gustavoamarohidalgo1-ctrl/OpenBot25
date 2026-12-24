use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn required_number(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(Value::Number(number.clone()))
            } else {
                Err("invalidRequest".to_string())
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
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

fn ws_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn ws_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn ws_js_number(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                0.0
            } else if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16).map(|number| number as f64).unwrap_or(f64::NAN)
            } else {
                trimmed.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
        Some(Value::Bool(flag)) => {
            if *flag { 1.0 } else { 0.0 }
        }
        Some(Value::Null) => 0.0,
        _ => f64::NAN,
    }
}

fn ws_number_value(number: f64) -> Value {
    if number.is_finite() && number.fract() == 0.0 && number.abs() < 9.0e15 {
        Value::from(number as i64)
    } else {
        serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
    }
}

fn ws_identifier(record: &Map<String, Value>, key: &str, limit: i64) -> bool {
    record.get(key).and_then(Value::as_str).is_some_and(|text| {
        !text.is_empty() && (text.chars().count() as i64) <= limit
    })
}

fn ws_op_by_workflow(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for row in &rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let workflow_id = match record.get("workflow_id") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err("invalidRequest".to_string()),
        };
        match groups.iter_mut().find(|(known, _)| *known == workflow_id) {
            Some((_, list)) => list.push(row.clone()),
            None => groups.push((workflow_id, vec![row.clone()])),
        }
    }
    let mut out = Map::new();
    for (key, list) in groups {
        out.insert(key, Value::Array(list));
    }
    ws_string_result(Value::Object(out).to_string())
}

fn ws_op_placeholder(request: &Value) -> Result<Value, String> {
    let row = request.get("row").and_then(Value::as_object).cloned().unwrap_or_default();
    let x = ws_js_number(row.get("x"));
    let y = ws_js_number(row.get("y"));
    let at = if x.is_finite() && y.is_finite() {
        (x, y)
    } else {
        (0.0, 0.0)
    };
    let limit = request.get("identifierLimit").and_then(Value::as_i64).unwrap_or(128);
    if !ws_identifier(&row, "node_id", limit) {
        return ws_string_result("null".to_string());
    }
    let mut at_out = Map::new();
    at_out.insert("x".to_string(), ws_number_value(at.0));
    at_out.insert("y".to_string(), ws_number_value(at.1));
    let mut out = Map::new();
    out.insert("id".to_string(), row.get("node_id").cloned().unwrap_or(Value::Null));
    out.insert("kind".to_string(), Value::String("note".to_string()));
    out.insert("at".to_string(), Value::Object(at_out));
    out.insert("locked".to_string(), Value::Bool(true));
    out.insert("fields".to_string(), Value::Object(Map::new()));
    ws_string_result(Value::Object(out).to_string())
}

fn ws_read_json_object(request: &Value, key: &str) -> Option<Value> {
    let text = request.get(key).and_then(Value::as_str)?;
    let parsed: Value = serde_json::from_str(text).ok()?;
    if parsed.is_object() {
        Some(parsed)
    } else {
        None
    }
}

fn ws_op_to_node(request: &Value) -> Result<Value, String> {
    let row = request.get("row").and_then(Value::as_object).cloned().unwrap_or_default();
    let limit = request.get("identifierLimit").and_then(Value::as_i64).unwrap_or(128);
    let kinds: Vec<String> = match request.get("nodeKinds") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let kind = ws_text(&row, "kind");
    if !ws_identifier(&row, "node_id", limit) || !kinds.contains(&kind) {
        return ws_string_result("null".to_string());
    }
    let x = ws_js_number(row.get("x"));
    let y = ws_js_number(row.get("y"));
    if !x.is_finite() || !y.is_finite() {
        return ws_string_result("null".to_string());
    }
    let fields = match ws_read_json_object(&row_as_value(&row), "fields_json") {
        Some(value) => value,
        None => return ws_string_result("null".to_string()),
    };
    let schedule_present = row.get("schedule_json").is_some_and(|value| !value.is_null());
    let schedule_valid = request.get("scheduleValid") == Some(&Value::Bool(true));
    if schedule_present && (!schedule_valid || kind != "trigger") {
        return ws_string_result("null".to_string());
    }
    let optional = |key: &str| -> Option<Value> {
        match row.get(key) {
            None | Some(Value::Null) => None,
            Some(value) => Some(ws_number_value(ws_js_number(Some(value)))),
        }
    };
    let width = optional("width");
    let height = optional("height");
    let font = optional("font");
    let mut out = Map::new();
    out.insert("id".to_string(), row.get("node_id").cloned().unwrap_or(Value::Null));
    out.insert("kind".to_string(), Value::String(kind));
    let mut at_out = Map::new();
    at_out.insert("x".to_string(), ws_number_value(x));
    at_out.insert("y".to_string(), ws_number_value(y));
    out.insert("at".to_string(), Value::Object(at_out));
    if width.is_some() || height.is_some() || font.is_some() {
        let mut size = Map::new();
        if let Some(value) = width {
            size.insert("width".to_string(), value);
        }
        if let Some(value) = height {
            size.insert("height".to_string(), value);
        }
        if let Some(value) = font {
            size.insert("font".to_string(), value);
        }
        out.insert("size".to_string(), Value::Object(size));
    }
    if row.get("locked") == Some(&Value::from(1)) {
        out.insert("locked".to_string(), Value::Bool(true));
    }
    out.insert("fields".to_string(), fields);
    if schedule_present
        && let Some(schedule) = ws_read_json_object(&row_as_value(&row), "schedule_json") {
            out.insert("schedule".to_string(), schedule);
        }
    ws_string_result(Value::Object(out).to_string())
}

fn row_as_value(record: &Map<String, Value>) -> Value {
    Value::Object(record.clone())
}

fn ws_op_to_edge(request: &Value) -> Result<Value, String> {
    let row = request.get("row").and_then(Value::as_object).cloned().unwrap_or_default();
    let limit = request.get("identifierLimit").and_then(Value::as_i64).unwrap_or(128);
    let port_types: Vec<String> = match request.get("portTypes") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let branches: Vec<String> = match request.get("branches") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let from_ok = ws_identifier(&row, "from_node_id", limit);
    let to_ok = ws_identifier(&row, "to_node_id", limit);
    let same = ws_text(&row, "from_node_id") == ws_text(&row, "to_node_id");
    let port_type = ws_text(&row, "port_type");
    let branch_ok = match row.get("branch") {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => branches.contains(text),
        Some(_) => false,
    };
    if !ws_identifier(&row, "edge_id", limit) || !from_ok || !to_ok || same || !port_types.contains(&port_type) || !branch_ok {
        return ws_string_result("null".to_string());
    }
    let mut out = Map::new();
    out.insert("id".to_string(), row.get("edge_id").cloned().unwrap_or(Value::Null));
    out.insert("from".to_string(), row.get("from_node_id").cloned().unwrap_or(Value::Null));
    out.insert("to".to_string(), row.get("to_node_id").cloned().unwrap_or(Value::Null));
    out.insert("type".to_string(), Value::String(port_type));
    if let Some(branch) = row.get("branch").filter(|value| !value.is_null()) {
        out.insert("branch".to_string(), branch.clone());
    }
    ws_string_result(Value::Object(out).to_string())
}

fn ws_op_trigger_kind(request: &Value) -> Result<Value, String> {
    let node = request.get("node").and_then(Value::as_object).cloned().unwrap_or_default();
    if ws_text(&node, "kind") != "trigger" {
        return ws_string_result("null".to_string());
    }
    let fields = node.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let value = match fields.get("trigger") {
        Some(Value::String(text)) => text.clone(),
        _ => "manual".to_string(),
    };
    let kinds: Vec<String> = match request.get("triggerKinds") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    if kinds.contains(&value) {
        ws_string_result(value)
    } else {
        ws_string_result("null".to_string())
    }
}

fn ws_op_assert_known_changed(request: &Value) -> Result<Value, String> {
    let unknowns = request.get("unknowns").and_then(Value::as_array).cloned().unwrap_or_default();
    let saved = request.get("saved").and_then(Value::as_array).cloned().unwrap_or_default();
    let changed = unknowns.iter().any(|entry| {
        let Some(record) = entry.as_object() else {
            return false;
        };
        let name = ws_text(record, "name");
        let value = record.get("value").cloned().unwrap_or(Value::Null);
        !saved.iter().any(|old| {
            let Some(old_record) = old.as_object() else {
                return false;
            };
            ws_text(old_record, "id") == ws_text(record, "nodeId")
                && ws_text(old_record, "kind") == ws_text(record, "nodeKind")
                && old_record
                    .get("fields")
                    .and_then(Value::as_object)
                    .and_then(|fields| fields.get(&name))
                    .cloned()
                    .unwrap_or(Value::Null)
                    == value
        })
    });
    ws_string_result(if changed { "true".to_string() } else { "false".to_string() })
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let empty_row = Map::new();
    let row = record.get("row").and_then(Value::as_object).unwrap_or(&empty_row);
    match record.get("op").and_then(Value::as_str) {
        Some("byWorkflow") => ws_op_by_workflow(&request),
        Some("placeholder") => ws_op_placeholder(&request),
        Some("toNode") => ws_op_to_node(&request),
        Some("toEdge") => ws_op_to_edge(&request),
        Some("triggerKind") => ws_op_trigger_kind(&request),
        Some("assertKnownChanged") => ws_op_assert_known_changed(&request),
        Some("graphParts") => {
            let js_number = |value: Option<&Value>| -> f64 {
                match value {
                    None | Some(Value::Null) => f64::NAN,
                    Some(Value::Bool(flag)) => {
                        if *flag {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
                    Some(Value::String(text)) => {
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            0.0
                        } else {
                            trimmed.parse::<f64>().unwrap_or(f64::NAN)
                        }
                    }
                    Some(_) => f64::NAN,
                }
            };
            let read_json = |text: Option<&Value>| -> Value {
                match text.and_then(Value::as_str) {
                    Some(raw) => serde_json::from_str::<Value>(raw).unwrap_or(Value::Null),
                    None => Value::Null,
                }
            };
            let node_rows = record.get("nodeRows").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut nodes: Vec<Value> = Vec::new();
            for row_value in &node_rows {
                let Some(row) = row_value.as_object() else {
                    continue;
                };
                let optional_number = |key: &str| -> Option<Value> {
                    match row.get(key) {
                        None | Some(Value::Null) => None,
                        Some(value) => Some(Value::from(js_number(Some(value)))),
                    }
                };
                let width = optional_number("width");
                let height = optional_number("height");
                let font = optional_number("font");
                let mut node = serde_json::json!({
                    "id": row.get("node_id").cloned().unwrap_or(Value::Null),
                    "kind": row.get("kind").cloned().unwrap_or(Value::Null),
                    "at": {
                        "x": js_number(row.get("x")),
                        "y": js_number(row.get("y")),
                    },
                    "fields": read_json(row.get("fields_json")),
                });
                let node_record = node.as_object_mut().ok_or_else(|| "invalidRequest".to_string())?;
                if width.is_some() || height.is_some() || font.is_some() {
                    let mut size = Map::new();
                    if let Some(value) = width {
                        size.insert("width".to_string(), value);
                    }
                    if let Some(value) = height {
                        size.insert("height".to_string(), value);
                    }
                    if let Some(value) = font {
                        size.insert("font".to_string(), value);
                    }
                    node_record.insert("size".to_string(), Value::Object(size));
                }
                if row.get("locked").and_then(Value::as_i64) == Some(1) {
                    node_record.insert("locked".to_string(), Value::Bool(true));
                }
                let schedule = row.get("schedule_json");
                if !matches!(schedule, None | Some(Value::Null)) {
                    node_record.insert("schedule".to_string(), read_json(schedule));
                }
                nodes.push(Value::Object(node_record.clone()));
            }
            let mut placeholders: Vec<Value> = Vec::new();
            for row_value in &node_rows {
                let Some(row) = row_value.as_object() else {
                    placeholders.push(Value::Null);
                    continue;
                };
                let x = js_number(row.get("x"));
                let y = js_number(row.get("y"));
                let at = if x.is_finite() && y.is_finite() {
                    serde_json::json!({ "x": x, "y": y })
                } else {
                    serde_json::json!({ "x": 0, "y": 0 })
                };
                placeholders.push(serde_json::json!({
                    "id": row.get("node_id").cloned().unwrap_or(Value::Null),
                    "kind": "note",
                    "at": at,
                    "locked": true,
                    "fields": {},
                }));
            }
            let edge_rows = record.get("edgeRows").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut edges: Vec<Value> = Vec::new();
            for row_value in &edge_rows {
                let Some(row) = row_value.as_object() else {
                    edges.push(Value::Null);
                    continue;
                };
                let mut edge = serde_json::json!({
                    "id": row.get("edge_id").cloned().unwrap_or(Value::Null),
                    "from": row.get("from_node_id").cloned().unwrap_or(Value::Null),
                    "to": row.get("to_node_id").cloned().unwrap_or(Value::Null),
                    "type": row.get("port_type").cloned().unwrap_or(Value::Null),
                });
                match row.get("branch") {
                    None | Some(Value::Null) => {}
                    Some(branch) => {
                        if let Some(edge_record) = edge.as_object_mut() {
                            edge_record.insert("branch".to_string(), branch.clone());
                        }
                    }
                }
                edges.push(edge);
            }
            let rendered = serde_json::json!({ "nodes": nodes, "placeholders": placeholders, "edges": edges });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        Some("summary") => {
            let statuses = string_list(record, "runStatuses")?;
            let at = optional_string(row, "last_run_at")?;
            let last_run = match (row.get("last_run_status"), &at) {
                (Some(Value::String(status)), Value::String(at_text))
                    if statuses.iter().any(|known| known == status) =>
                {
                    let mut inner = Map::new();
                    inner.insert("status".to_string(), Value::String(status.clone()));
                    inner.insert("at".to_string(), Value::String(at_text.clone()));
                    Value::Object(inner)
                }
                _ => Value::Null,
            };
            let paused = required_number(row, "paused")?;
            let mut summary = Map::new();
            summary.insert(
                "id".to_string(),
                Value::String(required_string(row, "workflow_id")?),
            );
            summary.insert(
                "title".to_string(),
                Value::String(required_string(row, "title")?),
            );
            summary.insert("steps".to_string(), required_number(row, "steps")?);
            summary.insert(
                "updatedAt".to_string(),
                Value::String(required_string(row, "updated_at")?),
            );
            summary.insert("lastRun".to_string(), last_run);
            if paused.as_f64() == Some(1.0) {
                summary.insert("paused".to_string(), Value::Bool(true));
            }
            let mut out = Map::new();
            out.insert("summary".to_string(), Value::Object(summary));
            Ok(Value::Object(out))
        }
        Some("version") => {
            let kinds = string_list(record, "kinds")?;
            let kind = required_string(row, "kind")?;
            if !kinds.iter().any(|known| known == &kind) {
                return Err("invalidRequest".to_string());
            }
            let mut version = Map::new();
            version.insert(
                "id".to_string(),
                Value::String(required_string(row, "version_id")?),
            );
            version.insert(
                "at".to_string(),
                Value::String(required_string(row, "created_at")?),
            );
            version.insert("kind".to_string(), Value::String(kind));
            version.insert("revision".to_string(), required_number(row, "graph_revision")?);
            let mut out = Map::new();
            out.insert("version".to_string(), Value::Object(version));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_workflow_store_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op() {
        assert!(run(json!({ "op": "__unknown__" })).is_err());
    }
}
