use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}


fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}


fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}


fn field_str_array(value: &Value, key: &str) -> Option<Vec<String>> {
    let items = value.get(key)?.as_array()?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        result.push(item.as_str()?.to_string());
    }
    Some(result)
}


const COLUMN_GAP: f64 = 120.0;
const ROW_GAP: f64 = 64.0;
const MAX_COORDINATE: f64 = 1_000_000.0;

fn card_size(node: &Value) -> (f64, f64) {
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("");
    let usual = match kind {
        "trigger" => (320.0, 210.0),
        "agent" => (350.0, 230.0),
        "llm" => (350.0, 230.0),
        "condition" => (300.0, 200.0),
        "approval" => (300.0, 180.0),
        "output" => (320.0, 170.0),
        "prompt" => (296.0, 151.0),
        "image" => (300.0, 300.0),
        "asset" => (240.0, 240.0),
        "note" => (240.0, 240.0),
        "shape" => (208.0, 128.0),
        "text" => (240.0, 48.0),
        _ => (200.0, 80.0),
    };
    let width = node.get("size").and_then(|size| size.get("width")).and_then(Value::as_f64).unwrap_or(usual.0);
    let height = node.get("size").and_then(|size| size.get("height")).and_then(Value::as_f64).unwrap_or(usual.1);
    (width, height)
}


fn clamp_coordinate(value: f64) -> f64 {
    value.max(-MAX_COORDINATE).min(MAX_COORDINATE)
}


fn node_at(node: &Value) -> (f64, f64) {
    let at = node.get("at");
    let x = at.and_then(|point| point.get("x")).and_then(Value::as_f64).unwrap_or(0.0);
    let y = at.and_then(|point| point.get("y")).and_then(Value::as_f64).unwrap_or(0.0);
    (x, y)
}

fn crowds(node: &Value, at: (f64, f64), other: &Value) -> bool {
    let size = card_size(node);
    let near = card_size(other);
    let (other_x, other_y) = node_at(other);
    at.0 < other_x + near.0 + COLUMN_GAP
        && other_x < at.0 + size.0 + COLUMN_GAP
        && at.1 < other_y + near.1 + ROW_GAP
        && other_y < at.1 + size.1 + ROW_GAP
}

fn free_place(node: &Value, at: (f64, f64), others: &[Value]) -> (f64, f64) {
    let mut y = at.1;
    loop {
        let blocking = others.iter().find(|other| crowds(node, (at.0, y), other));
        match blocking {
            Some(block) => {
                let block_height = card_size(block).1;
                let block_y = node_at(block).1;
                y = block_y + block_height + ROW_GAP;
            }
            None => break,
        }
    }
    (clamp_coordinate(at.0), clamp_coordinate(y))
}

