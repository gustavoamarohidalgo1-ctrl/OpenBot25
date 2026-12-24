use serde_json::json;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

const NODE_KINDS: [&str; 12] = [
    "text", "prompt", "asset", "llm", "agent", "image", "trigger", "condition", "approval", "output", "note", "shape",
];
const PORT_TYPES: [&str; 3] = ["text", "image", "file"];
const BRANCHES: [&str; 2] = ["yes", "no"];
const ANNOTATION_KINDS: [&str; 3] = ["text", "note", "shape"];
const STORED_TRIGGER_KINDS: [&str; 3] = ["manual", "schedule", "webhook"];
const RUN_STATUSES: [&str; 6] = ["running", "approval", "stopping", "done", "failed", "stopped"];
const AUTO_VERSION_INTERVAL_MS: f64 = 300_000.0;

const SUMMARY_SELECT: &str = r#"
  SELECT w.workflow_id, w.title, w.graph_revision, w.strokes_json, w.updated_at, w.paused,
    (SELECT COUNT(*) FROM workflow_nodes AS n
      WHERE n.workflow_id = w.workflow_id AND n.kind NOT IN ('text', 'note', 'shape')) AS steps,
    (SELECT r.status FROM workflow_runs AS r WHERE r.workflow_id = w.workflow_id
      ORDER BY r.started_at DESC, r.run_id DESC LIMIT 1) AS last_run_status,
    (SELECT COALESCE(r.ended_at, r.started_at) FROM workflow_runs AS r WHERE r.workflow_id = w.workflow_id
      ORDER BY r.started_at DESC, r.run_id DESC LIMIT 1) AS last_run_at
  FROM workflows AS w"#;

const NO_OPEN_RUN: &str = r#"NOT EXISTS (SELECT 1 FROM workflow_runs AS r WHERE r.workflow_id = t.workflow_id
  AND r.status IN ('running', 'approval', 'stopping'))"#;
const NOT_PAUSED: &str = r#"NOT EXISTS (SELECT 1 FROM workflows AS w WHERE w.workflow_id = t.workflow_id AND w.paused = 1)"#;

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

