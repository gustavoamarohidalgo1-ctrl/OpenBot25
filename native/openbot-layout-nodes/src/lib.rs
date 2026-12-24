use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

#[derive(Clone)]
struct NodeInfo {
    id: String,
    kind: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn clamp_coordinate(value: f64, max: f64) -> f64 {
    value.clamp(-max, max)
}

fn card_size(record: &Map<String, Value>) -> (f64, f64) {
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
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
    let width = record.get("size").and_then(|size| size.get("width")).and_then(Value::as_f64).unwrap_or(usual.0);
    let height = record.get("size").and_then(|size| size.get("height")).and_then(Value::as_f64).unwrap_or(usual.1);
    (width, height)
}

fn crowds(node: &NodeInfo, at_x: f64, at_y: f64, other: &NodeInfo, column_gap: f64, row_gap: f64) -> bool {
    at_x < other.x + other.width + column_gap
        && other.x < at_x + node.width + column_gap
        && at_y < other.y + other.height + row_gap
        && other.y < at_y + node.height + row_gap
}

fn free_place(
    node: &NodeInfo,
    at_x: f64,
    at_y: f64,
    others: &[NodeInfo],
    column_gap: f64,
    row_gap: f64,
    max_coordinate: f64,
) -> (f64, f64) {
    let mut y = at_y;
    loop {
        let blocker = others
            .iter()
            .find(|other| crowds(node, at_x, y, other, column_gap, row_gap));
        match blocker {
            Some(block) => {
                y = block.y + block.height + row_gap;
            }
            None => break,
        }
    }
    (
        clamp_coordinate(at_x, max_coordinate),
        clamp_coordinate(y, max_coordinate),
    )
}

fn layout_nodes(input: &Map<String, Value>) -> Result<Value, String> {
    let nodes_value = input
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut nodes: Vec<NodeInfo> = Vec::new();
    for node in nodes_value {
        let Some(record) = node.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let field = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let (width, height) = match (record.get("width"), record.get("height")) {
            (Some(width), Some(height)) => (width.as_f64().unwrap_or(0.0), height.as_f64().unwrap_or(0.0)),
            _ => card_size(record),
        };
        let at_x = record.get("at").and_then(|at| at.get("x")).and_then(Value::as_f64);
        let at_y = record.get("at").and_then(|at| at.get("y")).and_then(Value::as_f64);
        nodes.push(NodeInfo {
            id: field("id"),
            kind: field("kind"),
            x: at_x.unwrap_or_else(|| number("x")),
            y: at_y.unwrap_or_else(|| number("y")),
            width,
            height,
        });
    }
    let edges_value = input
        .get("edges")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut edges: Vec<(String, String, String)> = Vec::new();
    for edge in edges_value {
        let Some(record) = edge.as_object() else {
            return Err("invalidRequest".to_string());
        };
        edges.push((
            record.get("from").and_then(Value::as_str).unwrap_or("").to_string(),
            record.get("to").and_then(Value::as_str).unwrap_or("").to_string(),
            record
                .get("branch")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ));
    }
    let moving: Vec<String> = input
        .get("moving")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let column_gap = input.get("columnGap").and_then(Value::as_f64).unwrap_or(0.0);
    let row_gap = input.get("rowGap").and_then(Value::as_f64).unwrap_or(0.0);
    let max_coordinate = input
        .get("maxCoordinate")
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let is_moving = |id: &str| moving.iter().any(|entry| entry == id);
    let flow: Vec<NodeInfo> = nodes.iter().filter(|node| is_moving(&node.id)).cloned().collect();
    let original_positions: Vec<(f64, f64)> = nodes.iter().map(|node| (node.x, node.y)).collect();
    if flow.is_empty() {
        return Ok(positions_value(&nodes, &original_positions));
    }
    let inner: Vec<(String, String, String)> = edges
        .iter()
        .filter(|(from, to, _)| is_moving(from) && is_moving(to) && from != to)
        .cloned()
        .collect();
    let inputs_of = |id: &str| -> Vec<(String, String, String)> {
        inner
            .iter()
            .filter(|(_, to, _)| to == id)
            .cloned()
            .collect::<Vec<(String, String, String)>>()
    };
    let mut layer: Vec<Option<i64>> = vec![None; nodes.len()];
    let flow_indexes: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| is_moving(&node.id))
        .map(|(index, _)| index)
        .collect();
    let node_index = |id: &str| nodes.iter().position(|node| node.id == id);
    while layer.iter().filter(|entry| entry.is_some()).count() < flow.len() {
        let open: Vec<usize> = flow_indexes
            .iter()
            .copied()
            .filter(|index| layer[*index].is_none())
            .collect();
        let ready: Vec<usize> = open
            .iter()
            .copied()
            .filter(|index| {
                inputs_of(&nodes[*index].id)
                    .iter()
                    .all(|(from, _, _)| match node_index(from) {
                        Some(from_index) => layer[from_index].is_some(),
                        None => false,
                    })
            })
            .collect();
        let batch = if ready.is_empty() {
            open.iter().take(1).copied().collect::<Vec<usize>>()
        } else {
            ready
        };
        for index in batch {
            let mut deepest: i64 = -1;
            for (from, _, _) in inputs_of(&nodes[index].id) {
                if let Some(from_index) = node_index(&from)
                    && let Some(value) = layer[from_index]
                {
                    deepest = deepest.max(value);
                }
            }
            layer[index] = Some(deepest + 1);
        }
    }
    for node in &flow {
        if node.kind == "trigger" || !inputs_of(&node.id).is_empty() {
            continue;
        }
        let next_layers: Vec<i64> = inner
            .iter()
            .filter(|(from, _, _)| from == &node.id)
            .filter_map(|(_, to, _)| node_index(to).and_then(|target| layer[target]))
            .collect();
        if !next_layers.is_empty() {
            let next_min = next_layers.iter().min().copied().unwrap_or(0);
            if let Some(index) = node_index(&node.id) {
                layer[index] = Some((next_min - 1).max(0));
            }
        }
    }
    let columns = layer
        .iter()
        .filter_map(|entry| *entry)
        .max()
        .unwrap_or(0) as usize
        + 1;
    let left = flow.iter().map(|node| node.x).fold(f64::INFINITY, f64::min);
    let top = flow.iter().map(|node| node.y).fold(f64::INFINITY, f64::min);
    let mut xs: Vec<f64> = Vec::new();
    let mut x = left;
    for column in 0..columns {
        xs.push(x);
        let widest = flow
            .iter()
            .zip(flow_indexes.iter())
            .filter(|(_, index)| layer[**index] == Some(column as i64))
            .map(|(node, _)| node.width)
            .fold(0.0f64, f64::max);
        x += widest.max(0.0) + column_gap;
    }
    let order_of = |id: &str| nodes.iter().position(|node| node.id == id).unwrap_or(0);
    let kept: Vec<NodeInfo> = nodes
        .iter()
        .filter(|node| !is_moving(&node.id))
        .cloned()
        .collect();
    let mut done: Vec<(String, f64, f64)> = Vec::new();
    let done_position = |done: &[(String, f64, f64)], id: &str| -> Option<(f64, f64)> {
        done.iter()
            .find(|(entry, _, _)| entry == id)
            .map(|(_, dx, dy)| (*dx, *dy))
    };
    for column in 0..columns {
        let mut ranked: Vec<(usize, f64, i64)> = Vec::new();
        for index in flow_indexes.iter().copied() {
            if layer[index] != Some(column as i64) {
                continue;
            }
            let node = &nodes[index];
            let mut placed: Vec<(f64, i64)> = Vec::new();
            for (from, _, branch) in inputs_of(&node.id) {
                if let Some((fy, _)) = done_position(&done, &from) {
                    placed.push((fy, if branch == "no" { 1 } else { 0 }));
                }
            }
            placed.sort_by(|left_place, right_place| {
                left_place
                    .0
                    .partial_cmp(&right_place.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(left_place.1.cmp(&right_place.1))
            });
            let (y, branch_rank) = placed.first().copied().unwrap_or((top, 0));
            ranked.push((index, y, branch_rank));
        }
        ranked.sort_by(|left_rank, right_rank| {
            left_rank
                .1
                .partial_cmp(&right_rank.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(left_rank.2.cmp(&right_rank.2))
                .then(order_of(&nodes[left_rank.0].id).cmp(&order_of(&nodes[right_rank.0].id)))
        });
        let mut below = f64::NEG_INFINITY;
        for (index, y, _) in ranked {
            let node = &nodes[index];
            let mut others = kept.clone();
            for (done_id, dx, dy) in &done {
                let done_node = nodes
                    .iter()
                    .find(|candidate| &candidate.id == done_id)
                    .cloned()
                    .unwrap_or_else(|| NodeInfo {
                        id: done_id.clone(),
                        kind: String::new(),
                        x: *dx,
                        y: *dy,
                        width: 0.0,
                        height: 0.0,
                    });
                let mut moved = done_node;
                moved.x = *dx;
                moved.y = *dy;
                others.push(moved);
            }
            let at_x = xs.get(column).copied().unwrap_or(left);
            let at_y = y.max(below);
            let (placed_x, placed_y) = free_place(node, at_x, at_y, &others, column_gap, row_gap, max_coordinate);
            done.push((node.id.clone(), placed_x, placed_y));
            below = placed_y + node.height + row_gap;
        }
    }
    let final_positions: Vec<(f64, f64)> = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            done_position(&done, &node.id).unwrap_or(original_positions[index])
        })
        .collect();
    Ok(positions_value(&nodes, &final_positions))
}