fn str_field(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn layout_nodes(nodes: &[Value], edges: &[Value], moving: &[String]) -> Vec<Value> {
    let is_moving = |node: &Value| moving.iter().any(|id| id == &str_field(node, "id"));
    let flow: Vec<&Value> = nodes.iter().filter(|node| is_moving(node)).collect();
    if flow.is_empty() {
        return nodes.to_vec();
    }
    let inner: Vec<&Value> = edges
        .iter()
        .filter(|edge| {
            let from = str_field(edge, "from");
            let to = str_field(edge, "to");
            moving.contains(&from) && moving.contains(&to) && from != to
        })
        .collect();
    let inputs_of = |id: &str| -> Vec<&Value> {
        inner.iter().filter(|edge| str_field(edge, "to") == id).cloned().collect()
    };
    let mut layer: Vec<(String, i64)> = Vec::new();
    let layer_of = |layer: &Vec<(String, i64)>, id: &str| -> Option<i64> {
        layer.iter().find(|(entry_id, _)| entry_id == id).map(|(_, value)| *value)
    };
    while layer.len() < flow.len() {
        let open: Vec<&Value> = flow.iter().filter(|node| layer_of(&layer, &str_field(node, "id")).is_none()).cloned().collect();
        let ready: Vec<&Value> = open
            .iter()
            .filter(|node| {
                let id = str_field(node, "id");
                inputs_of(&id).iter().all(|edge| layer_of(&layer, &str_field(edge, "from")).is_some())
            })
            .cloned()
            .collect();
        let chosen = if ready.is_empty() { open.into_iter().take(1).collect::<Vec<_>>() } else { ready };
        for node in chosen {
            let id = str_field(node, "id");
            let computed = inputs_of(&id)
                .iter()
                .map(|edge| layer_of(&layer, &str_field(edge, "from")).unwrap_or(-1))
                .max()
                .unwrap_or(-1);
            layer.push((id, computed + 1));
        }
    }
    for node in &flow {
        let id = str_field(node, "id");
        if str_field(node, "kind") == "trigger" || !inputs_of(&id).is_empty() {
            continue;
        }
        let next: Vec<i64> = inner
            .iter()
            .filter(|edge| str_field(edge, "from") == id)
            .map(|edge| layer_of(&layer, &str_field(edge, "to")).unwrap_or(0))
            .collect();
        if !next.is_empty() {
            let value = *next.iter().min().unwrap() - 1;
            let value = value.max(0);
            if let Some(entry) = layer.iter_mut().find(|(entry_id, _)| *entry_id == id) {
                entry.1 = value;
            }
        }
    }
    let columns = (layer.iter().map(|(_, value)| *value).max().unwrap_or(0) + 1) as usize;
    let left = flow.iter().map(|node| node_at(node).0).fold(f64::INFINITY, f64::min);
    let top = flow.iter().map(|node| node_at(node).1).fold(f64::INFINITY, f64::min);
    let mut xs: Vec<f64> = Vec::new();
    let mut x = left;
    for column in 0..columns {
        xs.push(x);
        let widest = flow
            .iter()
            .filter(|node| layer_of(&layer, &str_field(node, "id")) == Some(column as i64))
            .map(|node| card_size(node).0)
            .fold(0.0f64, f64::max);
        x += widest.max(0.0) + COLUMN_GAP;
    }
    let order_of = |id: &str| -> usize {
        nodes.iter().position(|node| str_field(node, "id") == id).unwrap_or(0)
    };
    let kept: Vec<Value> = nodes.iter().filter(|node| !is_moving(node)).cloned().collect();
    let mut done: Vec<Value> = Vec::new();
    for column in 0..columns {
        let mut ranked: Vec<(Value, f64, i64)> = Vec::new();
        for node in flow.iter().filter(|node| layer_of(&layer, &str_field(node, "id")) == Some(column as i64)) {
            let id = str_field(node, "id");
            let mut placed: Vec<(f64, i64)> = Vec::new();
            for edge in inputs_of(&id) {
                let from_id = str_field(edge, "from");
                if let Some(from_node) = done.iter().find(|entry| str_field(entry, "id") == from_id) {
                    let branch = if str_field(edge, "branch") == "no" { 1 } else { 0 };
                    placed.push((node_at(from_node).1, branch));
                }
            }
            placed.sort_by(|left, right| left.0.partial_cmp(&right.0).unwrap_or(std::cmp::Ordering::Equal).then(left.1.cmp(&right.1)));
            let (y, branch) = placed.first().cloned().unwrap_or((top, 0));
            ranked.push(((*node).clone(), y, branch));
        }
        ranked.sort_by(|left, right| {
            left.1
                .partial_cmp(&right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(left.2.cmp(&right.2))
                .then(order_of(&str_field(&left.0, "id")).cmp(&order_of(&str_field(&right.0, "id"))))
        });
        let mut below = f64::NEG_INFINITY;
        for (node, y, _) in ranked {
            let others: Vec<Value> = kept.iter().cloned().chain(done.iter().cloned()).collect();
            let place = free_place(&node, (*xs.get(column).unwrap_or(&left), y.max(below)), &others);
            let mut placed_node = node.clone();
            if let Some(object) = placed_node.as_object_mut() {
                object.insert(
                    "at".to_string(),
                    serde_json::json!({ "x": place.0, "y": place.1 }),
                );
            }
            below = place.1 + card_size(&node).1 + ROW_GAP;
            done.push(placed_node);
        }
    }
    nodes
        .iter()
        .map(|node| {
            let id = str_field(node, "id");
            done.iter().find(|entry| str_field(entry, "id") == id).cloned().unwrap_or_else(|| node.clone())
        })
        .collect()
}

fn merge_fields(fields: &serde_json::Map<String, Value>, patch: Option<&serde_json::Map<String, Value>>) -> Value {
    let mut next = fields.clone();
    if let Some(patch) = patch {
        for (name, value) in patch {
            if value.is_null() {
                next.remove(name);
            } else {
                next.insert(name.clone(), value.clone());
            }
        }
    }
    Value::Object(next)
}

fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn utf16_slice(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    String::from_utf16_lossy(&units)
}

fn collapse_whitespace(text: &str) -> String {
    let mut result = String::new();
    let mut in_run = false;
    for character in text.chars() {
        if is_js_whitespace(character) {
            if !in_run {
                result.push(' ');
                in_run = true;
            }
        } else {
            result.push(character);
            in_run = false;
        }
    }
    result
}

fn step_label(kind: &str, field_value: Option<&str>, name_value: &str) -> String {
    let named = name_value.trim();
    let base = if !named.is_empty() {
        named
    } else {
        field_value.unwrap_or("")
    };
    let collapsed = collapse_whitespace(base);
    let text = collapsed.trim_matches(|character| is_js_whitespace(character));
    let label = if utf16_len(text) > 40 {
        format!("{}\u{2026}", utf16_slice(text, 40))
    } else {
        text.to_string()
    };
    format!("{kind}\u{0}{label}")
}

fn list_field(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => text
            .split('\n')
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn is_github_repository_name(value: &str) -> bool {
    let Some((owner, repo)) = value.split_once('/') else {
        return false;
    };
    if owner.is_empty() || owner.len() > 39 || repo.is_empty() || repo.len() > 100 {
        return false;
    }
    let mut owner_chars = owner.chars();
    match owner_chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    owner_chars.all(|character| character.is_ascii_alphanumeric() || character == '-')
        && repo
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-'))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn place_node(nodes: &[Value], node: &Value, upstream: Option<&Value>, branch: Option<&str>) -> (f64, f64) {
    let node_id = str_field(node, "id");
    let others: Vec<Value> = nodes
        .iter()
        .filter(|other| str_field(other, "id") != node_id)
        .cloned()
        .collect();
    if let Some(upstream) = upstream {
        let (up_x, up_y) = node_at(upstream);
        let x = up_x + card_size(upstream).0 + COLUMN_GAP;
        let y = up_y
            + if branch == Some("no") {
                card_size(node).1 + ROW_GAP
            } else {
                0.0
            };
        return free_place(node, (x, y), &others);
    }
    if others.is_empty() {
        return (0.0, 0.0);
    }
    let x = others.iter().map(|other| node_at(other).0).fold(f64::INFINITY, f64::min);
    let y = others
        .iter()
        .map(|other| node_at(other).1 + card_size(other).1)
        .fold(f64::NEG_INFINITY, f64::max)
        + ROW_GAP;
    free_place(node, (x, y), &others)
}

fn arrange_inserted(start: &[Value], edges: &[Value], placed: &[Value], pinned: &[String]) -> Vec<Value> {
    let mut nodes: Vec<Value> = start.to_vec();
    let placed_ids: Vec<String> = placed
        .iter()
        .map(|item| item.get("id").and_then(Value::as_str).unwrap_or("").to_string())
        .collect();
    let find_node = |nodes: &[Value], id: &str| nodes.iter().find(|node| str_field(node, "id") == id).cloned();
    for item in placed {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let with_from = item.get("withFrom").and_then(Value::as_bool).unwrap_or(false);
        let Some(node) = find_node(&nodes, &id) else {
            continue;
        };
        let source = edges.iter().find(|edge| str_field(edge, "to") == id).cloned();
        let upstream = source.as_ref().and_then(|edge| find_node(&nodes, &str_field(edge, "from")));
        let Some(upstream) = upstream else {
            continue;
        };
        let later: Vec<String> = edges
            .iter()
            .filter(|edge| str_field(edge, "from") == id && !placed_ids.iter().any(|added| added == &str_field(edge, "to")))
            .map(|edge| str_field(edge, "to"))
            .collect();
        if with_from && later.is_empty() {
            continue;
        }
        let column = node_at(&upstream).0 + card_size(&upstream).0 + COLUMN_GAP;
        let nearest = later
            .iter()
            .map(|target| {
                find_node(&nodes, target)
                    .map(|found| node_at(&found).0)
                    .unwrap_or(f64::INFINITY)
            })
            .fold(f64::INFINITY, f64::min);
        let shift = column + card_size(&node).0 + COLUMN_GAP - nearest;
        if shift > 0.0 {
            let mut moving: Vec<String> = Vec::new();
            let mut queue: Vec<String> = later.clone();
            let mut head = 0usize;
            while head < queue.len() {
                let next = queue[head].clone();
                head += 1;
                if next == id || moving.iter().any(|known| known == &next) {
                    continue;
                }
                moving.push(next.clone());
                for edge in edges.iter().filter(|edge| str_field(edge, "from") == next) {
                    queue.push(str_field(edge, "to"));
                }
            }
            for entry in nodes.iter_mut() {
                let entry_id = str_field(entry, "id");
                let locked = entry.get("locked").and_then(Value::as_bool) == Some(true);
                if moving.iter().any(|known| known == &entry_id) && !locked && !pinned.iter().any(|known| known == &entry_id) {
                    if let Some(record) = entry.as_object_mut() {
                        let (x, y) = node_at(&Value::Object(record.clone()));
                        record.insert(
                            "at".to_string(),
                            serde_json::json!({ "x": clamp_coordinate(x + shift), "y": y }),
                        );
                    }
                }
            }
        }
        let branch = source.as_ref().and_then(|edge| edge.get("branch").and_then(Value::as_str).map(|text| text.to_string()));
        let at = place_node(&nodes, &node, Some(&upstream), branch.as_deref());
        for entry in nodes.iter_mut() {
            if str_field(entry, "id") == id {
                if let Some(record) = entry.as_object_mut() {
                    record.insert("at".to_string(), serde_json::json!({ "x": at.0, "y": at.1 }));
                }
            }
        }
    }
    nodes
}

fn new_edge_json(
    from: &Value,
    to: &Value,
    edge_type: Option<&str>,
    branch: Option<&str>,
    op: f64,
    ports_out: &[String],
    ports_in: &[String],
) -> String {
    let from_id = str_field(from, "id");
    let to_id = str_field(to, "id");
    let from_kind = str_field(from, "kind");
    let to_kind = str_field(to, "kind");
    if from_id == to_id {
        return serde_json::json!({ "refusal": format!("Op {}: a node cannot connect to itself.", op as i64) }).to_string();
    }
    let port = match edge_type {
        Some(text) => Some(text.to_string()),
        None => ports_out
            .iter()
            .find(|candidate| ports_in.iter().any(|allowed| allowed == *candidate))
            .cloned(),
    };
    let Some(port) = port else {
        return serde_json::json!({ "refusal": format!("Op {}: {from_kind} cannot connect to {to_kind}.", op as i64) }).to_string();
    };
    let branch_text = branch.unwrap_or("");
    let edge_id = if branch_text.is_empty() {
        format!("{from_id}>{to_id}:{port}")
    } else {
        format!("{from_id}.{branch_text}>{to_id}:{port}")
    };
    let mut edge = serde_json::Map::new();
    edge.insert("id".to_string(), Value::String(edge_id));
    edge.insert("from".to_string(), Value::String(from_id));
    edge.insert("to".to_string(), Value::String(to_id));
    edge.insert("type".to_string(), Value::String(port));
    if !branch_text.is_empty() {
        edge.insert("branch".to_string(), Value::String(branch_text.to_string()));
    }
    serde_json::json!({ "edge": edge }).to_string()
}

fn compact_step(
    step: &serde_json::Map<String, Value>,
    label: &serde_json::Map<String, Value>,
    output_cut: Option<&str>,
    settings: &serde_json::Map<String, Value>,
) -> serde_json::Map<String, Value> {
    let mut result = serde_json::Map::new();
    result.insert("stepId".to_string(), step.get("id").cloned().unwrap_or(Value::Null));
    result.insert("nodeId".to_string(), step.get("nodeId").cloned().unwrap_or(Value::Null));
    for (key, value) in label {
        result.insert(key.clone(), value.clone());
    }
    result.insert("status".to_string(), step.get("status").cloned().unwrap_or(Value::Null));
    if step.get("waiting").and_then(Value::as_bool) == Some(true) {
        result.insert("waitsInAgentQueue".to_string(), Value::Bool(true));
    }
    if let Some(branch) = step.get("branch") {
        if !branch.is_null() {
            result.insert("branch".to_string(), branch.clone());
        }
    }
    if let Some(error) = step.get("error") {
        if !error.is_null() {
            result.insert("error".to_string(), error.clone());
        }
    }
    if let Some(output) = output_cut {
        result.insert("output".to_string(), Value::String(output.to_string()));
    }
    for (key, value) in settings {
        result.insert(key.clone(), value.clone());
    }
    result
}

fn compact_run(run: &serde_json::Map<String, Value>, steps: &[Value]) -> serde_json::Map<String, Value> {
    let mut result = serde_json::Map::new();
    result.insert("runId".to_string(), run.get("id").cloned().unwrap_or(Value::Null));
    result.insert("number".to_string(), run.get("number").cloned().unwrap_or(Value::Null));
    result.insert("status".to_string(), run.get("status").cloned().unwrap_or(Value::Null));
    if let Some(error) = run.get("error") {
        if !error.is_null() {
            result.insert("error".to_string(), error.clone());
        }
    }
    result.insert("startedAt".to_string(), run.get("startedAt").cloned().unwrap_or(Value::Null));
    result.insert("steps".to_string(), Value::Array(steps.to_vec()));
    result
}

fn graph_problem_text(is_valid: bool, found: &Value, problem_text: Option<&str>) -> String {
    if !is_valid {
        return "The workflow is over a limit or has an invalid node or field.".to_string();
    }
    let Some(record) = found.as_object() else {
        return String::new();
    };
    let edge_from = record
        .get("edge")
        .and_then(|edge| edge.get("from"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let edge_to = record
        .get("edge")
        .and_then(|edge| edge.get("to"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let problem = record.get("problem").and_then(Value::as_str).unwrap_or("");
    let text = problem_text.unwrap_or(problem);
    format!("Edge {edge_from} -> {edge_to}: {text}.")
}

fn number_result(value: f64) -> Result<Value, String> {
    let number = serde_json::Number::from_f64(value).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Number(number));
    Ok(Value::Object(result))
}

fn point_xy(point: &Value) -> (f64, f64) {
    (
        point.get("x").and_then(Value::as_f64).unwrap_or(0.0),
        point.get("y").and_then(Value::as_f64).unwrap_or(0.0),
    )
}

fn wl_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn wl_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn wl_op_new_answer_problems(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let before: Vec<Value> = record.get("beforeProblems").and_then(Value::as_array).cloned().unwrap_or_default();
    let applied: Vec<Value> = record.get("appliedProblems").and_then(Value::as_array).cloned().unwrap_or_default();
    let ids: Vec<(String, String)> = match record.get("ids") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                let pair = item.as_array()?;
                Some((
                    pair.first()?.as_str()?.to_string(),
                    pair.get(1)?.as_str()?.to_string(),
                ))
            })
            .collect(),
        _ => Vec::new(),
    };
    let known: Vec<String> = before.iter().map(|problem| problem.to_string()).collect();
    let found: Vec<&Value> = applied
        .iter()
        .filter(|problem| !known.contains(&problem.to_string()))
        .collect();
    let named = |problem: &Value| -> String {
        let Some(entry) = problem.as_object() else {
            return String::new();
        };
        let node_id = wl_text(entry, "nodeId");
        let reference = ids
            .iter()
            .find(|(_, id)| *id == node_id)
            .map(|(name, _)| name.clone())
            .unwrap_or_else(|| node_id.clone());
        format!("Node {}: {}", reference, wl_text(entry, "text"))
    };
    let refused = found.iter().find(|problem| {
        problem.as_object().and_then(|entry| entry.get("code")).and_then(Value::as_str) != Some("template")
    });
    let notes: Vec<Value> = found
        .iter()
        .filter(|problem| problem.as_object().and_then(|entry| entry.get("code")).and_then(Value::as_str) == Some("template"))
        .map(|problem| Value::String(named(problem)))
        .collect();
    let mut out = Map::new();
    out.insert(
        "refusal".to_string(),
        refused.map_or(Value::Null, |problem| Value::String(named(problem))),
    );
    out.insert("notes".to_string(), Value::Array(notes));
    wl_string_result(Value::Object(out).to_string())
}

fn wl_op_check_agent_step_model(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if wl_text(&record, "kind") != "agent" {
        return wl_string_result("null".to_string());
    }
    let patch = record.get("patch").and_then(Value::as_object).cloned().unwrap_or_default();
    let fields: Vec<String> = match record.get("stepModelFields") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let given: Vec<String> = fields
        .iter()
        .filter(|name| {
            patch
                .get(name.as_str())
                .map_or(false, |value| !value.is_null() && value.as_str().map_or(true, |text| !text.is_empty()))
        })
        .cloned()
        .collect();
    if given.is_empty() {
        return wl_string_result("null".to_string());
    }
    let op = record
        .get("opIndex")
        .and_then(Value::as_i64)
        .or_else(|| record.get("op").and_then(Value::as_i64))
        .unwrap_or(0);
    wl_string_result(format!(
        "Op {}: an agent step runs on its agent's model, so it has no {}. For another model, add an llm step.",
        op,
        given.join(", ")
    ))
}

fn wl_op_check_media(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if wl_text(&record, "nodeKind") != "image" {
        return wl_string_result("null".to_string());
    }
    let op = record
        .get("opIndex")
        .and_then(Value::as_i64)
        .or_else(|| record.get("op").and_then(Value::as_i64))
        .unwrap_or(0);
    let media_kinds: Vec<String> = match record.get("mediaKinds") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    if record.get("mediaPresent") == Some(&Value::Bool(true)) {
        let media = wl_text(&record, "mediaShown");
        if !media_kinds.contains(&media) {
            return wl_string_result(format!(
                "Op {}: media \"{}\" is unknown. Set media to one of: {}.",
                op,
                media,
                media_kinds.join(", ")
            ));
        }
    }
    let model = record.get("modelShown").and_then(Value::as_str).unwrap_or("");
    if model.is_empty() {
        return wl_string_result("null".to_string());
    }
    if record.get("catalogSource") == Some(&Value::Bool(true)) {
        return wl_string_result("null".to_string());
    }
    let known: Vec<String> = match record.get("knownModels") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    if known.contains(&model.to_string()) {
        return wl_string_result("null".to_string());
    }
    wl_string_result(format!(
        "Op {}: model \"{}\" cannot make {}. Leave out model, or set one of: {}.",
        op,
        model,
        wl_text(&record, "mediaKind"),
        known.join(", ")
    ))
}

fn wl_make_edge(
    ports: &Map<String, Value>,
    from: &Value,
    to: &Value,
    edge_type: Option<&str>,
    branch: Option<&str>,
    op: i64,
) -> Result<Value, String> {
    let port_list = |node: &Value, key: &str| -> Vec<String> {
        let kind = str_field(node, "kind");
        ports
            .get(&kind)
            .and_then(|entry| entry.get(key))
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
            .unwrap_or_default()
    };
    let ports_out = port_list(from, "out");
    let ports_in = port_list(to, "in");
    let text = new_edge_json(from, to, edge_type, branch, op as f64, &ports_out, &ports_in);
    let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if let Some(refusal) = parsed.get("refusal").and_then(Value::as_str) {
        return Err(refusal.to_string());
    }
    Ok(parsed.get("edge").cloned().unwrap_or(Value::Null))
}

fn wl_apply_loop(
    graph: &Map<String, Value>,
    ops: &[Value],
    tidy: bool,
    uuids: &[String],
    prepared: &[Value],
    ports: &Map<String, Value>,
    annotation_kinds: &[String],
) -> Result<(Vec<Value>, Vec<Value>, Vec<(String, String)>, Vec<Value>, Vec<String>), String> {
    let mut nodes: Vec<Value> = graph
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut edges: Vec<Value> = graph
        .get("edges")
        .and_then(Value::as_array)
        .cloned().unwrap_or_default();
    let mut ids: Vec<(String, String)> = Vec::new();
    let mut placed: Vec<Value> = Vec::new();
    let mut pinned: Vec<String> = Vec::new();
    let mut uuid_index = 0usize;
    let resolve = |nodes: &[Value], ids: &[(String, String)], reference: Option<&str>, op: i64| -> Result<Value, String> {
        let Some(reference) = reference else {
            return Err(format!("Op {}: name the node.", op));
        };
        let id = ids
            .iter()
            .rev()
            .find(|(name, _)| name == reference)
            .map(|(_, target)| target.clone())
            .unwrap_or_else(|| reference.to_string());
        nodes
            .iter()
            .find(|node| str_field(node, "id") == id)
            .cloned()
            .ok_or_else(|| format!("Op {}: no node {}.", op, reference))
    };
    for (index, op) in ops.iter().enumerate() {
        let n = index as i64 + 1;
        let prep = prepared.get(index).and_then(Value::as_object);
        let prep_error = prep
            .and_then(|entry| entry.get("error"))
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(|text| text.to_string());
        let node_ref = op.get("node").and_then(Value::as_str);
        match op.get("op").and_then(Value::as_str).unwrap_or("") {
            "add" => {
                let kind = op.get("kind").and_then(Value::as_str).unwrap_or("");
                if kind.is_empty() {
                    return Err(format!("Op {}: add needs kind.", n));
                }
                let refname = op.get("ref").and_then(Value::as_str);
                if let Some(refname) = refname {
                    if ids.iter().any(|(name, _)| name == refname) {
                        return Err(format!("Op {}: ref {} is already used.", n, refname));
                    }
                }
                if let Some(message) = prep_error {
                    return Err(message);
                }
                let uuid = uuids.get(uuid_index).cloned().unwrap_or_default();
                uuid_index += 1;
                let id = format!("{}-{}", kind, uuid);
                let mut node = prep
                    .and_then(|entry| entry.get("node"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let upstream: Option<Value> = if op.get("from").and_then(Value::as_str).is_some() {
                    Some(resolve(&nodes, &ids_values(&ids), op.get("from").and_then(Value::as_str), n)?)
                } else {
                    None
                };
                let branch = op.get("branch").and_then(Value::as_str);
                let at = if let Some(point) = op.get("at").and_then(Value::as_object) {
                    (
                        clamp_coordinate(point.get("x").and_then(Value::as_f64).unwrap_or(0.0)),
                        clamp_coordinate(point.get("y").and_then(Value::as_f64).unwrap_or(0.0)),
                    )
                } else {
                    place_node(&nodes, &Value::Object(node.clone()), upstream.as_ref(), branch)
                };
                node.insert(
                    "at".to_string(),
                    serde_json::json!({ "x": at.0, "y": at.1 }),
                );
                nodes.push(Value::Object(node.clone()));
                let node_value = Value::Object(node);
                if op.get("at").is_some() {
                    pinned.push(id.clone());
                } else {
                    let mut placed_entry = Map::new();
                    placed_entry.insert("id".to_string(), Value::String(id.clone()));
                    placed_entry.insert("withFrom".to_string(), Value::Bool(upstream.is_some()));
                    placed.push(Value::Object(placed_entry));
                }
                if let Some(refname) = refname {
                    ids.push((refname.to_string(), id.clone()));
                }
                if let Some(upstream_node) = &upstream {
                    let edge = wl_make_edge(
                        ports,
                        upstream_node,
                        &node_value,
                        op.get("type").and_then(Value::as_str),
                        branch,
                        n,
                    )?;
                    edges.push(edge);
                }
            }
            "update" => {
                let node = resolve(&nodes, &ids_values(&ids), node_ref, n)?;
                if let Some(message) = prep_error {
                    return Err(message);
                }
                let node_id = str_field(&node, "id");
                let prep_node = prep
                    .and_then(|entry| entry.get("node"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let mut next = node.as_object().cloned().unwrap_or_default();
                next.insert(
                    "fields".to_string(),
                    prep_node.get("fields").cloned().unwrap_or(Value::Null),
                );
                match prep_node.get("schedule") {
                    Some(schedule) => {
                        next.insert("schedule".to_string(), schedule.clone());
                    }
                    None => {
                        next.remove("schedule");
                    }
                }
                if let Some(slot) = nodes.iter_mut().find(|candidate| str_field(candidate, "id") == node_id) {
                    *slot = Value::Object(next);
                }
            }
            "move" => {
                let node = resolve(&nodes, &ids_values(&ids), node_ref, n)?;
                let node_id = str_field(&node, "id");
                if node.get("locked") == Some(&Value::Bool(true)) {
                    return Err(format!("Op {}: node {} is locked.", n, node_id));
                }
                let Some(point) = op.get("at").and_then(Value::as_object) else {
                    return Err(format!("Op {}: move needs at.", n));
                };
                let at = serde_json::json!({
                    "x": clamp_coordinate(point.get("x").and_then(Value::as_f64).unwrap_or(0.0)),
                    "y": clamp_coordinate(point.get("y").and_then(Value::as_f64).unwrap_or(0.0)),
                });
                if let Some(slot) = nodes.iter_mut().find(|candidate| str_field(candidate, "id") == node_id) {
                    if let Some(record) = slot.as_object_mut() {
                        record.insert("at".to_string(), at);
                    }
                }
                pinned.push(node_id);
            }
            "remove" => {
                let node = resolve(&nodes, &ids_values(&ids), node_ref, n)?;
                let node_id = str_field(&node, "id");
                if node.get("locked") == Some(&Value::Bool(true)) {
                    return Err(format!("Op {}: node {} is locked.", n, node_id));
                }
                nodes.retain(|candidate| str_field(candidate, "id") != node_id);
                edges.retain(|edge| {
                    edge.get("from").and_then(Value::as_str) != Some(node_id.as_str())
                        && edge.get("to").and_then(Value::as_str) != Some(node_id.as_str())
                });
            }
            "connect" => {
                let from = resolve(&nodes, &ids_values(&ids), op.get("from").and_then(Value::as_str), n)?;
                let to = resolve(&nodes, &ids_values(&ids), op.get("to").and_then(Value::as_str), n)?;
                let edge = wl_make_edge(
                    ports,
                    &from,
                    &to,
                    op.get("type").and_then(Value::as_str),
                    op.get("branch").and_then(Value::as_str),
                    n,
                )?;
                if !edges.iter().any(|existing| existing.get("id") == edge.get("id")) {
                    edges.push(edge);
                }
            }
            "disconnect" => {
                let from = resolve(&nodes, &ids_values(&ids), op.get("from").and_then(Value::as_str), n)?;
                let to = resolve(&nodes, &ids_values(&ids), op.get("to").and_then(Value::as_str), n)?;
                let from_id = str_field(&from, "id");
                let to_id = str_field(&to, "id");
                let before = edges.len();
                edges.retain(|edge| {
                    !(edge.get("from").and_then(Value::as_str) == Some(from_id.as_str())
                        && edge.get("to").and_then(Value::as_str) == Some(to_id.as_str()))
                });
                if edges.len() == before {
                    return Err(format!(
                        "Op {}: no edge from {} to {}.",
                        n,
                        op.get("from").and_then(Value::as_str).unwrap_or(""),
                        op.get("to").and_then(Value::as_str).unwrap_or("")
                    ));
                }
            }
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok((nodes, edges, ids, placed, pinned))
}

fn ids_values(ids: &[(String, String)]) -> Vec<(String, String)> {
    ids.to_vec()
}

fn js_string_value(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { js_string_value(Some(item)) })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn integer_in_range(value: Option<&Value>, min: i64, max: i64) -> bool {
    value
        .and_then(Value::as_f64)
        .is_some_and(|number| number.fract() == 0.0 && number >= min as f64 && number <= max as f64)
}

fn is_routine_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 5
        && bytes[2] == b':'
        && bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[3].is_ascii_digit()
        && bytes[4].is_ascii_digit()
        && text[..2].parse::<u32>().is_ok_and(|hour| hour <= 23)
        && text[3..].parse::<u32>().is_ok_and(|minute| minute <= 59)
}

fn is_routine_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| text[range].bytes().all(|byte| byte.is_ascii_digit());
    if !digits(0..4) || !digits(5..7) || !digits(8..10) {
        return false;
    }
    let year: i64 = text[..4].parse().unwrap_or(0);
    let month: u32 = text[5..7].parse().unwrap_or(0);
    let day: u32 = text[8..].parse().unwrap_or(0);
    if !(1..=12).contains(&month) {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if leap {
                29
            } else {
                28
            }
        }
    };
    (1..=days_in_month).contains(&day)
}

fn anchor_date_valid(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 10 || !is_routine_date(&trimmed[..10]) {
        return false;
    }
    let rest = &trimmed[10..];
    if rest.is_empty() {
        return true;
    }
    let Some(rest) = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' ')) else {
        return false;
    };
    let time_ok = rest.len() >= 5
        && rest.as_bytes()[2] == b':'
        && rest[..2].bytes().all(|byte| byte.is_ascii_digit())
        && rest[3..5].bytes().all(|byte| byte.is_ascii_digit())
        && rest[..2].parse::<u32>().is_ok_and(|hour| hour <= 23)
        && rest[3..5].parse::<u32>().is_ok_and(|minute| minute <= 59);
    time_ok
}

fn is_routine_schedule(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    let Some(kind) = record.get("kind").and_then(Value::as_str) else {
        return false;
    };
    let field = |key: &str| record.get(key);
    match kind {
        "hourly" => integer_in_range(field("minute"), 0, 59),
        "daily" | "weekdays" => field("time").and_then(Value::as_str).is_some_and(is_routine_time),
        "weekly" => {
            integer_in_range(field("weekday"), 0, 6)
                && field("time").and_then(Value::as_str).is_some_and(is_routine_time)
        }
        "monthly" => {
            integer_in_range(field("day"), 1, 31)
                && field("time").and_then(Value::as_str).is_some_and(is_routine_time)
        }
        "interval" => {
            integer_in_range(field("amount"), 1, 100_000)
                && matches!(field("unit").and_then(Value::as_str), Some("minutes" | "hours" | "days"))
                && field("anchorAt")
                    .and_then(Value::as_str)
                    .is_some_and(anchor_date_valid)
        }
        "advanced" => {
            let months_ok = field("months").and_then(Value::as_array).is_some_and(|months| {
                !months.is_empty() && months.iter().all(|month| integer_in_range(Some(month), 1, 12))
            });
            let days = field("days");
            let days_ok = days.and_then(Value::as_object).is_some_and(|selection| {
                let selection_kind = selection.get("kind").and_then(Value::as_str).unwrap_or("");
                if selection_kind == "every-day" {
                    return true;
                }
                let Some(days) = selection.get("days").and_then(Value::as_array) else {
                    return false;
                };
                if days.is_empty() {
                    return false;
                }
                match selection_kind {
                    "days-of-week" => days.iter().all(|day| integer_in_range(Some(day), 0, 6)),
                    "days-of-month" => days.iter().all(|day| integer_in_range(Some(day), 1, 31)),
                    _ => false,
                }
            });
            let time_selection = field("time");
            let time_ok = time_selection.and_then(Value::as_object).is_some_and(|selection| {
                let selection_kind = selection.get("kind").and_then(Value::as_str).unwrap_or("");
                if selection_kind == "at-time" {
                    return selection.get("time").and_then(Value::as_str).is_some_and(is_routine_time);
                }
                selection_kind == "every"
                    && integer_in_range(selection.get("amount"), 1, 100_000)
                    && matches!(selection.get("unit").and_then(Value::as_str), Some("minutes" | "hours"))
            });
            months_ok && days_ok && time_ok
        }
        "custom" => field("expression")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty() && text.encode_utf16().count() <= 255),
        "once" => {
            field("date").and_then(Value::as_str).is_some_and(is_routine_date)
                && field("time").and_then(Value::as_str).is_some_and(is_routine_time)
        }
        _ => false,
    }
}

fn sim_check_agent_step_model(kind: &str, patch: Option<&Map<String, Value>>, step_fields: &[String], op: i64) -> Option<String> {
    if kind != "agent" {
        return None;
    }
    let empty = Map::new();
    let patch = patch.unwrap_or(&empty);
    let given: Vec<String> = step_fields
        .iter()
        .filter(|name| {
            patch
                .get(name.as_str())
                .is_some_and(|value| !value.is_null() && value.as_str().map_or(true, |text| !text.is_empty()))
        })
        .cloned()
        .collect();
    if given.is_empty() {
        None
    } else {
        Some(format!(
            "Op {}: an agent step runs on its agent's model, so it has no {}. For another model, add an llm step.",
            op,
            given.join(", ")
        ))
    }
}

fn sim_check_media(
    node_kind: &str,
    op: i64,
    fields: &Map<String, Value>,
    media_kinds: &[String],
    media_models: &[Value],
) -> Option<String> {
    if node_kind != "image" {
        return None;
    }
    if fields.contains_key("media") {
        let media = js_string_value(fields.get("media"));
        if !media_kinds.iter().any(|known| known == &media) {
            return Some(format!(
                "Op {}: media \"{}\" is unknown. Set media to one of: {}.",
                op,
                media,
                media_kinds.join(", ")
            ));
        }
    }
    let model = match fields.get("model") {
        Some(Value::String(text)) => text.clone(),
        None => String::new(),
        Some(value) => js_string_value(Some(value)),
    };
    if model.is_empty() {
        return None;
    }
    let catalog_source = fields.get("model").and_then(Value::as_str).is_some_and(|id| {
        id.starts_with("openbot-") || id.starts_with("sunra-") || id.starts_with("higgsfield-")
    });
    if catalog_source {
        return None;
    }
    let media_kind = if fields.get("media").and_then(Value::as_str) == Some("video") {
        "video"
    } else {
        "image"
    };
    let known: Vec<String> = media_models
        .iter()
        .filter(|item| {
            item.get("kinds")
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some(media_kind)))
        })
        .filter_map(|item| item.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    if known.contains(&model) {
        return None;
    }
    Some(format!(
        "Op {}: model \"{}\" cannot make {}. Leave out model, or set one of: {}.",
        op,
        model,
        media_kind,
        known.join(", ")
    ))
}

fn sim_with_schedule(node: &Map<String, Value>, scheduled: Option<&Value>, timezone: Option<&str>, has_timezone: bool) -> Value {
    let mut node = node.clone();
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
    if kind != "trigger" {
        return Value::Object(node);
    }
    let node_schedule = node.get("schedule").cloned().unwrap_or(Value::Null);
    let mut fields = node.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let trigger_is_manual = fields.get("trigger").and_then(Value::as_str) == Some("manual");
    if scheduled.is_some() && trigger_is_manual {
        fields.insert("trigger".to_string(), Value::String("schedule".to_string()));
    }
    let schedule_value = if let Some(scheduled) = scheduled {
        scheduled.clone()
    } else if !node_schedule.is_null() {
        node_schedule.clone()
    } else if fields.get("trigger").and_then(Value::as_str) == Some("schedule") {
        serde_json::json!({ "kind": "daily", "time": "09:00" })
    } else {
        Value::Null
    };
    let schedule_changed = !schedule_value.is_null() && (scheduled.is_some() || node_schedule.is_null());
    if schedule_changed && timezone.is_some() && !has_timezone {
        fields.insert("timezone".to_string(), Value::String(timezone.unwrap().to_string()));
    }
    node.insert("fields".to_string(), Value::Object(fields));
    if !schedule_value.is_null() {
        node.insert("schedule".to_string(), schedule_value);
    }
    Value::Object(node)
}

fn sim_repository_fields(kind: &str, patch: Option<&Map<String, Value>>, op: i64) -> Result<(String, String), String> {
    let patch_repositories = patch.and_then(|record| record.get("repositories"));
    let present = patch_repositories.is_some_and(|value| !value.is_null());
    if kind != "trigger" || !present {
        return Ok((String::new(), String::new()));
    }
    let repositories = list_field(patch_repositories);
    if let Some(wrong) = repositories.iter().find(|name| !is_github_repository_name(name)) {
        return Err(format!("Op {}: \"{}\" is not a repository name (owner/name).", op, wrong));
    }
    Ok((
        repositories.first().cloned().unwrap_or_default(),
        repositories.join("\n"),
    ))
}

fn sim_check_trigger(trigger: Option<&str>, event: Option<&str>, events: &[String], op: i64) -> Option<String> {
    if events.is_empty() {
        return None;
    }
    match event {
        Some(event) => {
            if events.iter().any(|candidate| candidate == event) {
                None
            } else {
                Some(format!(
                    "Op {}: the {} trigger has event \"{}\", which is unknown. Set event to one of: {}.",
                    op,
                    trigger.unwrap_or(""),
                    event,
                    events.join(", ")
                ))
            }
        }
        None => Some(format!(
            "Op {}: the {} trigger has no event. Set event to one of: {}.",
            op,
            trigger.unwrap_or(""),
            events.join(", ")
        )),
    }
}

fn sim_known_value(spec: &Value, value: Option<&Value>) -> bool {
    let Some(values) = spec.get("values").and_then(Value::as_array) else {
        return true;
    };
    let Some(text) = value.and_then(Value::as_str) else {
        return true;
    };
    if text.is_empty() {
        return true;
    }
    let texts: Vec<String> = values.iter().filter_map(Value::as_str).map(str::to_string).collect();
    if spec.get("list") == Some(&Value::Bool(true)) {
        list_field(value).iter().all(|item| texts.contains(item))
    } else {
        texts.iter().any(|candidate| candidate == text)
    }
}

fn sim_known_error(node: &Map<String, Value>, op: i64, names: &[String], registry: &Map<String, Value>) -> Option<String> {
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("");
    let specs = registry.get(kind)?.as_object()?;
    let fields = node.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    for (name, spec) in specs {
        if !names.iter().any(|candidate| candidate == name) {
            continue;
        }
        if sim_known_value(spec, fields.get(name)) {
            continue;
        }
        let values: Vec<String> = spec
            .get("values")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        return Some(format!(
            "Op {}: {} \"{}\" is unknown. Set {} to one of: {}.",
            op,
            name,
            js_string_value(fields.get(name)),
            name,
            values.join(", ")
        ));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn sim_prepare_node(
    node: &Map<String, Value>,
    op_record: &Map<String, Value>,
    op_index: i64,
    agent_ids: &[String],
    schedule_timezone: Option<&str>,
    step_fields: &[String],
    media_kinds: &[String],
    media_models: &[Value],
    event_changes: &mut std::collections::HashMap<String, i64>,
    value_changes: &mut std::collections::HashMap<String, (i64, Vec<String>)>,
) -> Result<Value, String> {
    let node_id = node.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
    let patch = op_record.get("fields").and_then(Value::as_object).cloned();
    if let Some(message) = sim_check_agent_step_model(&kind, patch.as_ref(), step_fields, op_index) {
        return Err(message);
    }
    let base_fields = node.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut fields = match merge_fields(&base_fields, patch.as_ref()) {
        Value::Object(map) => map,
        _ => base_fields.clone(),
    };
    let (repository, repositories) = sim_repository_fields(&kind, patch.as_ref(), op_index)?;
    fields.insert("repository".to_string(), Value::String(repository));
    fields.insert("repositories".to_string(), Value::String(repositories));
    let agent_id = fields.get("agentId").and_then(Value::as_str);
    if let Some(agent_id) = agent_id {
        if !agent_id.is_empty() && !agent_ids.iter().any(|known| known == agent_id) {
            return Err(format!("Op {}: unknown agent {}.", op_index, agent_id));
        }
    }
    let scheduled: Option<Value> = match op_record.get("schedule") {
        None => None,
        Some(value) => {
            if is_routine_schedule(value) {
                Some(value.clone())
            } else {
                return Err("The schedule is not a valid routine schedule.".to_string());
            }
        }
    };
    if scheduled.is_some() && kind != "trigger" {
        return Err(format!("Op {}: only a trigger has a schedule.", op_index));
    }
    let has_timezone = fields
        .get("timezone")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    let mut next_node = node.clone();
    next_node.insert("fields".to_string(), Value::Object(fields.clone()));
    let next = sim_with_schedule(&next_node, scheduled.as_ref(), schedule_timezone, has_timezone);
    let Some(next_record) = next.as_object() else {
        return Err("invalidRequest".to_string());
    };
    let next_fields = next_record
        .get("fields")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let op_kind = op_record.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    let Some(patch) = patch else {
        if op_kind == "add" {
            if let Some(message) = sim_check_media(&kind, op_index, &next_fields, media_kinds, media_models) {
                return Err(message);
            }
        }
        return Ok(next);
    };
    let before_names: Vec<String> = value_changes
        .get(&node_id)
        .map(|(_, names)| names.clone())
        .unwrap_or_default();
    let patch_keys: Vec<String> = patch.keys().cloned().collect();
    let changes_media = patch.contains_key("media") || patch.contains_key("model");
    if op_kind == "add" || changes_media {
        if let Some(message) = sim_check_media(&kind, op_index, &next_fields, media_kinds, media_models) {
            return Err(message);
        }
    }
    if patch.contains_key("trigger") || patch.contains_key("event") {
        event_changes.insert(node_id.clone(), op_index);
    }
    let mut names: Vec<String> = Vec::new();
    for name in before_names.iter().chain(patch_keys.iter()) {
        if !names.iter().any(|seen| seen == name) {
            names.push(name.clone());
        }
    }
    value_changes.insert(node_id.clone(), (op_index, names));
    Ok(next)
}

fn wl_op_apply_workflow_ops_sim(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let graph = record.get("graph").and_then(Value::as_object).cloned().unwrap_or_default();
    let ops = record.get("ops").and_then(Value::as_array).cloned().unwrap_or_default();
    let tidy = record.get("tidy") == Some(&Value::Bool(true));
    let uuids: Vec<String> = record
        .get("uuids")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let agent_ids: Vec<String> = record
        .get("agentIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let schedule_timezone = record.get("scheduleTimezone").and_then(Value::as_str).map(str::to_string);
    let ports = record.get("ports").and_then(Value::as_object).cloned().unwrap_or_default();
    let annotation_kinds: Vec<String> = record
        .get("annotationKinds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let step_fields: Vec<String> = record
        .get("stepModelFields")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let media_kinds: Vec<String> = record
        .get("mediaKinds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let media_models = record.get("mediaModels").and_then(Value::as_array).cloned().unwrap_or_default();
    let trigger_events = record.get("triggerEvents").and_then(Value::as_object).cloned().unwrap_or_default();
    let registry = record.get("nodeRegistry").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut sim_nodes: Vec<Value> = graph
        .get("nodes")
        .and_then(Value::as_array)
        .map(|nodes| nodes.iter().map(|node| Value::Object(node.as_object().cloned().unwrap_or_default())).collect())
        .unwrap_or_default();
    let mut sim_ids: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut prepared: Vec<Value> = Vec::new();
    let mut event_changes: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut value_changes: std::collections::HashMap<String, (i64, Vec<String>)> = std::collections::HashMap::new();
    let mut uuid_index = 0usize;
    let resolve = |sim_nodes: &[Value], sim_ids: &std::collections::HashMap<String, String>, node_ref: Option<&str>| -> Option<usize> {
        let node_ref = node_ref?;
        let id = sim_ids.get(node_ref).map(String::as_str).unwrap_or(node_ref);
        sim_nodes.iter().position(|node| node.get("id").and_then(Value::as_str) == Some(id))
    };
    for (index, op_value) in ops.iter().enumerate() {
        let n = index as i64 + 1;
        let Some(op_record) = op_value.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let outcome: Result<Option<Value>, String> = (|| {
            let op_kind = op_record.get("op").and_then(Value::as_str).unwrap_or("");
            match op_kind {
                "add" => {
                    let kind = op_record.get("kind").and_then(Value::as_str);
                    let duplicate_ref = op_record
                        .get("ref")
                        .and_then(Value::as_str)
                        .is_some_and(|reference| sim_ids.contains_key(reference));
                    if kind.is_none() || duplicate_ref {
                        return Ok(None);
                    }
                    let kind = kind.unwrap();
                    let uuid = uuids.get(uuid_index).cloned().unwrap_or_default();
                    uuid_index += 1;
                    let id = format!("{kind}-{uuid}");
                    let new_fields = match kind {
                        "trigger" => serde_json::json!({ "trigger": "manual" }),
                        "output" => serde_json::json!({ "target": "notify" }),
                        _ => serde_json::json!({}),
                    };
                    let mut node = Map::new();
                    node.insert("id".to_string(), Value::String(id.clone()));
                    node.insert("kind".to_string(), Value::String(kind.to_string()));
                    node.insert("at".to_string(), serde_json::json!({ "x": 0, "y": 0 }));
                    node.insert("fields".to_string(), new_fields);
                    let next = sim_prepare_node(
                        &node,
                        op_record,
                        n,
                        &agent_ids,
                        schedule_timezone.as_deref(),
                        &step_fields,
                        &media_kinds,
                        &media_models,
                        &mut event_changes,
                        &mut value_changes,
                    )?;
                    sim_nodes.push(next.clone());
                    if let Some(reference) = op_record.get("ref").and_then(Value::as_str) {
                        sim_ids.insert(reference.to_string(), id);
                    }
                    Ok(Some(next))
                }
                "update" => {
                    let Some(position) = resolve(&sim_nodes, &sim_ids, op_record.get("node").and_then(Value::as_str)) else {
                        return Ok(None);
                    };
                    let sim_node = sim_nodes[position].as_object().cloned().unwrap_or_default();
                    let next = sim_prepare_node(
                        &sim_node,
                        op_record,
                        n,
                        &agent_ids,
                        schedule_timezone.as_deref(),
                        &step_fields,
                        &media_kinds,
                        &media_models,
                        &mut event_changes,
                        &mut value_changes,
                    )?;
                    sim_nodes[position] = next.clone();
                    Ok(Some(next))
                }
                "remove" => {
                    if let Some(position) = resolve(&sim_nodes, &sim_ids, op_record.get("node").and_then(Value::as_str)) {
                        sim_nodes.remove(position);
                    }
                    Ok(None)
                }
                _ => Ok(None),
            }
        })();
        match outcome {
            Ok(Some(node)) => prepared.push(serde_json::json!({ "error": Value::Null, "node": node })),
            Ok(None) => prepared.push(serde_json::json!({ "error": Value::Null, "node": Value::Null })),
            Err(message) => prepared.push(serde_json::json!({ "error": message, "node": Value::Null })),
        }
    }
    let mut final_checks: Vec<Value> = Vec::new();
    for node in &sim_nodes {
        let Some(record) = node.as_object() else {
            continue;
        };
        let id = record.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let mut trigger_error = Value::Null;
        if let Some(event_op) = event_changes.get(&id) {
            let fields = record.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
            let trigger_text = fields.get("trigger").and_then(Value::as_str);
            let events: Vec<String> = trigger_text
                .and_then(|trigger| trigger_events.get(trigger))
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
            if kind == "trigger" && trigger_text.is_some() {
                let event = fields.get("event").and_then(Value::as_str);
                if let Some(message) = sim_check_trigger(trigger_text, event, &events, *event_op) {
                    trigger_error = Value::String(message);
                }
            }
        }
        let mut unknown_error = Value::Null;
        if let Some((changed_op, names)) = value_changes.get(&id) {
            if let Some(message) = sim_known_error(record, *changed_op, names, &registry) {
                unknown_error = Value::String(message);
            }
        }
        final_checks.push(serde_json::json!({
            "id": id,
            "triggerError": trigger_error,
            "unknownError": unknown_error,
        }));
    }
    let mut synth = Map::new();
    synth.insert("graph".to_string(), Value::Object(graph));
    synth.insert("ops".to_string(), Value::Array(ops));
    synth.insert("tidy".to_string(), Value::Bool(tidy));
    synth.insert(
        "uuids".to_string(),
        Value::Array(uuids.iter().map(|uuid| Value::String(uuid.clone())).collect()),
    );
    synth.insert("prepared".to_string(), Value::Array(prepared));
    synth.insert("finalChecks".to_string(), Value::Array(final_checks));
    synth.insert("ports".to_string(), Value::Object(ports));
    synth.insert(
        "annotationKinds".to_string(),
        Value::Array(annotation_kinds.iter().map(|kind| Value::String(kind.clone())).collect()),
    );
    wl_op_apply_workflow_ops(&Value::Object(synth))
}

fn wl_op_apply_workflow_ops(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let graph = record.get("graph").and_then(Value::as_object).cloned().unwrap_or_default();
    let ops = record.get("ops").and_then(Value::as_array).cloned().unwrap_or_default();
    let tidy = record.get("tidy") == Some(&Value::Bool(true));
    let uuids: Vec<String> = record
        .get("uuids")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let prepared = record.get("prepared").and_then(Value::as_array).cloned().unwrap_or_default();
    let ports = record.get("ports").and_then(Value::as_object).cloned().unwrap_or_default();
    let annotation_kinds: Vec<String> = record
        .get("annotationKinds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let run = wl_apply_loop(&graph, &ops, tidy, &uuids, &prepared, &ports, &annotation_kinds);
    let (mut nodes, edges, ids, placed, pinned) = match run {
        Ok(parts) => parts,
        Err(message) => return wl_string_result(format!("error:{}", message)),
    };
    let final_checks = record.get("finalChecks").and_then(Value::as_array).cloned().unwrap_or_default();
    for node in &nodes {
        let id = str_field(node, "id");
        if let Some(check) = final_checks
            .iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(id.as_str()))
        {
            if let Some(message) = check.get("triggerError").and_then(Value::as_str) {
                if !message.is_empty() {
                    return wl_string_result(format!("error:{}", message));
                }
            }
            if let Some(message) = check.get("unknownError").and_then(Value::as_str) {
                if !message.is_empty() {
                    return wl_string_result(format!("error:{}", message));
                }
            }
        }
    }
    let original_nodes = graph.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default();
    let empty = original_nodes
        .iter()
        .all(|node| annotation_kinds.iter().any(|kind| kind == &str_field(node, "kind")));
    if tidy || empty {
        let moving: Vec<String> = nodes
            .iter()
            .filter(|node| {
                let id = str_field(node, "id");
                let kind = str_field(node, "kind");
                let fixed = annotation_kinds.iter().any(|known| known == &kind)
                    || node.get("locked") == Some(&Value::Bool(true))
                    || pinned.iter().any(|known| known == &id);
                !fixed
                    && (tidy
                        || placed
                            .iter()
                            .any(|entry| entry.get("id").and_then(Value::as_str) == Some(id.as_str())))
            })
            .map(|node| str_field(node, "id"))
            .collect();
        nodes = layout_nodes(&nodes, &edges, &moving);
    } else {
        nodes = arrange_inserted(&nodes, &edges, &placed, &pinned);
    }
    let mut out_graph = graph.clone();
    out_graph.insert("nodes".to_string(), Value::Array(nodes.clone()));
    out_graph.insert("edges".to_string(), Value::Array(edges.clone()));
    let mut ids_out = Map::new();
    for (name, target) in &ids {
        ids_out.insert(name.clone(), Value::String(target.clone()));
    }
    let mut rendered = Map::new();
    rendered.insert("graph".to_string(), Value::Object(out_graph));
    rendered.insert("ids".to_string(), Value::Object(ids_out));
    wl_string_result(Value::Object(rendered).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "newAnswerProblems" => wl_op_new_answer_problems(&request),
        "applyWorkflowOps" => wl_op_apply_workflow_ops(&request),
        "applyWorkflowOpsSim" => wl_op_apply_workflow_ops_sim(&request),
        "checkAgentStepModel" => wl_op_check_agent_step_model(&request),
        "checkMedia" => wl_op_check_media(&request),
        "layoutNodes" => {
            let nodes = request.get("nodes").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let edges = request.get("edges").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let moving = field_str_array(&request, "moving").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(Value::Array(layout_nodes(nodes, edges, &moving)).to_string())
        }
        "mergeFields" => {
            let fields = request.get("fields").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
            let patch = request.get("patch").filter(|value| !value.is_null());
            let patch_object = match patch {
                Some(value) => Some(value.as_object().ok_or_else(|| "invalidRequest".to_string())?),
                None => None,
            };
            string_result(merge_fields(fields, patch_object).to_string())
        }
        "edgeId" => {
            let from = field_str(&request, "from").ok_or_else(|| "invalidRequest".to_string())?;
            let to = field_str(&request, "to").ok_or_else(|| "invalidRequest".to_string())?;
            let edge_type = field_str(&request, "type").ok_or_else(|| "invalidRequest".to_string())?;
            let branch = field_opt_str(&request, "branch").ok_or_else(|| "invalidRequest".to_string())?;
            let middle = match branch {
                Some(value) if !value.is_empty() => format!(".{value}"),
                _ => String::new(),
            };
            string_result(format!("{from}{middle}>{to}:{edge_type}"))
        }
        "stepLabel" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let field_value = field_opt_str(&request, "fieldValue").ok_or_else(|| "invalidRequest".to_string())?;
            let name_value = field_str(&request, "nameValue").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(step_label(&kind, field_value, &name_value))
        }
        "changesTrigger" => {
            let has_trigger = field_bool(&request, "hasTrigger").ok_or_else(|| "invalidRequest".to_string())?;
            let has_event = field_bool(&request, "hasEvent").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(has_trigger || has_event)
        }
        "withRepositoryList" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let fields = request.get("fields").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let patch_present = request.get("patchRepositories").is_some_and(|value| !value.is_null());
            if kind != "trigger" || !patch_present {
                string_result(serde_json::json!({ "ok": true, "wrong": "", "repositories": [] }).to_string())
            } else {
                let repositories = list_field(request.get("patchRepositories"));
                let wrong = repositories.iter().find(|name| !is_github_repository_name(name)).cloned();
                match wrong {
                    Some(wrong) => string_result(serde_json::json!({ "ok": false, "wrong": wrong, "repositories": [] }).to_string()),
                    None => string_result(serde_json::json!({ "ok": true, "wrong": "", "repositories": repositories }).to_string()),
                }
            }
        }
        "stepName" => {
            let value = field_opt_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(value.map(|text| text.trim().to_string()).unwrap_or_default())
        }
        "readFields" => {
            let runtime_fields = request.get("runtimeFields").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?.clone();
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let name_key = field_str(&request, "nameKey").ok_or_else(|| "invalidRequest".to_string())?;
            let is_github_trigger = field_bool(&request, "isGithubTrigger").ok_or_else(|| "invalidRequest".to_string())?;
            let repositories = field_str_array(&request, "repositories").ok_or_else(|| "invalidRequest".to_string())?;
            let mut fields = runtime_fields;
            if !name.is_empty() {
                fields.insert(name_key.to_string(), Value::String(name.to_string()));
            }
            if is_github_trigger {
                let joined = repositories.join("\n");
                fields.remove("repositories");
                if !joined.is_empty() {
                    fields.insert("repositories".to_string(), Value::String(joined));
                }
            }
            string_result(Value::Object(fields).to_string())
        }
        "compactGraph" => {
            let raw_nodes = request.get("nodes").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?.clone();
            let raw_edges = request.get("edges").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?.clone();
            let layout = field_bool(&request, "layout").ok_or_else(|| "invalidRequest".to_string())?;
            let nodes: Vec<Value> = raw_nodes
                .iter()
                .map(|node| {
                    let mut compact = serde_json::Map::new();
                    compact.insert("id".to_string(), node.get("id").cloned().unwrap_or(Value::Null));
                    compact.insert("kind".to_string(), node.get("kind").cloned().unwrap_or(Value::Null));
                    compact.insert("fields".to_string(), node.get("compactFields").cloned().unwrap_or(Value::Null));
                    if let Some(schedule) = node.get("schedule") {
                        if !schedule.is_null() {
                            compact.insert("schedule".to_string(), schedule.clone());
                        }
                    }
                    if node.get("locked").and_then(Value::as_bool) == Some(true) {
                        compact.insert("locked".to_string(), Value::Bool(true));
                    }
                    if layout {
                        compact.insert("at".to_string(), node.get("at").cloned().unwrap_or(Value::Null));
                        compact.insert("size".to_string(), node.get("cardSize").cloned().unwrap_or(Value::Null));
                    }
                    Value::Object(compact)
                })
                .collect();
            let edges: Vec<Value> = raw_edges
                .iter()
                .map(|edge| {
                    let mut compact = serde_json::Map::new();
                    compact.insert("from".to_string(), edge.get("from").cloned().unwrap_or(Value::Null));
                    compact.insert("to".to_string(), edge.get("to").cloned().unwrap_or(Value::Null));
                    let edge_type = edge.get("type").and_then(Value::as_str).unwrap_or("");
                    if edge_type != "text" {
                        compact.insert("type".to_string(), edge.get("type").cloned().unwrap_or(Value::Null));
                    }
                    if let Some(branch) = edge.get("branch") {
                        if !branch.is_null() {
                            compact.insert("branch".to_string(), branch.clone());
                        }
                    }
                    Value::Object(compact)
                })
                .collect();
            string_result(serde_json::json!({ "nodes": nodes, "edges": edges }).to_string())
        }
        "checkTrigger" => {
            let trigger = field_str(&request, "trigger").ok_or_else(|| "invalidRequest".to_string())?;
            let event = field_opt_str(&request, "event").ok_or_else(|| "invalidRequest".to_string())?;
            let events = field_str_array(&request, "events").ok_or_else(|| "invalidRequest".to_string())?;
            let op = field_number(&request, "opCode").ok_or_else(|| "invalidRequest".to_string())?;
            let result = if events.is_empty() {
                String::new()
            } else if let Some(event) = event {
                if events.iter().any(|candidate| candidate == &event) {
                    String::new()
                } else {
                    format!(
                        "Op {}: the {trigger} trigger has event \"{event}\", which is unknown. Set event to one of: {}.",
                        op as i64,
                        events.join(", ")
                    )
                }
            } else {
                format!(
                    "Op {}: the {trigger} trigger has no event. Set event to one of: {}.",
                    op as i64,
                    events.join(", ")
                )
            };
            string_result(result)
        }
        "checkedSchedule" => {
            let is_valid = field_bool(&request, "isValid").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(
                if is_valid {
                    String::new()
                } else {
                    "The schedule is not a valid routine schedule.".to_string()
                },
            )
        }
        "compactSettings" => {
            let settings = request.get("settings").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?.clone();
            let raw_sources = request.get("sources").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?.clone();
            let mut compact_settings = serde_json::Map::new();
            for (key, value) in &settings {
                let mapped = match value {
                    Value::String(text) => {
                        let units: Vec<u16> = text.encode_utf16().collect();
                        if units.len() > 600 {
                            Value::String(format!("{}\u{2026} (cut)", String::from_utf16_lossy(&units[..600])))
                        } else {
                            value.clone()
                        }
                    }
                    other => other.clone(),
                };
                compact_settings.insert(key.clone(), mapped);
            }
            let mut result = serde_json::Map::new();
            result.insert("settings".to_string(), Value::Object(compact_settings));
            let inputs: Vec<Value> = raw_sources
                .iter()
                .map(|source| {
                    let mut entry = serde_json::Map::new();
                    entry.insert("from".to_string(), source.get("from").cloned().unwrap_or(Value::Null));
                    entry.insert("type".to_string(), source.get("type").cloned().unwrap_or(Value::Null));
                    if let Some(step_id) = source.get("stepId") {
                        if !step_id.is_null() {
                            entry.insert("stepId".to_string(), step_id.clone());
                        }
                    }
                    Value::Object(entry)
                })
                .collect();
            if !inputs.is_empty() {
                result.insert("inputs".to_string(), Value::Array(inputs));
            }
            string_result(Value::Object(result).to_string())
        }
        "cardSize" => {
            let node = request.get("node").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let (width, height) = card_size(&node);
            string_result(serde_json::json!({ "width": width, "height": height }).to_string())
        }
        "crowds" => {
            let node = request.get("node").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let at_raw = request.get("at").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let other = request.get("other").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(crowds(&node, point_xy(&at_raw), &other))
        }
        "freePlace" => {
            let node = request.get("node").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let at_raw = request.get("at").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let others = request.get("others").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let (x, y) = free_place(&node, point_xy(&at_raw), &others);
            string_result(serde_json::json!({ "x": x, "y": y }).to_string())
        }
        "placeNode" => {
            let nodes = request.get("nodes").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let node = request.get("node").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let upstream = request.get("upstream").cloned().unwrap_or(Value::Null);
            let branch = field_opt_str(&request, "branch").ok_or_else(|| "invalidRequest".to_string())?;
            let (x, y) = place_node(&nodes, &node, upstream.as_object().map(|_| &upstream), branch);
            string_result(serde_json::json!({ "x": x, "y": y }).to_string())
        }
        "arrangeInserted" => {
            let start = request.get("start").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let edges = request.get("edges").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let placed = request.get("placed").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let pinned = field_str_array(&request, "pinned").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(Value::Array(arrange_inserted(&start, &edges, &placed, &pinned)).to_string())
        }
        "newEdge" => {
            let from = request.get("from").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let to = request.get("to").cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let edge_type = field_opt_str(&request, "edgeType").ok_or_else(|| "invalidRequest".to_string())?;
            let branch = field_opt_str(&request, "branch").ok_or_else(|| "invalidRequest".to_string())?;
            let op = field_number(&request, "opCode").ok_or_else(|| "invalidRequest".to_string())?;
            let ports_out = field_str_array(&request, "portsOut").ok_or_else(|| "invalidRequest".to_string())?;
            let ports_in = field_str_array(&request, "portsIn").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(new_edge_json(&from, &to, edge_type, branch, op, &ports_out, &ports_in))
        }
        "compactStep" => {
            let step = request.get("step").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let label = request.get("label").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let output_cut = field_opt_str(&request, "outputCut").ok_or_else(|| "invalidRequest".to_string())?;
            let settings = request.get("settings").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            string_result(Value::Object(compact_step(&step, &label, output_cut, &settings)).to_string())
        }
        "compactRun" => {
            let run = request.get("run").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let steps = request.get("steps").and_then(Value::as_array).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            string_result(Value::Object(compact_run(&run, &steps)).to_string())
        }
        "graphProblem" => {
            let is_valid = field_bool(&request, "isValid").ok_or_else(|| "invalidRequest".to_string())?;
            let found = request.get("found").cloned().unwrap_or(Value::Null);
            let problem_text = field_opt_str(&request, "problemText").ok_or_else(|| "invalidRequest".to_string())?;
            let result = graph_problem_text(is_valid, &found, problem_text);
            string_result(result)
        }
        "clampCoordinate" => {
            let value = field_number(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let max = field_number(&request, "max").ok_or_else(|| "invalidRequest".to_string())?;
            number_result(value.max(-max).min(max))
        }
        "withSchedule" => {
            let node = request.get("node").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
            let kind = node.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
            if kind != "trigger" {
                string_result(Value::Object(node).to_string())
            } else {
                let scheduled = request.get("scheduled").cloned().unwrap_or(Value::Null);
                let node_schedule = node.get("schedule").cloned().unwrap_or(Value::Null);
                let fields_in = node.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
                let trigger_is_manual = fields_in.get("trigger").and_then(Value::as_str) == Some("manual");
                let mut trigger_fields = fields_in.clone();
                if !scheduled.is_null() && trigger_is_manual {
                    trigger_fields.insert("trigger".to_string(), Value::String("schedule".to_string()));
                }
                let schedule_value = if !scheduled.is_null() {
                    scheduled.clone()
                } else if !node_schedule.is_null() {
                    node_schedule.clone()
                } else if trigger_fields.get("trigger").and_then(Value::as_str) == Some("schedule") {
                    serde_json::json!({ "kind": "daily", "time": "09:00" })
                } else {
                    Value::Null
                };
                let schedule_changed = !schedule_value.is_null()
                    && (!scheduled.is_null() || node_schedule.is_null());
                let timezone = field_opt_str(&request, "scheduleTimezone").ok_or_else(|| "invalidRequest".to_string())?;
                let has_timezone = field_bool(&request, "hasTimezone").ok_or_else(|| "invalidRequest".to_string())?;
                let mut fields = trigger_fields;
                if schedule_changed && timezone.is_some() && !has_timezone {
                    fields.insert("timezone".to_string(), Value::String(timezone.unwrap().to_string()));
                }
                let mut out = node.clone();
                out.insert("fields".to_string(), Value::Object(fields));
                if !schedule_value.is_null() {
                    out.insert("schedule".to_string(), schedule_value);
                }
                string_result(Value::Object(out).to_string())
            }
        }
        "newNodeFields" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let result = match kind {
                "trigger" => serde_json::json!({ "trigger": "manual" }),
                "output" => serde_json::json!({ "target": "notify" }),
                _ => serde_json::json!({}),
            };
            string_result(result.to_string())
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_layout_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_layout_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