fn ws_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn ws_json_result(value: &Value) -> Result<Value, String> {
    ws_string_result(serde_json::to_string(value).map_err(|_| "invalidRequest".to_string())?)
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

fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn ws_identifier(record: &Map<String, Value>, key: &str, limit: i64) -> bool {
    record.get(key).and_then(Value::as_str).is_some_and(|text| {
        !text.is_empty() && (js_len(text) as i64) <= limit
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

fn ws_read_row_json_object(row: &Map<String, Value>, key: &str) -> Option<Value> {
    let text = row.get(key).and_then(Value::as_str)?;
    let parsed: Value = serde_json::from_str(text).ok()?;
    if parsed.is_object() {
        Some(parsed)
    } else {
        None
    }
}

fn to_node_value(
    row: &Map<String, Value>,
    limit: i64,
    kinds: &[String],
    schedule_present: bool,
    schedule_valid: bool,
) -> Option<Value> {
    let kind = ws_text(row, "kind");
    if !ws_identifier(row, "node_id", limit) || !kinds.contains(&kind) {
        return None;
    }
    let x = ws_js_number(row.get("x"));
    let y = ws_js_number(row.get("y"));
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let fields = ws_read_row_json_object(row, "fields_json")?;
    if schedule_present && (!schedule_valid || kind != "trigger") {
        return None;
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
        && let Some(schedule) = ws_read_row_json_object(row, "schedule_json")
    {
        out.insert("schedule".to_string(), schedule);
    }
    Some(Value::Object(out))
}

fn ws_op_to_node(request: &Value) -> Result<Value, String> {
    let row = request.get("row").and_then(Value::as_object).cloned().unwrap_or_default();
    let limit = request.get("identifierLimit").and_then(Value::as_i64).unwrap_or(128);
    let kinds: Vec<String> = match request.get("nodeKinds") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let schedule_present = row.get("schedule_json").is_some_and(|value| !value.is_null());
    let schedule_valid = request.get("scheduleValid") == Some(&Value::Bool(true));
    match to_node_value(&row, limit, &kinds, schedule_present, schedule_valid) {
        Some(node) => ws_string_result(node.to_string()),
        None => ws_string_result("null".to_string()),
    }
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

fn trigger_kind_of_node(node: &Value) -> Option<String> {
    let record = node.as_object()?;
    if ws_text(record, "kind") != "trigger" {
        return None;
    }
    let fields = record.get("fields").and_then(Value::as_object);
    let value = match fields.and_then(|fields| fields.get("trigger")) {
        Some(Value::String(text)) => text.clone(),
        _ => "manual".to_string(),
    };
    if STORED_TRIGGER_KINDS.contains(&value.as_str()) {
        Some(value)
    } else {
        None
    }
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

fn js_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        _ => false,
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

type GraphParts = (Vec<Value>, Vec<Value>, Vec<Value>);

fn ws_graph_parts_value(node_rows: &[Value], edge_rows: &[Value]) -> Result<GraphParts, String> {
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
    let mut nodes: Vec<Value> = Vec::new();
    for row_value in node_rows {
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
        let mut node = json!({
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
    for row_value in node_rows {
        let Some(row) = row_value.as_object() else {
            placeholders.push(Value::Null);
            continue;
        };
        let x = js_number(row.get("x"));
        let y = js_number(row.get("y"));
        let at = if x.is_finite() && y.is_finite() {
            json!({ "x": x, "y": y })
        } else {
            json!({ "x": 0, "y": 0 })
        };
        placeholders.push(json!({
            "id": row.get("node_id").cloned().unwrap_or(Value::Null),
            "kind": "note",
            "at": at,
            "locked": true,
            "fields": {},
        }));
    }
    let mut edges: Vec<Value> = Vec::new();
    for row_value in edge_rows {
        let Some(row) = row_value.as_object() else {
            edges.push(Value::Null);
            continue;
        };
        let mut edge = json!({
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
    Ok((nodes, placeholders, edges))
}

fn integer_in_range(value: Option<&Value>, minimum: i64, maximum: i64) -> bool {
    match value {
        Some(Value::Number(number)) => number.as_f64().is_some_and(|parsed| {
            parsed.is_finite()
                && parsed.fract() == 0.0
                && parsed >= minimum as f64
                && parsed <= maximum as f64
        }),
        _ => false,
    }
}

fn is_routine_time(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let bytes = text.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return false;
    }
    let hour_ok = matches!((bytes[0], bytes[1]), (b'0' | b'1', b'0'..=b'9') | (b'2', b'0'..=b'3'));
    let minute_ok = bytes[3].is_ascii_digit() && bytes[4].is_ascii_digit() && bytes[3] <= b'5';
    hour_ok && minute_ok
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn is_routine_date(value: Option<&Value>) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digits_ok = bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit());
    if !digits_ok {
        return false;
    }
    let year: i64 = text[0..4].parse().unwrap_or(0);
    let month: i64 = text[5..7].parse().unwrap_or(0);
    let day: i64 = text[8..10].parse().unwrap_or(0);
    !(year < 100 || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month))
}

fn is_routine_day_selection(value: Option<&Value>) -> bool {
    let Some(record) = value.and_then(Value::as_object) else {
        return false;
    };
    let Some(Value::String(kind)) = record.get("kind") else {
        return false;
    };
    if kind == "every-day" {
        return true;
    }
    let Some(Value::Array(days)) = record.get("days") else {
        return false;
    };
    if days.is_empty() {
        return false;
    }
    match kind.as_str() {
        "days-of-week" => days.iter().all(|day| integer_in_range(Some(day), 0, 6)),
        "days-of-month" => days.iter().all(|day| integer_in_range(Some(day), 1, 31)),
        _ => false,
    }
}

fn is_routine_time_selection(value: Option<&Value>) -> bool {
    let Some(record) = value.and_then(Value::as_object) else {
        return false;
    };
    let Some(Value::String(kind)) = record.get("kind") else {
        return false;
    };
    if kind == "at-time" {
        return is_routine_time(record.get("time"));
    }
    kind == "every"
        && integer_in_range(record.get("amount"), 1, 100_000)
        && matches!(record.get("unit").and_then(Value::as_str), Some("minutes" | "hours"))
}

fn parse_iso_date_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return false;
    }
    let ten_date = std::str::from_utf8(&bytes[..10]).unwrap_or("");
    let value = Value::String(ten_date.to_string());
    if !is_routine_date(Some(&value)) {
        return false;
    }
    if bytes.len() == 10 {
        return true;
    }
    if bytes[10] != b'T' && bytes[10] != b't' && bytes[10] != b' ' {
        return false;
    }
    let rest = &text[11..];
    let (time_part, offset_ok) = if let Some(stripped) = rest.strip_suffix('Z').or_else(|| rest.strip_suffix('z')) {
        (stripped, true)
    } else if let Some(position) = rest.rfind(['+', '-']) {
        let zone = &rest[position + 1..];
        let zone_ok = match zone.len() {
            4 => zone.bytes().all(|byte| byte.is_ascii_digit()),
            5 => zone.as_bytes()[2] == b':' && zone[0..2].bytes().all(|b| b.is_ascii_digit()) && zone[3..5].bytes().all(|b| b.is_ascii_digit()),
            _ => false,
        };
        (rest[..position].trim_end(), zone_ok)
    } else {
        (rest, true)
    };
    if !offset_ok {
        return false;
    }
    let mut pieces = time_part.split(':');
    let Some(hour_text) = pieces.next() else {
        return false;
    };
    let Some(minute_text) = pieces.next() else {
        return false;
    };
    let second_text = pieces.next();
    if pieces.next().is_some() || hour_text.len() != 2 || minute_text.len() != 2 {
        return false;
    }
    if !hour_text.bytes().all(|b| b.is_ascii_digit()) || !minute_text.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let hour: i64 = hour_text.parse().unwrap_or(99);
    let minute: i64 = minute_text.parse().unwrap_or(99);
    if !(0..=24).contains(&hour) || !(0..=59).contains(&minute) {
        return false;
    }
    if hour == 24 && minute != 0 {
        return false;
    }
    if let Some(seconds) = second_text {
        let (sec, fraction) = match seconds.split_once('.') {
            Some((whole, part)) => (whole, Some(part)),
            None => (seconds, None),
        };
        if sec.len() != 2 || !sec.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let sec_value: i64 = sec.parse().unwrap_or(99);
        if !(0..=59).contains(&sec_value) && !(hour == 24 && sec_value == 0) {
            return false;
        }
        if let Some(part) = fraction
            && (part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
        {
            return false;
        }
    }
    true
}

fn is_routine_schedule(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(Value::String(kind)) = record.get("kind") else {
        return false;
    };
    match kind.as_str() {
        "hourly" => integer_in_range(record.get("minute"), 0, 59),
        "daily" | "weekdays" => is_routine_time(record.get("time")),
        "weekly" => integer_in_range(record.get("weekday"), 0, 6) && is_routine_time(record.get("time")),
        "monthly" => integer_in_range(record.get("day"), 1, 31) && is_routine_time(record.get("time")),
        "interval" => {
            integer_in_range(record.get("amount"), 1, 100_000)
                && matches!(record.get("unit").and_then(Value::as_str), Some("minutes" | "hours" | "days"))
                && record.get("anchorAt").and_then(Value::as_str).is_some_and(parse_iso_date_text)
        }
        "advanced" => {
            let months_ok = record.get("months").and_then(Value::as_array).is_some_and(|months| {
                !months.is_empty() && months.iter().all(|month| integer_in_range(Some(month), 1, 12))
            });
            months_ok && is_routine_day_selection(record.get("days")) && is_routine_time_selection(record.get("time"))
        }
        "custom" => record
            .get("expression")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty() && js_len(text) <= 255),
        "once" => is_routine_date(record.get("date")) && is_routine_time(record.get("time")),
        _ => false,
    }
}

fn is_coordinate(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Number(number)) => number
            .as_f64()
            .is_some_and(|parsed| parsed.is_finite() && parsed.abs() <= 1_000_000.0),
        _ => false,
    }
}

fn is_point(value: Option<&Value>) -> bool {
    let Some(record) = value.and_then(Value::as_object) else {
        return false;
    };
    is_coordinate(record.get("x")) && is_coordinate(record.get("y"))
}

fn is_optional_size(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(Value::Number(number)) => number
            .as_f64()
            .is_some_and(|parsed| parsed.is_finite() && parsed > 0.0 && parsed <= 100_000.0),
        _ => false,
    }
}

fn is_node_size(value: Option<&Value>) -> bool {
    let Some(record) = value.and_then(Value::as_object) else {
        return false;
    };
    is_optional_size(record.get("width"))
        && is_optional_size(record.get("height"))
        && is_optional_size(record.get("font"))
}

fn is_identifier(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::String(text)) if !text.is_empty() && js_len(text) <= 128)
}

fn is_field_value(value: &Value) -> bool {
    match value {
        Value::Bool(_) => true,
        Value::Number(_) => true,
        Value::String(text) => js_len(text) <= 20_000,
        _ => false,
    }
}

fn is_fields(value: Option<&Value>) -> bool {
    let Some(record) = value.and_then(Value::as_object) else {
        return false;
    };
    record.len() <= 32
        && record
            .iter()
            .all(|(name, field)| !name.is_empty() && js_len(name) <= 64 && is_field_value(field))
}

fn is_workflow_node(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(Value::String(kind)) = record.get("kind") else {
        return false;
    };
    if !is_identifier(record.get("id")) || !NODE_KINDS.contains(&kind.as_str()) || !is_point(record.get("at")) {
        return false;
    }
    if record.contains_key("size") && !is_node_size(record.get("size")) {
        return false;
    }
    if let Some(locked) = record.get("locked")
        && !locked.is_boolean()
    {
        return false;
    }
    if !is_fields(record.get("fields")) {
        return false;
    }
    if let Some(schedule) = record.get("schedule")
        && !(kind == "trigger" && is_routine_schedule(schedule))
    {
        return false;
    }
    true
}

fn is_workflow_edge(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(Value::String(from)) = record.get("from") else {
        return false;
    };
    let Some(Value::String(to)) = record.get("to") else {
        return false;
    };
    if from == to {
        return false;
    }
    let Some(Value::String(port_type)) = record.get("type") else {
        return false;
    };
    if !is_identifier(record.get("id"))
        || !is_identifier(record.get("from"))
        || !is_identifier(record.get("to"))
        || !PORT_TYPES.contains(&port_type.as_str())
    {
        return false;
    }
    if let Some(branch) = record.get("branch")
        && !matches!(branch, Value::String(text) if BRANCHES.contains(&text.as_str()))
    {
        return false;
    }
    true
}

fn is_stroke(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let width_ok = match record.get("width") {
        Some(Value::Number(number)) => number
            .as_f64()
            .is_some_and(|parsed| parsed.is_finite() && parsed > 0.0 && parsed <= 100_000.0),
        _ => false,
    };
    let points_ok = match record.get("points") {
        Some(Value::Array(points)) => points.len() <= 2000 && points.iter().all(|point| is_point(Some(point))),
        _ => false,
    };
    is_identifier(record.get("id"))
        && is_identifier(record.get("brush"))
        && is_identifier(record.get("color"))
        && width_ok
        && points_ok
}

fn is_workflow_graph(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(Value::Array(nodes)) = record.get("nodes") else {
        return false;
    };
    let Some(Value::Array(edges)) = record.get("edges") else {
        return false;
    };
    let Some(Value::Array(strokes)) = record.get("strokes") else {
        return false;
    };
    if nodes.len() > 200
        || !nodes.iter().all(is_workflow_node)
        || edges.len() > 400
        || !edges.iter().all(is_workflow_edge)
        || strokes.len() > 500
        || !strokes.iter().all(is_stroke)
    {
        return false;
    }
    let mut node_ids: HashSet<&str> = HashSet::new();
    for node in nodes {
        let Some(id) = node.get("id").and_then(Value::as_str) else {
            return false;
        };
        if !node_ids.insert(id) {
            return false;
        }
    }
    let mut edge_ids: HashSet<&str> = HashSet::new();
    for edge in edges {
        let Some(id) = edge.get("id").and_then(Value::as_str) else {
            return false;
        };
        if !edge_ids.insert(id) {
            return false;
        }
    }
    let mut stroke_ids: HashSet<&str> = HashSet::new();
    for stroke in strokes {
        let Some(id) = stroke.get("id").and_then(Value::as_str) else {
            return false;
        };
        if !stroke_ids.insert(id) {
            return false;
        }
    }
    edges.iter().all(|edge| {
        let (Some(from), Some(to)) = (
            edge.get("from").and_then(Value::as_str),
            edge.get("to").and_then(Value::as_str),
        ) else {
            return false;
        };
        node_ids.contains(from) && node_ids.contains(to)
    })
}

fn workflow_edge_problem(from_kind: &str, to_kind: &str, edge: &Map<String, Value>) -> Option<&'static str> {
    if ANNOTATION_KINDS.contains(&from_kind) || ANNOTATION_KINDS.contains(&to_kind) {
        return Some("annotation");
    }
    let edge_type = edge.get("type").and_then(Value::as_str).unwrap_or("");
    let all_ports = PORT_TYPES.as_slice();
    let source_out: &[&str] = match from_kind {
        "trigger" | "prompt" | "llm" | "agent" | "condition" | "approval" => &["text"],
        "asset" => all_ports,
        "image" => &["image", "file"],
        "output" => &[],
        _ => &[],
    };
    let target_in: &[&str] = match to_kind {
        "trigger" | "prompt" => &[],
        "asset" | "llm" | "agent" | "image" | "output" => all_ports,
        "condition" | "approval" => &["text"],
        _ => &[],
    };
    if !source_out.contains(&edge_type) || !target_in.contains(&edge_type) {
        return Some("port");
    }
    if from_kind == "condition" {
        if edge.contains_key("branch") {
            None
        } else {
            Some("condition-branch")
        }
    } else if edge.contains_key("branch") {
        Some("branch")
    } else {
        None
    }
}

fn workflow_graph_problem_key(graph: &Value) -> Option<&'static str> {
    let record = graph.as_object()?;
    let nodes = record.get("nodes")?.as_array()?;
    let edges = record.get("edges")?.as_array()?;
    let mut kinds: HashMap<String, String> = HashMap::new();
    for node in nodes {
        let Some(node_record) = node.as_object() else {
            continue;
        };
        let Some(Value::String(id)) = node_record.get("id") else {
            continue;
        };
        let kind = match node_record.get("kind") {
            Some(Value::String(text)) => text.clone(),
            _ => continue,
        };
        kinds.insert(id.clone(), kind);
    }
    let mut seen: HashSet<String> = HashSet::new();
    for edge in edges {
        let Some(edge_record) = edge.as_object() else {
            continue;
        };
        let from = edge_record.get("from").and_then(Value::as_str).unwrap_or("");
        let to = edge_record.get("to").and_then(Value::as_str).unwrap_or("");
        let (Some(from_kind), Some(to_kind)) = (kinds.get(from), kinds.get(to)) else {
            return Some("port");
        };
        if let Some(problem) = workflow_edge_problem(from_kind, to_kind, edge_record) {
            return Some(problem);
        }
        let edge_type = edge_record.get("type").and_then(Value::as_str).unwrap_or("");
        let branch_text = match edge_record.get("branch") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
        };
        let key = format!("{from}\u{0}{to}\u{0}{edge_type}\u{0}{branch_text}");
        if !seen.insert(key) {
            return Some("duplicate");
        }
    }
    None
}