fn positions_value(nodes: &[NodeInfo], positions: &[(f64, f64)]) -> Value {
    let mut out: Vec<Value> = Vec::new();
    for (node, (x, y)) in nodes.iter().zip(positions.iter()) {
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(node.id.clone()));
        entry.insert("x".to_string(), Value::from(*x));
        entry.insert("y".to_string(), Value::from(*y));
        out.push(Value::Object(entry));
    }
    Value::Array(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "layoutNodesAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let result = layout_nodes(input)?;
            if input.get("returnNodes") == Some(&Value::Bool(true)) {
                let mut positions: std::collections::HashMap<String, (f64, f64)> = std::collections::HashMap::new();
                if let Some(entries) = result.as_array() {
                    for entry in entries {
                        if let (Some(id), Some(x), Some(y)) = (
                            entry.get("id").and_then(Value::as_str),
                            entry.get("x").and_then(Value::as_f64),
                            entry.get("y").and_then(Value::as_f64),
                        ) {
                            positions.insert(id.to_string(), (x, y));
                        }
                    }
                }
                let merged: Vec<Value> = input
                    .get("nodes")
                    .and_then(Value::as_array)
                    .map(|nodes| {
                        nodes
                            .iter()
                            .map(|node| {
                                let mut merged = node.clone();
                                if let Some(id) = node.get("id").and_then(Value::as_str) {
                                    if let Some((x, y)) = positions.get(id) {
                                        if let Some(record) = merged.as_object_mut() {
                                            record.insert("at".to_string(), serde_json::json!({"x": x, "y": y}));
                                        }
                                    }
                                }
                                merged
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                return value_result(Value::Array(merged));
            }
            value_result(result)
        }
        "clampCoordinateAll" => {
            let value = request
                .get("value")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max = request
                .get("max")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::from(clamp_coordinate(value, max)),
            );
            Ok(Value::Object(result))
        }
        "cardSizeAll" => {
            let width_opt = request.get("widthOpt").and_then(Value::as_f64);
            let height_opt = request.get("heightOpt").and_then(Value::as_f64);
            let usual_width = request
                .get("usualWidth")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let usual_height = request
                .get("usualHeight")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut size = Map::new();
            size.insert(
                "width".to_string(),
                Value::from(width_opt.unwrap_or(usual_width)),
            );
            size.insert(
                "height".to_string(),
                Value::from(height_opt.unwrap_or(usual_height)),
            );
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(size));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_layout_nodes_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_layout_nodes_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