fn registry() -> &'static Value {
    static REGISTRY: OnceLock<Value> = OnceLock::new();
    REGISTRY.get_or_init(|| serde_json::from_str(include_str!("registry.json")).unwrap_or(Value::Null))
}

fn known_value(spec: &Map<String, Value>, value: Option<&Value>) -> bool {
    let Some(values) = spec.get("values").and_then(Value::as_array) else {
        return true;
    };
    let Some(Value::String(text)) = value else {
        return true;
    };
    if text.is_empty() {
        return true;
    }
    let matches_value = |item: &str| values.iter().any(|allowed| allowed.as_str() == Some(item));
    if spec.get("list").and_then(Value::as_bool) == Some(true) {
        return text
            .split('\n')
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .all(matches_value);
    }
    matches_value(text)
}

fn unknown_fields(kind: &str, fields: &Map<String, Value>) -> Result<Vec<String>, String> {
    let registry = registry().as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let spec = registry
        .get(kind)
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut names = Vec::new();
    for (name, field_spec) in spec {
        let Some(field_spec) = field_spec.as_object() else {
            continue;
        };
        if !known_value(field_spec, fields.get(name)) {
            names.push(name.clone());
        }
    }
    Ok(names)
}

fn ws_op_has_unknown_fields(request: &Value) -> Result<Value, String> {
    let nodes = request
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    for node in nodes {
        let Some(record) = node.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let kind = record
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let fields = record
            .get("fields")
            .and_then(Value::as_object)
            .ok_or_else(|| "invalidRequest".to_string())?;
        if !unknown_fields(kind, fields)?.is_empty() {
            return ws_value_result(Value::Bool(true));
        }
    }
    ws_value_result(Value::Bool(false))
}

fn unknown_value_of(fields: &Map<String, Value>, name: &str) -> Value {
    match fields.get(name) {
        Some(Value::Null) | None => Value::Null,
        Some(value) => value.clone(),
    }
}

fn ws_op_unknown_changed(request: &Value) -> Result<Value, String> {
    let nodes = request
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let saved = request.get("saved").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut unknowns: Vec<(String, String, String, Value)> = Vec::new();
    for node in nodes {
        let Some(record) = node.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let Some(Value::String(kind)) = record.get("kind") else {
            return Err("invalidRequest".to_string());
        };
        let Some(fields) = record.get("fields").and_then(Value::as_object) else {
            return Err("invalidRequest".to_string());
        };
        let node_id = record.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        for name in unknown_fields(kind, fields)? {
            let value = unknown_value_of(fields, &name);
            unknowns.push((node_id.clone(), kind.clone(), name, value));
        }
    }
    let changed = unknowns.iter().any(|(node_id, node_kind, name, value)| {
        !saved.iter().any(|old| {
            let Some(old_record) = old.as_object() else {
                return false;
            };
            ws_text(old_record, "id") == *node_id
                && ws_text(old_record, "kind") == *node_kind
                && js_equal(
                    &old_record
                        .get("fields")
                        .and_then(Value::as_object)
                        .and_then(|fields| fields.get(name))
                        .cloned()
                        .unwrap_or(Value::Null),
                    value,
                )
        })
    });
    ws_value_result(Value::Bool(changed))
}

fn ws_op_placeholder_refused(request: &Value) -> Result<Value, String> {
    let nodes = request
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let stored_rows = request.get("storedRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut stored: HashMap<String, String> = HashMap::new();
    for row in &stored_rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        stored.insert(required_string(record, "node_id")?, required_string(record, "kind")?);
    }
    let refused = nodes.iter().any(|node| {
        let Some(record) = node.as_object() else {
            return false;
        };
        ws_text(record, "kind") == "note"
            && record.get("locked") == Some(&Value::Bool(true))
            && record.get("id").and_then(Value::as_str).is_some_and(|id| {
                stored.get(id).map(String::as_str).unwrap_or("note") != "note"
            })
    });
    ws_value_result(Value::Bool(refused))
}

fn node_timezone_of(node: &Value) -> Value {
    let timezone = node
        .as_object()
        .and_then(|record| record.get("fields"))
        .and_then(Value::as_object)
        .and_then(|fields| fields.get("timezone"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    match timezone {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    }
}

fn node_agent_id_of(node: &Value) -> Value {
    let record = node.as_object();
    let agent_id = record
        .filter(|record| ws_text(record, "kind") == "agent")
        .and_then(|record| record.get("fields"))
        .and_then(Value::as_object)
        .and_then(|fields| fields.get("agentId"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    match agent_id {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    }
}

fn is_truthy_schedule(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|parsed| parsed != 0.0 && !parsed.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn graph_step(name: &str, params: Vec<Value>) -> Value {
    let mut step = Map::new();
    step.insert("name".to_string(), Value::String(name.to_string()));
    step.insert("params".to_string(), Value::Array(params));
    Value::Object(step)
}

fn ws_op_write_graph_plan(request: &Value) -> Result<Value, String> {
    let workflow_id = request
        .get("workflowId")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    let at = request
        .get("at")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    let graph = request
        .get("graph")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let nodes = graph.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default();
    let edges = graph.get("edges").and_then(Value::as_array).cloned().unwrap_or_default();
    let strokes = graph.get("strokes").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    let existing_triggers = request
        .get("existingTriggers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let existing_nodes = request
        .get("existingNodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let kept: HashSet<String> = nodes
        .iter()
        .filter_map(|node| node.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut desired: Vec<(String, String, Value, Value, Option<Value>)> = Vec::new();
    for node in &nodes {
        let Some(kind) = trigger_kind_of_node(node) else {
            continue;
        };
        let Some(node_id) = node.get("id").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        let timezone = node_timezone_of(node);
        let schedule_value = node.get("schedule");
        let has_schedule = kind == "schedule" && is_truthy_schedule(schedule_value);
        let schedule_json = if has_schedule {
            schedule_value.map(|value| Value::String(value.to_string())).unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let schedule = if has_schedule { schedule_value.cloned() } else { None };
        desired.push((node_id, kind, timezone, schedule_json, schedule));
    }

    let mut steps: Vec<Value> = Vec::new();
    let mut previous: HashMap<String, Map<String, Value>> = HashMap::new();
    for row in &existing_triggers {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let node_id = required_string(record, "node_id")?;
        previous.insert(node_id.clone(), record.clone());
        let next_kind = desired
            .iter()
            .find(|(id, ..)| *id == node_id)
            .map(|(_, kind, ..)| kind.as_str());
        if record.get("kind").and_then(Value::as_str) == Some("webhook") && next_kind != Some("webhook") {
            steps.push(graph_step(
                "insertWebhookRouteRevocationsForWriteGraph",
                vec![Value::String(at.clone()), Value::String(workflow_id.clone()), Value::String(node_id.clone())],
            ));
            steps.push(graph_step(
                "deleteWorkflowTriggerWebhooks",
                vec![Value::String(workflow_id.clone()), Value::String(node_id.clone())],
            ));
        }
        if next_kind.is_none() {
            steps.push(graph_step(
                "deleteWorkflowTriggers",
                vec![Value::String(workflow_id.clone()), Value::String(node_id)],
            ));
        }
    }

    for row in &existing_nodes {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let node_id = required_string(record, "node_id")?;
        if !kept.contains(&node_id) {
            steps.push(graph_step(
                "deleteWorkflowNodes",
                vec![Value::String(workflow_id.clone()), Value::String(node_id)],
            ));
        }
    }
    steps.push(graph_step("deleteWorkflowEdges", vec![Value::String(workflow_id.clone())]));

    for (position, node) in nodes.iter().enumerate() {
        let Some(record) = node.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let node_id = required_string(record, "id")?;
        let kind = required_string(record, "kind")?;
        let at_node = record.get("at").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
        let x = at_node.get("x").cloned().ok_or_else(|| "invalidRequest".to_string())?;
        let y = at_node.get("y").cloned().ok_or_else(|| "invalidRequest".to_string())?;
        let size = record.get("size").and_then(Value::as_object);
        let optional_size = |key: &str| -> Value {
            match size.and_then(|size| size.get(key)) {
                None | Some(Value::Null) => Value::Null,
                Some(value) => value.clone(),
            }
        };
        let width = optional_size("width");
        let height = optional_size("height");
        let font = optional_size("font");
        let locked = if record.get("locked").is_some_and(|value| match value {
            Value::Bool(flag) => *flag,
            Value::Null => false,
            Value::Number(number) => number.as_f64().is_some_and(|parsed| parsed != 0.0),
            Value::String(text) => !text.is_empty(),
            Value::Array(_) | Value::Object(_) => true,
        }) {
            1
        } else {
            0
        };
        let fields = record.get("fields").cloned().unwrap_or_else(|| Value::Object(Map::new()));
        let fields_json = serde_json::to_string(&fields).map_err(|_| "invalidRequest".to_string())?;
        let schedule_value = record.get("schedule");
        let schedule_json = if is_truthy_schedule(schedule_value) {
            Value::String(
                serde_json::to_string(schedule_value.unwrap_or(&Value::Null))
                    .map_err(|_| "invalidRequest".to_string())?,
            )
        } else {
            Value::Null
        };
        steps.push(graph_step(
            "upsertWorkflowNodes",
            vec![
                Value::String(workflow_id.clone()),
                Value::String(node_id),
                Value::from(position),
                Value::String(kind),
                node_agent_id_of(node),
                x,
                y,
                width,
                height,
                font,
                Value::from(locked),
                Value::String(fields_json),
                schedule_json,
            ],
        ));
    }

    for (position, edge) in edges.iter().enumerate() {
        let Some(record) = edge.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let branch = match record.get("branch") {
            None | Some(Value::Null) => Value::Null,
            Some(value) => value.clone(),
        };
        steps.push(graph_step(
            "insertWorkflowEdges",
            vec![
                Value::String(workflow_id.clone()),
                Value::String(required_string(record, "id")?),
                Value::from(position),
                Value::String(required_string(record, "from")?),
                Value::String(required_string(record, "to")?),
                Value::String(required_string(record, "type")?),
                branch,
            ],
        ));
    }

    let mut triggers: Vec<Value> = Vec::new();
    for (node_id, kind, timezone, schedule_json, schedule) in desired {
        let before = previous.get(&node_id);
        let unchanged = before.is_some_and(|before| {
            before.get("kind").and_then(Value::as_str) == Some(kind.as_str())
                && before.get("schedule_json").cloned().unwrap_or(Value::Null) == schedule_json
                && before.get("timezone").cloned().unwrap_or(Value::Null) == timezone
        });
        if unchanged {
            continue;
        }
        let mut trigger = Map::new();
        trigger.insert("nodeId".to_string(), Value::String(node_id));
        trigger.insert("kind".to_string(), Value::String(kind));
        trigger.insert("timezone".to_string(), timezone);
        trigger.insert("scheduleJson".to_string(), schedule_json);
        trigger.insert("schedule".to_string(), schedule.unwrap_or(Value::Null));
        triggers.push(Value::Object(trigger));
    }

    let mut plan = Map::new();
    plan.insert("steps".to_string(), Value::Array(steps));
    plan.insert("triggers".to_string(), Value::Array(triggers));
    plan.insert(
        "strokesJson".to_string(),
        Value::String(serde_json::to_string(&strokes).map_err(|_| "invalidRequest".to_string())?),
    );
    ws_json_result(&Value::Object(plan))
}

fn ws_op_plan_schedules(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut entries = Vec::new();
    for row in &rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let node_id = required_string(record, "node_id")?;
        let schedule = match record.get("schedule_json") {
            Some(Value::String(text)) => serde_json::from_str::<Value>(text)
                .ok()
                .filter(is_routine_schedule),
            _ => None,
        };
        let timezone = if schedule.is_some() {
            match record.get("timezone") {
                Some(Value::String(text)) => Value::String(text.clone()),
                Some(Value::Null) | None => Value::Null,
                _ => return Err("invalidRequest".to_string()),
            }
        } else {
            Value::Null
        };
        let mut entry = Map::new();
        entry.insert("nodeId".to_string(), Value::String(node_id));
        entry.insert("schedule".to_string(), schedule.unwrap_or(Value::Null));
        entry.insert("timezone".to_string(), timezone);
        entries.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(entries));
    ws_json_result(&Value::Object(result))
}

fn ws_op_trigger_states(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut entries = Vec::new();
    for row in &rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let node_id = required_string(record, "node_id")?;
        let kind = required_string(record, "kind")?;
        if !STORED_TRIGGER_KINDS.contains(&kind.as_str()) {
            return Err("invalidRequest".to_string());
        }
        let next_due_at = optional_string(record, "next_due_at")?;
        let webhook_url = optional_string(record, "url")?;
        let mut entry = Map::new();
        entry.insert("nodeId".to_string(), Value::String(node_id));
        entry.insert("type".to_string(), Value::String(kind));
        entry.insert("nextDueAt".to_string(), next_due_at);
        entry.insert("webhookUrl".to_string(), webhook_url);
        entries.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(entries));
    ws_json_result(&Value::Object(result))
}

fn ws_op_due_triggers(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut entries = Vec::new();
    for row in &rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let schedule_json = optional_string(record, "schedule_json")?;
        let schedule_value = match schedule_json {
            Value::String(text) => serde_json::from_str::<Value>(&text).map_err(|_| "invalidRequest".to_string())?,
            _ => Value::Null,
        };
        if !is_routine_schedule(&schedule_value) {
            continue;
        }
        let workflow_id = required_string(record, "workflow_id")?;
        let node_id = required_string(record, "node_id")?;
        let timezone = optional_string(record, "timezone")?;
        let due_at = required_string(record, "next_due_at")?;
        let mut entry = Map::new();
        entry.insert("workflowId".to_string(), Value::String(workflow_id));
        entry.insert("nodeId".to_string(), Value::String(node_id));
        entry.insert("schedule".to_string(), schedule_value);
        entry.insert("timezone".to_string(), timezone);
        entry.insert("dueAt".to_string(), Value::String(due_at));
        entries.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(entries));
    ws_json_result(&Value::Object(result))
}

fn ws_op_saved_nodes(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let kinds: Vec<String> = NODE_KINDS.iter().map(|kind| kind.to_string()).collect();
    let mut nodes = Vec::new();
    for row in &rows {
        let Some(record) = row.as_object() else {
            continue;
        };
        let schedule_present = record.get("schedule_json").is_some_and(|value| !value.is_null());
        let schedule_valid = if schedule_present {
            match record.get("schedule_json") {
                Some(Value::String(text)) => serde_json::from_str::<Value>(text)
                    .ok()
                    .is_some_and(|value| is_routine_schedule(&value)),
                _ => false,
            }
        } else {
            false
        };
        if let Some(node) = to_node_value(record, 128, &kinds, schedule_present, schedule_valid) {
            nodes.push(node);
        }
    }
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(nodes));
    ws_json_result(&Value::Object(result))
}

fn stored_graph_core(node_rows: &[Value], edge_rows: &[Value], strokes_json: Option<&Value>) -> Result<(Value, bool), String> {
    let (parsed_nodes, placeholders, parsed_edges) = ws_graph_parts_value(node_rows, edge_rows)?;
    let mut nodes: Vec<Value> = Vec::new();
    let mut readable: HashSet<String> = HashSet::new();
    let mut unreadable = false;
    for index in 0..node_rows.len() {
        let node = parsed_nodes.get(index);
        let placeholder = placeholders.get(index);
        let node_valid = node.is_some_and(is_workflow_node);
        let shown = if node_valid {
            node.cloned()
        } else if placeholder.is_some_and(is_workflow_node) {
            placeholder.cloned()
        } else {
            None
        };
        if let Some(valid_node) = node.filter(|node| is_workflow_node(node)) {
            if let Some(id) = valid_node.get("id").and_then(Value::as_str) {
                readable.insert(id.to_string());
            }
        } else {
            unreadable = true;
        }
        if let Some(shown_node) = shown {
            nodes.push(shown_node);
        }
    }
    let mut edges: Vec<Value> = Vec::new();
    for edge in &parsed_edges {
        let valid = is_workflow_edge(edge)
            && edge.get("from").and_then(Value::as_str).is_some_and(|id| readable.contains(id))
            && edge.get("to").and_then(Value::as_str).is_some_and(|id| readable.contains(id));
        if valid {
            edges.push(edge.clone());
        } else {
            unreadable = true;
        }
    }
    let strokes = match strokes_json {
        Some(Value::String(text)) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_array)
            .unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let graph = json!({ "nodes": nodes, "edges": edges, "strokes": strokes });
    if is_workflow_graph(&graph) {
        return Ok((graph, unreadable));
    }
    let bare = json!({ "nodes": nodes, "edges": edges, "strokes": [] });
    if is_workflow_graph(&bare) {
        return Ok((bare, true));
    }
    Ok((json!({ "nodes": [], "edges": [], "strokes": [] }), true))
}

fn ws_op_stored_graph(request: &Value) -> Result<Value, String> {
    let node_rows = request.get("nodeRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let edge_rows = request.get("edgeRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let (graph, unreadable) = stored_graph_core(&node_rows, &edge_rows, request.get("strokesJson"))?;
    let mut result = Map::new();
    result.insert("graph".to_string(), graph);
    result.insert("unreadable".to_string(), Value::Bool(unreadable));
    ws_json_result(&Value::Object(result))
}

fn ws_op_valid_graph(request: &Value) -> Result<Value, String> {
    let graph = request.get("graph").ok_or_else(|| "invalidRequest".to_string())?;
    ws_value_result(Value::Bool(is_workflow_graph(graph)))
}

fn ws_op_graph_problem(request: &Value) -> Result<Value, String> {
    let graph = request.get("graph").ok_or_else(|| "invalidRequest".to_string())?;
    let key = match workflow_graph_problem_key(graph) {
        Some(key) => Value::String(key.to_string()),
        None => Value::Null,
    };
    let mut result = Map::new();
    result.insert("key".to_string(), key);
    Ok(Value::Object(result))
}

fn ws_op_version_due(request: &Value) -> Result<Value, String> {
    let now_ms = request
        .get("nowMs")
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let interval_ms = request.get("intervalMs").and_then(Value::as_f64).unwrap_or(AUTO_VERSION_INTERVAL_MS);
    let last_text = match request.get("lastVersionAt") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err("invalidRequest".to_string()),
    };
    let due = match last_text {
        None => true,
        Some(text) => match parse_iso_date_ms(&text) {
            Some(last_ms) => now_ms - last_ms >= interval_ms,
            None => false,
        },
    };
    ws_value_result(Value::Bool(due))
}

fn parse_iso_date_ms(text: &str) -> Option<f64> {
    if !parse_iso_date_text(text) {
        return None;
    }
    let bytes = text.as_bytes();
    let year: i64 = text[0..4].parse().ok()?;
    let month: i64 = text[5..7].parse().ok()?;
    let day: i64 = text[8..10].parse().ok()?;
    let mut days: i64 = 0;
    for candidate_year in 1970..year {
        days += if (candidate_year % 4 == 0 && candidate_year % 100 != 0) || candidate_year % 400 == 0 {
            366
        } else {
            365
        };
    }
    if year < 1970 {
        for candidate_year in year..1970 {
            days -= if (candidate_year % 4 == 0 && candidate_year % 100 != 0) || candidate_year % 400 == 0 {
                366
            } else {
                365
            };
        }
    }
    for candidate_month in 1..month {
        days += days_in_month(year, candidate_month);
    }
    days += day - 1;
    let mut millis = days as f64 * 86_400_000.0;
    if bytes.len() > 10 {
        let rest = &text[11..];
        let (time_part, offset_ms) = if let Some(stripped) = rest.strip_suffix('Z').or_else(|| rest.strip_suffix('z')) {
            (stripped, 0.0)
        } else if let Some(position) = rest.rfind(['+', '-']) {
            let sign = if rest.as_bytes()[position] == b'+' { 1.0 } else { -1.0 };
            let zone = &rest[position + 1..];
            let digits: String = zone.chars().filter(|ch| ch.is_ascii_digit()).collect();
            let hours: f64 = digits.get(0..2)?.parse().ok()?;
            let minutes: f64 = digits.get(2..4)?.parse().ok()?;
            (rest[..position].trim_end(), sign * (hours * 60.0 + minutes) * 60_000.0)
        } else {
            (rest, 0.0)
        };
        let mut pieces = time_part.split(':');
        let hour: f64 = pieces.next()?.parse().ok()?;
        let minute: f64 = pieces.next()?.parse().ok()?;
        let second_text = pieces.next().unwrap_or("00");
        let (whole, fraction) = second_text.split_once('.').unwrap_or((second_text, "0"));
        let second: f64 = whole.parse().ok()?;
        let frac_digits: String = fraction.chars().take(3).collect();
        let padded = format!("{frac_digits:0<3}");
        let frac_ms: f64 = padded.parse().ok()?;
        millis += (hour * 60.0 + minute) * 60_000.0 + second * 1000.0 + frac_ms - offset_ms;
    }
    Some(millis)
}

fn summary_from_row(row: &Map<String, Value>, statuses: &[String]) -> Result<Value, String> {
    let at = optional_string(row, "last_run_at")?;
    let last_run = match (row.get("last_run_status"), &at) {
        (Some(Value::String(status)), Value::String(at_text)) if statuses.iter().any(|known| known == status) => {
            let mut inner = Map::new();
            inner.insert("status".to_string(), Value::String(status.clone()));
            inner.insert("at".to_string(), Value::String(at_text.clone()));
            Value::Object(inner)
        }
        _ => Value::Null,
    };
    let paused = required_number(row, "paused")?;
    let mut summary = Map::new();
    summary.insert("id".to_string(), Value::String(required_string(row, "workflow_id")?));
    summary.insert("title".to_string(), Value::String(required_string(row, "title")?));
    summary.insert("steps".to_string(), required_number(row, "steps")?);
    summary.insert("updatedAt".to_string(), Value::String(required_string(row, "updated_at")?));
    summary.insert("lastRun".to_string(), last_run);
    if paused.as_f64() == Some(1.0) {
        summary.insert("paused".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(summary))
}

fn triggers_from_rows(rows: &[Value]) -> Result<Vec<Value>, String> {
    let mut entries = Vec::new();
    for row in rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let node_id = required_string(record, "node_id")?;
        let kind = required_string(record, "kind")?;
        if !STORED_TRIGGER_KINDS.contains(&kind.as_str()) {
            return Err("invalidRequest".to_string());
        }
        let next_due_at = optional_string(record, "next_due_at")?;
        let webhook_url = optional_string(record, "url")?;
        let mut entry = Map::new();
        entry.insert("nodeId".to_string(), Value::String(node_id));
        entry.insert("type".to_string(), Value::String(kind));
        entry.insert("nextDueAt".to_string(), next_due_at);
        entry.insert("webhookUrl".to_string(), webhook_url);
        entries.push(Value::Object(entry));
    }
    Ok(entries)
}

fn group_rows(rows: &[Value]) -> Result<HashMap<String, Vec<Value>>, String> {
    let mut groups: HashMap<String, Vec<Value>> = HashMap::new();
    for row in rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let workflow_id = required_string(record, "workflow_id")?;
        groups.entry(workflow_id).or_default().push(row.clone());
    }
    Ok(groups)
}

fn run_status_strings() -> Vec<String> {
    RUN_STATUSES.iter().map(|status| status.to_string()).collect()
}

fn ws_op_list_with_graphs(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let node_rows = request.get("nodeRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let edge_rows = request.get("edgeRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let nodes = group_rows(&node_rows)?;
    let edges = group_rows(&edge_rows)?;
    let statuses = run_status_strings();
    let mut entries = Vec::new();
    for row in &rows {
        let Some(record) = row.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let workflow_id = required_string(record, "workflow_id")?;
        let summary = summary_from_row(record, &statuses)?;
        let empty: Vec<Value> = Vec::new();
        let (graph, unreadable) = stored_graph_core(
            nodes.get(&workflow_id).unwrap_or(&empty),
            edges.get(&workflow_id).unwrap_or(&empty),
            record.get("strokes_json"),
        )?;
        let mut entry = Map::new();
        entry.insert("summary".to_string(), summary);
        entry.insert("graph".to_string(), graph);
        if unreadable {
            entry.insert("needsNewerApp".to_string(), Value::Bool(true));
        }
        entries.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(entries));
    ws_json_result(&Value::Object(result))
}

fn ws_op_detail(request: &Value) -> Result<Value, String> {
    let row = request
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let node_rows = request.get("nodeRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let edge_rows = request.get("edgeRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let trigger_rows = request.get("triggerRows").and_then(Value::as_array).cloned().unwrap_or_default();
    let statuses = run_status_strings();
    let summary = summary_from_row(row, &statuses)?;
    let (graph, unreadable) = stored_graph_core(&node_rows, &edge_rows, row.get("strokes_json"))?;
    let triggers = triggers_from_rows(&trigger_rows)?;
    let mut detail = Map::new();
    detail.insert("summary".to_string(), summary);
    detail.insert("graph".to_string(), graph);
    detail.insert("revision".to_string(), required_number(row, "graph_revision")?);
    detail.insert("triggers".to_string(), Value::Array(triggers));
    detail.insert("unreadable".to_string(), Value::Bool(unreadable));
    ws_json_result(&Value::Object(detail))
}

fn statement_sql(request: &Value) -> Result<Value, String> {
    let name = request
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let count = request.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    let sql = match name {
        "list" => format!("{SUMMARY_SELECT} ORDER BY w.updated_at DESC, w.workflow_id"),
        "listWithGraphs" => "SELECT * FROM workflow_nodes ORDER BY workflow_id, position, node_id".to_string(),
        "listWithGraphsEdges" => "SELECT * FROM workflow_edges ORDER BY workflow_id, position, edge_id".to_string(),
        "workflowsOfAgent" => {
            "SELECT DISTINCT workflow_id FROM workflow_nodes WHERE agent_id = ? ORDER BY workflow_id".to_string()
        }
        "detail" => format!("{SUMMARY_SELECT} WHERE w.workflow_id = ?"),
        "setPaused" => "SELECT paused FROM workflows WHERE workflow_id = ?".to_string(),
        "planSchedulesFrom" => {
            "SELECT node_id, schedule_json, timezone FROM workflow_triggers WHERE workflow_id = ? AND kind = 'schedule'"
                .to_string()
        }
        "nextTriggerDueAt" => format!(
            "SELECT MIN(t.next_due_at) AS due FROM workflow_triggers AS t\n           WHERE t.kind = 'schedule' AND t.next_due_at IS NOT NULL AND {NO_OPEN_RUN} AND {NOT_PAUSED}"
        ),
        "dueTriggers" => format!(
            "SELECT t.workflow_id, t.node_id, t.schedule_json, t.timezone, t.next_due_at FROM workflow_triggers AS t\n           WHERE t.kind = 'schedule' AND t.next_due_at IS NOT NULL AND t.next_due_at <= ? AND {NO_OPEN_RUN}\n             AND {NOT_PAUSED}\n           ORDER BY t.next_due_at, t.workflow_id, t.node_id"
        ),
        "versions" => "SELECT version_id, graph_revision, kind, created_at FROM workflow_versions WHERE workflow_id = ?\n           ORDER BY created_at DESC, version_id DESC".to_string(),
        "versionGraph" => "SELECT graph_json FROM workflow_versions WHERE workflow_id = ? AND version_id = ?".to_string(),
        "addRunVersion" => "SELECT graph_revision FROM workflow_versions WHERE workflow_id = ?\n           ORDER BY created_at DESC, version_id DESC LIMIT 1".to_string(),
        "savedNodes" => {
            let placeholders = vec!["?"; count].join(", ");
            format!("SELECT * FROM workflow_nodes WHERE node_id IN ({placeholders})")
        }
        "graph" => "SELECT * FROM workflow_nodes WHERE workflow_id = ? ORDER BY position, node_id".to_string(),
        "graphWorkflowEdges" => "SELECT * FROM workflow_edges WHERE workflow_id = ? ORDER BY position, edge_id".to_string(),
        "triggers" => "SELECT t.node_id, t.kind, CASE WHEN w.paused = 1 THEN NULL ELSE t.next_due_at END AS next_due_at, h.url\n           FROM workflow_triggers AS t\n           JOIN workflows AS w ON w.workflow_id = t.workflow_id\n           LEFT JOIN workflow_trigger_webhooks AS h ON h.workflow_id = t.workflow_id AND h.node_id = t.node_id\n           WHERE t.workflow_id = ? ORDER BY t.node_id".to_string(),
        "refusePlaceholders" => "SELECT node_id, kind FROM workflow_nodes WHERE workflow_id = ?".to_string(),
        "writeGraph" => "SELECT node_id, kind, schedule_json, timezone FROM workflow_triggers WHERE workflow_id = ?".to_string(),
        "writeGraphWorkflowNodes" => "SELECT node_id FROM workflow_nodes WHERE workflow_id = ?".to_string(),
        "revision" => "SELECT graph_revision FROM workflows WHERE workflow_id = ?".to_string(),
        "lastVersionAt" => "SELECT MAX(created_at) AS created_at FROM workflow_versions WHERE workflow_id = ?".to_string(),
        "insertWorkflows" => "INSERT INTO workflows (workflow_id, title, paused, created_at, updated_at) VALUES (?, ?, ?, ?, ?)".to_string(),
        "updateWorkflows" => "UPDATE workflows SET title = ?, updated_at = ? WHERE workflow_id = ?".to_string(),
        "updateWorkflowsForSetPaused" => "UPDATE workflows SET paused = ?, updated_at = ? WHERE workflow_id = ?".to_string(),
        "updateWorkflowTriggers" => "UPDATE workflow_triggers SET next_due_at = ?, updated_at = ? WHERE workflow_id = ? AND node_id = ?".to_string(),
        "insertWebhookRouteRevocations" => "INSERT OR IGNORE INTO projection_webhook_route_revocations (route_id, created_at)\n           SELECT route_id, ? FROM workflow_trigger_webhooks WHERE workflow_id = ?".to_string(),
        "deleteWorkflows" => "DELETE FROM workflows WHERE workflow_id = ?".to_string(),
        "updateWorkflowTriggersForAdvanceTrigger" => "UPDATE workflow_triggers SET next_due_at = ?, updated_at = ?\n         WHERE workflow_id = ? AND node_id = ? AND next_due_at = ?".to_string(),
        "insertWebhookRouteRevocationsForWriteGraph" => "INSERT OR IGNORE INTO projection_webhook_route_revocations (route_id, created_at)\n       SELECT route_id, ? FROM workflow_trigger_webhooks WHERE workflow_id = ? AND node_id = ?".to_string(),
        "deleteWorkflowTriggerWebhooks" => "DELETE FROM workflow_trigger_webhooks WHERE workflow_id = ? AND node_id = ?".to_string(),
        "deleteWorkflowTriggers" => "DELETE FROM workflow_triggers WHERE workflow_id = ? AND node_id = ?".to_string(),
        "deleteWorkflowNodes" => "DELETE FROM workflow_nodes WHERE workflow_id = ? AND node_id = ?".to_string(),
        "deleteWorkflowEdges" => "DELETE FROM workflow_edges WHERE workflow_id = ?".to_string(),
        "upsertWorkflowNodes" => "INSERT INTO workflow_nodes (workflow_id, node_id, position, kind, agent_id, x, y, width, height, font, locked,\n         fields_json, schedule_json)\n       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)\n       ON CONFLICT(workflow_id, node_id) DO UPDATE SET position = excluded.position, kind = excluded.kind,\n         agent_id = excluded.agent_id, x = excluded.x, y = excluded.y, width = excluded.width,\n         height = excluded.height, font = excluded.font, locked = excluded.locked,\n         fields_json = excluded.fields_json, schedule_json = excluded.schedule_json".to_string(),
        "insertWorkflowEdges" => "INSERT INTO workflow_edges (workflow_id, edge_id, position, from_node_id, to_node_id, port_type, branch)\n       VALUES (?, ?, ?, ?, ?, ?, ?)".to_string(),
        "upsertWorkflowTriggers" => "INSERT INTO workflow_triggers (workflow_id, node_id, kind, timezone, schedule_json, next_due_at, updated_at)\n       VALUES (?, ?, ?, ?, ?, ?, ?)\n       ON CONFLICT(workflow_id, node_id) DO UPDATE SET kind = excluded.kind, timezone = excluded.timezone,\n         schedule_json = excluded.schedule_json, next_due_at = excluded.next_due_at, updated_at = excluded.updated_at".to_string(),
        "updateWorkflowsForWriteGraph" => "UPDATE workflows SET strokes_json = ?, updated_at = ? WHERE workflow_id = ?".to_string(),
        "updateWorkflowsForBumpRevision" => "UPDATE workflows SET graph_revision = graph_revision + 1, updated_at = ? WHERE workflow_id = ?".to_string(),
        "insertWorkflowVersions" => "INSERT INTO workflow_versions (version_id, workflow_id, graph_revision, kind, graph_json, created_at)\n       VALUES (?, ?, ?, ?, ?, ?)".to_string(),
        "deleteWorkflowVersions" => "DELETE FROM workflow_versions WHERE workflow_id = ? AND version_id NOT IN (\n         SELECT version_id FROM workflow_versions WHERE workflow_id = ?\n         ORDER BY created_at DESC, version_id DESC LIMIT ?\n       )".to_string(),
        _ => return Err("invalidRequest".to_string()),
    };
    ws_string_result(sql)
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
            let node_rows = record.get("nodeRows").and_then(Value::as_array).cloned().unwrap_or_default();
            let edge_rows = record.get("edgeRows").and_then(Value::as_array).cloned().unwrap_or_default();
            let (nodes, placeholders, edges) = ws_graph_parts_value(&node_rows, &edge_rows)?;
            let rendered = json!({ "nodes": nodes, "placeholders": placeholders, "edges": edges });
            ws_string_result(rendered.to_string())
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
        Some("sql") => statement_sql(&request),
        Some("storedGraph") => ws_op_stored_graph(&request),
        Some("validGraph") => ws_op_valid_graph(&request),
        Some("graphProblem") => ws_op_graph_problem(&request),
        Some("hasUnknownFields") => ws_op_has_unknown_fields(&request),
        Some("unknownChanged") => ws_op_unknown_changed(&request),
        Some("placeholderRefused") => ws_op_placeholder_refused(&request),
        Some("writeGraphPlan") => ws_op_write_graph_plan(&request),
        Some("planSchedules") => ws_op_plan_schedules(&request),
        Some("triggerStates") => ws_op_trigger_states(&request),
        Some("dueTriggers") => ws_op_due_triggers(&request),
        Some("savedNodes") => ws_op_saved_nodes(&request),
        Some("listWithGraphs") => ws_op_list_with_graphs(&request),
        Some("detail") => ws_op_detail(&request),
        Some("versionDue") => ws_op_version_due(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
