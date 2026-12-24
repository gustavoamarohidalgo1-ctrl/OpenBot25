use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn wa_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn wa_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(|text| text.to_string())
}

fn wa_edges_by(edges: &[Value], key: &str) -> Vec<(String, Vec<Value>)> {
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for edge in edges {
        let Some(record) = edge.as_object() else {
            continue;
        };
        let group_key = wa_text(record, key);
        match groups.iter_mut().find(|(known, _)| known == &group_key) {
            Some((_, list)) => list.push(edge.clone()),
            None => groups.push((group_key, vec![edge.clone()])),
        }
    }
    groups
}

fn wa_group<'a>(groups: &'a [(String, Vec<Value>)], key: &str) -> &'a [Value] {
    groups
        .iter()
        .find(|(known, _)| known == key)
        .map(|(_, list)| list.as_slice())
        .unwrap_or(&[])
}

#[derive(Clone)]
struct WaStep {
    node_id: String,
    status: String,
    kind: String,
    branch: Option<String>,
    sequence: f64,
    output: Option<String>,
    error_clean: String,
}

fn wa_step_of<'a>(latest: &'a [WaStep], node_id: &str) -> Option<&'a WaStep> {
    latest.iter().find(|step| step.node_id == node_id)
}

fn wa_is_open(step: Option<&WaStep>) -> bool {
    match step {
        None => true,
        Some(found) => found.status == "running" || found.status == "approval",
    }
}

fn wa_edge_active(edge: &Value, source: &WaStep) -> bool {
    if source.status != "done" {
        return false;
    }
    source.kind != "condition"
        || edge.as_object().and_then(|record| wa_opt_text(record, "branch")) == source.branch
}

fn wa_with_error(text: &str, clean: &str) -> String {
    if clean.is_empty() {
        return text.to_string();
    }
    let quoted = if clean.chars().count() > 300 {
        let head: String = clean.chars().take(300).collect();
        format!("{head}\u{2026}")
    } else {
        clean.to_string()
    };
    format!("{text} Error: {quoted}")
}

fn wa_missing_answer(
    source: &WaStep,
    before: &[(String, Vec<Value>)],
    loops: &[String],
    latest: &[WaStep],
    seen: &mut Vec<String>,
) -> Option<String> {
    if source.status == "failed" {
        return Some(wa_with_error("No answer: this step failed.", &source.error_clean));
    }
    if source.status == "stopped" {
        return Some(wa_with_error("No answer: this step was stopped.", &source.error_clean));
    }
    if source.status != "skipped" || seen.contains(&source.node_id) {
        return None;
    }
    seen.push(source.node_id.clone());
    for edge_value in wa_group(before, &source.node_id) {
        let Some(edge) = edge_value.as_object() else {
            continue;
        };
        if loops.contains(&wa_text(edge, "id")) {
            continue;
        }
        let Some(earlier) = wa_step_of(latest, &wa_text(edge, "from")).cloned() else {
            continue;
        };
        if earlier.status == "done" {
            continue;
        }
        if let Some(reason) = wa_missing_answer(&earlier, before, loops, latest, seen) {
            return Some(reason.replacen("No answer: this step", "No answer: a step before this one", 1));
        }
    }
    None
}

fn wa_graph_order(nodes: &[Value], forward: &[Value], scope: &[String]) -> Vec<String> {
    let edges: Vec<Value> = forward
        .iter()
        .filter(|edge| {
            edge.as_object().is_some_and(|record| {
                scope.contains(&wa_text(record, "from")) && scope.contains(&wa_text(record, "to"))
            })
        })
        .cloned()
        .collect();
    let mut remaining: Vec<(String, i64)> = scope.iter().map(|id| (id.clone(), 0i64)).collect();
    for edge in &edges {
        let Some(record) = edge.as_object() else {
            continue;
        };
        let to = wa_text(record, "to");
        if let Some(entry) = remaining.iter_mut().find(|(known, _)| known == &to) {
            entry.1 += 1;
        }
    }
    let next = wa_edges_by(&edges, "from");
    let mut ready: Vec<String> = nodes
        .iter()
        .filter_map(|node| node.as_object())
        .filter(|record| {
            let id = wa_text(record, "id");
            remaining.iter().find(|(known, _)| known == &id).is_some_and(|(_, count)| *count == 0)
        })
        .map(|record| wa_text(record, "id"))
        .collect();
    let mut order: Vec<String> = Vec::new();
    while !ready.is_empty() {
        let id = ready.remove(0);
        order.push(id.clone());
        for edge_value in wa_group(&next, &id) {
            let Some(record) = edge_value.as_object() else {
                continue;
            };
            let to = wa_text(record, "to");
            if let Some(entry) = remaining.iter_mut().find(|(known, _)| known == &to) {
                entry.1 -= 1;
                if entry.1 == 0 {
                    ready.push(to.clone());
                }
            }
        }
    }
    order
}

fn wa_next_actions(request: &Value) -> String {
    let graph = request.get("graph").cloned().unwrap_or(Value::Null);
    let scope: Vec<String> = request
        .get("scope")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let loops: Vec<String> = request
        .get("loops")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let nodes: Vec<Value> = graph.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default();
    let edges: Vec<Value> = graph.get("edges").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut latest: Vec<WaStep> = Vec::new();
    if let Some(items) = request.get("latest").and_then(Value::as_array) {
        for item in items {
            let Some(record) = item.as_object() else {
                continue;
            };
            latest.push(WaStep {
                node_id: wa_text(record, "nodeId"),
                status: wa_text(record, "status"),
                kind: wa_text(record, "kind"),
                branch: wa_opt_text(record, "branch"),
                sequence: record.get("sequence").and_then(Value::as_f64).unwrap_or(0.0),
                output: wa_opt_text(record, "output"),
                error_clean: wa_text(record, "errorClean"),
            });
        }
    }
    let forward: Vec<Value> = edges
        .iter()
        .filter(|edge| {
            edge.as_object()
                .is_some_and(|record| !loops.contains(&wa_text(record, "id")))
        })
        .cloned()
        .collect();
    let before = wa_edges_by(&edges, "to");
    let kinds: Vec<(String, String)> = nodes
        .iter()
        .filter_map(|node| node.as_object())
        .map(|record| (wa_text(record, "id"), wa_text(record, "kind")))
        .collect();
    let kind_of = |node_id: &str| -> Option<String> {
        kinds.iter().find(|(known, _)| known == node_id).map(|(_, kind)| kind.clone())
    };
    let mut due: Vec<String> = Vec::new();
    let mut this_round: Vec<String> = Vec::new();
    let mut actions: Vec<Value> = Vec::new();
    for node_id in wa_graph_order(&nodes, &forward, &scope) {
        let current = wa_step_of(&latest, &node_id).cloned();
        if current.as_ref().is_some_and(|step| step.status == "running" || step.status == "approval") {
            continue;
        }
        let incoming_all = wa_group(&before, &node_id).to_vec();
        let edges_in_scope: Vec<Value> = incoming_all
            .iter()
            .filter(|edge| {
                edge.as_object()
                    .is_some_and(|record| scope.contains(&wa_text(record, "from")))
            })
            .cloned()
            .collect();
        let ahead: Vec<Value> = edges_in_scope
            .iter()
            .filter(|edge| {
                edge.as_object()
                    .is_some_and(|record| !loops.contains(&wa_text(record, "id")))
            })
            .cloned()
            .collect();
        let back: Vec<Value> = edges_in_scope
            .iter()
            .filter(|edge| {
                edge.as_object()
                    .is_some_and(|record| loops.contains(&wa_text(record, "id")))
            })
            .cloned()
            .collect();
        let newer = |edge: &Value| -> bool {
            let Some(record) = edge.as_object() else {
                return false;
            };
            match wa_step_of(&latest, &wa_text(record, "from")) {
                Some(source) => current.as_ref().is_none_or(|step| source.sequence > step.sequence),
                None => false,
            }
        };
        let fresh = |edge: &Value| -> bool {
            let Some(record) = edge.as_object() else {
                return false;
            };
            match wa_step_of(&latest, &wa_text(record, "from")) {
                Some(source) => wa_edge_active(edge, source) && newer(edge),
                None => false,
            }
        };
        let next_pass = back.iter().any(|edge| fresh(edge));
        let input_changes = ahead.iter().any(|edge| {
            newer(edge)
                || edge
                    .as_object()
                    .is_some_and(|record| this_round.contains(&wa_text(record, "from")))
        });
        if current.is_some() && !next_pass && !input_changes {
            continue;
        }
        if !due.contains(&node_id) {
            due.push(node_id.clone());
        }
        if current.is_none() || input_changes {
            if !this_round.contains(&node_id) {
                this_round.push(node_id.clone());
            }
        }
        let waiting_ahead = ahead.iter().any(|edge| {
            edge.as_object().is_some_and(|record| {
                let from = wa_text(record, "from");
                due.contains(&from) || wa_is_open(wa_step_of(&latest, &from))
            })
        });
        if waiting_ahead {
            continue;
        }
        let outside = incoming_all.len() > edges_in_scope.len();
        let answered = edges_in_scope.iter().any(|edge| fresh(edge));
        if !answered && (!ahead.is_empty() || outside) {
            actions.push(serde_json::json!({ "nodeId": node_id, "action": "skip" }));
            continue;
        }
        let node_kind = kind_of(&node_id);
        let join = matches!(node_kind.as_deref(), Some("llm") | Some("agent"))
            && ahead.len() > 1;
        let text_edges: Vec<Value> = edges_in_scope
            .iter()
            .filter(|edge| {
                edge.as_object().is_some_and(|record| {
                    let from_kind = kind_of(&wa_text(record, "from"));
                    from_kind.as_deref() != Some("image") && from_kind.as_deref() != Some("asset")
                })
            })
            .cloned()
            .collect();
        let mut inputs: Vec<String> = Vec::new();
        for edge in &text_edges {
            let Some(record) = edge.as_object() else {
                continue;
            };
            let Some(source) = wa_step_of(&latest, &wa_text(record, "from")).cloned() else {
                continue;
            };
            if wa_edge_active(edge, &source) {
                inputs.push(source.output.clone().unwrap_or_default());
                continue;
            }
            if !join || loops.contains(&wa_text(record, "id")) {
                continue;
            }
            if let Some(reason) = wa_missing_answer(&source, &before, &loops, &latest, &mut Vec::new()) {
                inputs.push(reason);
            }
        }
        actions.push(serde_json::json!({ "nodeId": node_id, "action": "run", "inputs": inputs }));
    }
    Value::Array(actions).to_string()
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

#[derive(Clone)]
struct WkStep {
    id: String,
    node_id: String,
    status: String,
    kind: String,
    branch: Option<String>,
    output: Option<String>,
    error_clean: String,
}

fn wk_steps(request: &Value) -> Vec<WkStep> {
    let mut steps = Vec::new();
    if let Some(Value::Array(items)) = request.get("latest") {
        for item in items {
            let Some(record) = item.as_object() else {
                continue;
            };
            steps.push(WkStep {
                id: wa_text(record, "id"),
                node_id: wa_text(record, "nodeId"),
                status: wa_text(record, "status"),
                kind: wa_text(record, "kind"),
                branch: wa_opt_text(record, "branch"),
                output: wa_opt_text(record, "output"),
                error_clean: wa_opt_text(record, "errorClean").unwrap_or_default(),
            });
        }
    }
    steps
}

fn wk_step_of<'a>(steps: &'a [WkStep], node_id: &str) -> Option<&'a WkStep> {
    steps.iter().find(|step| step.node_id == node_id)
}

fn wk_edge_active(edge: &Value, source: &WkStep) -> bool {
    if source.status != "done" {
        return false;
    }
    source.kind != "condition"
        || edge.as_object().and_then(|record| wa_opt_text(record, "branch")) == source.branch
}

fn wk_with_error(text: &str, clean: &str) -> String {
    if clean.is_empty() {
        return text.to_string();
    }
    let quoted = if clean.chars().count() > 300 {
        let cut: String = clean.chars().take(300).collect();
        format!("{}\u{2026}", cut)
    } else {
        clean.to_string()
    };
    format!("{} Error: {}", text, quoted)
}

fn wk_missing_answer(
    source: &WkStep,
    before: &[(String, Vec<Value>)],
    loops: &[String],
    steps: &[WkStep],
    seen: &mut Vec<String>,
) -> Option<String> {
    if source.status == "failed" {
        return Some(wk_with_error("No answer: this step failed.", &source.error_clean));
    }
    if source.status == "stopped" {
        return Some(wk_with_error("No answer: this step was stopped.", &source.error_clean));
    }
    if source.status != "skipped" || seen.contains(&source.node_id) {
        return None;
    }
    seen.push(source.node_id.clone());
    for edge in wa_group(before, &source.node_id) {
        let Some(record) = edge.as_object() else {
            continue;
        };
        let from = wa_text(record, "from");
        if loops.contains(&wa_text(record, "id")) {
            continue;
        }
        let Some(earlier) = wk_step_of(steps, &from) else {
            continue;
        };
        if earlier.status == "done" {
            continue;
        }
        if let Some(reason) = wk_missing_answer(earlier, before, loops, steps, seen) {
            return Some(reason.replacen("No answer: this step", "No answer: a step before this one", 1));
        }
    }
    None
}

fn wk_is_join(kind: Option<&str>, edges: &[Value], loops: &[String]) -> bool {
    (kind == Some("llm") || kind == Some("agent"))
        && edges
            .iter()
            .filter(|edge| {
                edge.as_object().map_or(true, |record| !loops.contains(&wa_text(record, "id")))
            })
            .count()
            > 1
}

fn wk_edge_inputs(
    join: bool,
    edges: &[Value],
    before: &[(String, Vec<Value>)],
    loops: &[String],
    steps: &[WkStep],
) -> Vec<String> {
    let mut out = Vec::new();
    for edge in edges {
        let Some(record) = edge.as_object() else {
            continue;
        };
        let from = wa_text(record, "from");
        let Some(source) = wk_step_of(steps, &from) else {
            continue;
        };
        if wk_edge_active(edge, source) {
            out.push(source.output.clone().unwrap_or_default());
            continue;
        }
        if !join || loops.contains(&wa_text(record, "id")) {
            continue;
        }
        let mut seen = Vec::new();
        if let Some(reason) = wk_missing_answer(source, before, loops, steps, &mut seen) {
            out.push(reason);
        }
    }
    out
}

fn wk_node_kind<'a>(nodes: &'a [Value], id: &str) -> Option<&'a str> {
    nodes.iter().find_map(|node| {
        let record = node.as_object()?;
        if wa_text(record, "id") == id {
            record.get("kind").and_then(Value::as_str)
        } else {
            None
        }
    })
}

fn wk_text_edges(nodes: &[Value], edges: &[Value]) -> Vec<Value> {
    edges
        .iter()
        .filter(|edge| {
            let Some(record) = edge.as_object() else {
                return false;
            };
            let from = wa_text(record, "from");
            match wk_node_kind(nodes, &from) {
                Some("image") | Some("asset") => false,
                _ => true,
            }
        })
        .cloned()
        .collect()
}

fn wk_graph_parts<'a>(request: &'a Value) -> (Vec<Value>, Vec<Value>) {
    let nodes = request
        .get("graph")
        .and_then(|graph| graph.get("nodes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let edges = request
        .get("graph")
        .and_then(|graph| graph.get("edges"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    (nodes, edges)
}

fn wk_loops(request: &Value) -> Vec<String> {
    match request.get("loops") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    }
}

fn wk_solo_inputs(request: &Value) -> String {
    let (nodes, edges) = wk_graph_parts(request);
    let node_id = field_str(request, "nodeId").unwrap_or("").to_string();
    let loops = wk_loops(request);
    let steps = wk_steps(request);
    let before = wa_edges_by(&edges, "to");
    let node_edges = wa_group(&before, &node_id).to_vec();
    let kind = wk_node_kind(&nodes, &node_id).map(|text| text.to_string());
    let join = wk_is_join(kind.as_deref(), &node_edges, &loops);
    let texts = wk_text_edges(&nodes, &node_edges);
    let inputs = wk_edge_inputs(join, &texts, &before, &loops, &steps);
    Value::Array(inputs.into_iter().map(Value::String).collect()).to_string()
}

fn wk_ended_without_answer(request: &Value) -> String {
    let (_nodes, edges) = wk_graph_parts(request);
    let node_id = field_str(request, "nodeId").unwrap_or("").to_string();
    let loops = wk_loops(request);
    let steps = wk_steps(request);
    let Some(source) = wk_step_of(&steps, &node_id) else {
        return "false".to_string();
    };
    let before = wa_edges_by(&edges, "to");
    let mut seen = Vec::new();
    if wk_missing_answer(source, &before, &loops, &steps, &mut seen).is_some() {
        "true".to_string()
    } else {
        "false".to_string()
    }
}

fn wk_edge_file(nodes: &[Value], node_id: &str, steps: &[WkStep]) -> Vec<(String, String)> {
    let node = nodes.iter().find_map(|entry| {
        let record = entry.as_object()?;
        if wa_text(record, "id") == node_id {
            Some(record.clone())
        } else {
            None
        }
    });
    let Some(node) = node else {
        return Vec::new();
    };
    let kind = wa_text(&node, "kind");
    if kind == "asset" {
        let file_id = node
            .get("fields")
            .and_then(Value::as_object)
            .and_then(|fields| fields.get("fileId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if file_id.is_empty() {
            return Vec::new();
        }
        return vec![(node_id.to_string(), file_id.to_string())];
    }
    if kind != "image" {
        return Vec::new();
    }
    match wk_step_of(steps, node_id) {
        Some(source) if source.status == "done" => match &source.output {
            Some(output) if !output.is_empty() => vec![(node_id.to_string(), output.clone())],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn wk_media_inputs(request: &Value) -> String {
    let (nodes, edges) = wk_graph_parts(request);
    let node_id = field_str(request, "nodeId").unwrap_or("").to_string();
    let steps = wk_steps(request);
    let mut out: Vec<Value> = Vec::new();
    for edge in &edges {
        let Some(record) = edge.as_object() else {
            continue;
        };
        let edge_type = wa_text(record, "type");
        if wa_text(record, "to") != node_id || (edge_type != "image" && edge_type != "file") {
            continue;
        }
        for (from, attachment_id) in wk_edge_file(&nodes, &wa_text(record, "from"), &steps) {
            let mut entry = Map::new();
            entry.insert("from".to_string(), Value::String(from));
            entry.insert("attachmentId".to_string(), Value::String(attachment_id));
            if edge_type == "file" {
                entry.insert("file".to_string(), Value::Bool(true));
            }
            out.push(Value::Object(entry));
        }
    }
    Value::Array(out).to_string()
}

fn wk_agent_file_inputs(request: &Value) -> String {
    let (nodes, edges) = wk_graph_parts(request);
    let node_id = field_str(request, "nodeId").unwrap_or("").to_string();
    let steps = wk_steps(request);
    let mut out: Vec<String> = Vec::new();
    for edge in &edges {
        let Some(record) = edge.as_object() else {
            continue;
        };
        if wa_text(record, "to") != node_id {
            continue;
        }
        for (_from, attachment_id) in wk_edge_file(&nodes, &wa_text(record, "from"), &steps) {
            if !out.contains(&attachment_id) {
                out.push(attachment_id);
            }
        }
    }
    Value::Array(out.into_iter().map(Value::String).collect()).to_string()
}

fn wk_step_record(request: &Value) -> Result<String, String> {
    let (nodes, edges) = wk_graph_parts(request);
    let node = request.get("node").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let steps = wk_steps(request);
    let node_id = wa_text(&node, "id");
    let mut sources: Vec<Value> = Vec::new();
    for edge in &edges {
        let Some(record) = edge.as_object() else {
            continue;
        };
        if wa_text(record, "to") != node_id {
            continue;
        }
        let from = wa_text(record, "from");
        let step_id = match wk_step_of(&steps, &from) {
            Some(source) if wk_edge_active(edge, source) => Some(Value::String(source.id.clone())),
            _ => None,
        };
        let attachment_id = wk_edge_file(&nodes, &from, &steps)
            .into_iter()
            .next()
            .map(|(_from, attachment)| Value::String(attachment));
        if step_id.is_none() && attachment_id.is_none() {
            continue;
        }
        let mut entry = Map::new();
        entry.insert("from".to_string(), Value::String(from));
        entry.insert("type".to_string(), Value::String(wa_text(record, "type")));
        entry.insert("stepId".to_string(), step_id.unwrap_or(Value::Null));
        entry.insert("attachmentId".to_string(), attachment_id.unwrap_or(Value::Null));
        sources.push(Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert(
        "settings".to_string(),
        request.get("settings").cloned().unwrap_or(Value::Null),
    );
    out.insert("sources".to_string(), Value::Array(sources));
    Ok(Value::Object(out).to_string())
}

fn wk_truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Number(number) => number.as_f64().map_or(false, |number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

fn wk_used_media_settings(request: &Value) -> String {
    let kind = field_str(request, "kind").unwrap_or("").to_string();
    let model = request.get("model").and_then(Value::as_object).cloned().unwrap_or_default();
    let specs = request.get("specs").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "model".to_string(),
        model.get("id").cloned().unwrap_or(Value::Null),
    );
    let size = specs.get("size").cloned().unwrap_or(Value::Null);
    if !wk_truthy(&size) {
        out.insert("aspect".to_string(), specs.get("aspect").cloned().unwrap_or(Value::Null));
    }
    if kind == "image" && model.get("transparent") == Some(&Value::Bool(true)) {
        let background = if specs.get("transparent") == Some(&Value::Bool(true)) {
            "transparent"
        } else {
            "solid"
        };
        out.insert("background".to_string(), Value::String(background.to_string()));
    }
    if let Some(resolution) = specs.get("resolution") {
        if wk_truthy(resolution) {
            out.insert("resolution".to_string(), resolution.clone());
        }
    }
    if kind == "video" {
        out.insert("duration".to_string(), specs.get("duration").cloned().unwrap_or(Value::Null));
    }
    Value::Object(out).to_string()
}

fn wk_graph_order(request: &Value) -> String {
    let node_ids: Vec<String> = match request.get("nodeIds") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let scope: Vec<String> = match request.get("scope") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let forward: Vec<Value> = match request.get("forward") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let edges: Vec<Value> = forward
        .iter()
        .filter(|edge| {
            let Some(record) = edge.as_object() else {
                return false;
            };
            scope.contains(&wa_text(record, "from")) && scope.contains(&wa_text(record, "to"))
        })
        .cloned()
        .collect();
    let mut remaining: Vec<(String, i64)> = scope.iter().map(|id| (id.clone(), 0)).collect();
    for edge in &edges {
        let Some(record) = edge.as_object() else {
            continue;
        };
        let to = wa_text(record, "to");
        if let Some((_, count)) = remaining.iter_mut().find(|(id, _)| *id == to) {
            *count += 1;
        }
    }
    let next = wa_edges_by(&edges, "from");
    let mut ready: std::collections::VecDeque<String> = node_ids
        .into_iter()
        .filter(|id| remaining.iter().find(|(known, _)| known == id).map_or(false, |(_, count)| *count == 0))
        .collect();
    let mut order: Vec<String> = Vec::new();
    while let Some(id) = ready.pop_front() {
        order.push(id.clone());
        for edge in wa_group(&next, &id) {
            let Some(record) = edge.as_object() else {
                continue;
            };
            let to = wa_text(record, "to");
            let left = match remaining.iter_mut().find(|(known, _)| known.as_str() == to.as_str()) {
                Some((_, count)) => {
                    *count -= 1;
                    *count
                }
                None => {
                    remaining.push((to.clone(), 0));
                    0
                }
            };
            if left == 0 {
                ready.push_back(to);
            }
        }
    }
    Value::Array(order.into_iter().map(Value::String).collect()).to_string()
}

fn wk_canon(value: Option<&Value>) -> String {
    match value {
        Some(item) => item.to_string(),
        None => "\u{0}absent".to_string(),
    }
}

fn wk_answer_changed(req: &Map<String, Value>) -> bool {
    let basis_kind = req.get("basisKind").and_then(Value::as_str).unwrap_or("");
    let flag = |key: &str| req.get(key) == Some(&Value::Bool(true));
    if basis_kind == "run" {
        if !flag("beforePresent") || !flag("nowPresent") || !flag("kindSame") {
            return true;
        }
        let now_kind = req.get("nowKind").and_then(Value::as_str).unwrap_or("");
        let reads_before = req.get("readsBefore").and_then(Value::as_str).unwrap_or("");
        let reads_now = req.get("readsNow").and_then(Value::as_str).unwrap_or("");
        return now_kind != "trigger" && reads_before != reads_now;
    }
    if flag("settingsNull") {
        return false;
    }
    if !flag("nowPresent") || !flag("kindSame") {
        return true;
    }
    let now_kind = req.get("nowKind").and_then(Value::as_str).unwrap_or("");
    if now_kind == "trigger" {
        return false;
    }
    let settings = req
        .get("step")
        .and_then(Value::as_object)
        .and_then(|step| step.get("settings"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let fields = req.get("nowFields").and_then(Value::as_object).cloned().unwrap_or_default();
    let resolved: Vec<String> = match req.get("resolvedSettings") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let mut names: Vec<String> = Vec::new();
    for key in settings.keys().chain(fields.keys()) {
        if !names.contains(key) {
            names.push(key.clone());
        }
    }
    let field_changed = names.iter().any(|name| {
        !resolved.contains(name)
            && wk_canon(settings.get(name)) != wk_canon(fields.get(name))
    });
    if field_changed {
        return true;
    }
    if basis_kind == "retry" {
        let inputs_basis = req.get("inputsBasis").and_then(Value::as_str).unwrap_or("");
        let inputs_current = req.get("inputsCurrent").and_then(Value::as_str).unwrap_or("");
        return inputs_basis != inputs_current;
    }
    let edges_to = req.get("edgesTo").and_then(Value::as_array).cloned().unwrap_or_default();
    let sources = req.get("sources").and_then(Value::as_array).cloned().unwrap_or_default();
    sources.iter().any(|source| {
        let Some(source_record) = source.as_object() else {
            return false;
        };
        let from = wa_text(source_record, "from");
        let source_type = wa_text(source_record, "type");
        !edges_to.iter().any(|edge| {
            edge.as_object().map_or(false, |edge_record| {
                wa_text(edge_record, "from") == from && wa_text(edge_record, "type") == source_type
            })
        })
    })
}

fn wk_op_answer_changed(request: &Value) -> Result<Value, String> {
    let payload = request.get("payload").and_then(Value::as_object).cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let changed = wk_answer_changed(&payload);
    string_result(if changed { "true".to_string() } else { "false".to_string() })
}

fn wk_reach_ids(origin: &str, next: &[(String, Vec<Value>)]) -> Vec<String> {
    let mut seen: Vec<String> = vec![origin.to_string()];
    let mut pending: Vec<String> = vec![origin.to_string()];
    while let Some(id) = pending.pop() {
        for edge in wa_group(next, &id) {
            let Some(record) = edge.as_object() else {
                continue;
            };
            let to = wa_text(record, "to");
            if seen.contains(&to) {
                continue;
            }
            seen.push(to.clone());
            pending.push(to);
        }
    }
    seen
}

fn wk_op_current_answers(request: &Value) -> Result<Value, String> {
    let loops = wk_loops(request);
    let (_nodes, edges) = wk_graph_parts(request);
    let answered = request.get("answered").and_then(Value::as_array).cloned().unwrap_or_default();
    let forward: Vec<Value> = edges
        .iter()
        .filter(|edge| edge.as_object().map_or(true, |record| !loops.contains(&wa_text(record, "id"))))
        .cloned()
        .collect();
    let next = wa_edges_by(&forward, "from");
    let mut changed: Vec<String> = Vec::new();
    for entry in &answered {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let node_id = wa_text(record, "nodeId");
        let has_basis = record.get("basisKind").map_or(false, |value| !value.is_null());
        let basis_changed = has_basis && wk_answer_changed(record);
        let read_older = record
            .get("sources")
            .and_then(Value::as_array)
            .map_or(false, |sources| {
                sources.iter().any(|source| {
                    let Some(source_record) = source.as_object() else {
                        return false;
                    };
                    let Some(step_id) = source_record.get("stepId").and_then(Value::as_str) else {
                        return false;
                    };
                    let newest_id = source_record.get("newestId").and_then(Value::as_str).unwrap_or("");
                    if newest_id.is_empty() || newest_id == step_id {
                        return false;
                    }
                    if source_record.get("readPresent") != Some(&Value::Bool(true)) {
                        return false;
                    }
                    wk_canon(source_record.get("readOutput")) != wk_canon(source_record.get("newestOutput"))
                        || wk_canon(source_record.get("readBranch")) != wk_canon(source_record.get("newestBranch"))
                })
            });
        if basis_changed || read_older {
            changed.push(node_id);
        }
    }
    let mut stale: Vec<String> = Vec::new();
    for id in &changed {
        for reached in wk_reach_ids(id, &next) {
            if !stale.contains(&reached) {
                stale.push(reached);
            }
        }
    }
    let kept: Vec<Value> = answered
        .iter()
        .filter_map(Value::as_object)
        .map(|record| wa_text(record, "nodeId"))
        .filter(|node_id| !stale.contains(node_id))
        .map(Value::String)
        .collect();
    string_result(Value::Array(kept).to_string())
}

fn wk_op_reach(request: &Value) -> Result<Value, String> {
    let origin = field_str(request, "origin").unwrap_or("").to_string();
    let edges_value: Vec<Value> = match request.get("edges") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let next = wa_edges_by(&edges_value, "from");
    let ids = wk_reach_ids(&origin, &next);
    string_result(Value::Array(ids.into_iter().map(Value::String).collect()).to_string())
}

fn wk_op_edges_by(request: &Value) -> Result<Value, String> {
    let end = field_str(request, "end").unwrap_or("from");
    let edges_value: Vec<Value> = match request.get("edges") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let groups = wa_edges_by(&edges_value, end);
    let mut out = Map::new();
    for (key, list) in groups {
        out.insert(key, Value::Array(list));
    }
    string_result(Value::Object(out).to_string())
}

fn wk_op_text_edges(request: &Value) -> Result<Value, String> {
    let nodes: Vec<Value> = match request.get("nodes") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let edges: Vec<Value> = match request.get("edges") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    string_result(Value::Array(wk_text_edges(&nodes, &edges)).to_string())
}

fn wk_op_edge_file(request: &Value) -> Result<Value, String> {
    let steps = wk_steps(request);
    let node_value = request.get("node").cloned().unwrap_or(Value::Null);
    let nodes = if node_value.is_object() {
        vec![node_value.clone()]
    } else {
        Vec::new()
    };
    let node_id = node_value
        .as_object()
        .map_or_else(String::new, |record| wa_text(record, "id"));
    let files = wk_edge_file(&nodes, &node_id, &steps);
    let entries: Vec<Value> = files
        .into_iter()
        .map(|(from, attachment_id)| {
            let mut entry = Map::new();
            entry.insert("from".to_string(), Value::String(from));
            entry.insert("attachmentId".to_string(), Value::String(attachment_id));
            Value::Object(entry)
        })
        .collect();
    string_result(Value::Array(entries).to_string())
}

fn wk_op_missing_answer(request: &Value) -> Result<Value, String> {
    let loops = wk_loops(request);
    let steps = wk_steps(request);
    let edges: Vec<Value> = match request.get("edges") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let before = wa_edges_by(&edges, "to");
    let source = WkStep {
        id: field_str(request, "sourceId").unwrap_or("").to_string(),
        node_id: field_str(request, "sourceNodeId").unwrap_or("").to_string(),
        status: field_str(request, "sourceStatus").unwrap_or("").to_string(),
        kind: field_str(request, "sourceKind").unwrap_or("").to_string(),
        branch: request.get("sourceBranch").and_then(Value::as_str).map(|text| text.to_string()),
        output: request.get("sourceOutput").and_then(Value::as_str).map(|text| text.to_string()),
        error_clean: field_str(request, "sourceErrorClean").unwrap_or("").to_string(),
    };
    let mut seen = Vec::new();
    match wk_missing_answer(&source, &before, &loops, &steps, &mut seen) {
        Some(text) => string_result(text),
        None => string_result("null".to_string()),
    }
}

fn wk_op_edge_inputs(request: &Value) -> Result<Value, String> {
    let loops = wk_loops(request);
    let steps = wk_steps(request);
    let all_edges: Vec<Value> = match request.get("allEdges") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let edges: Vec<Value> = match request.get("edges") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let before = wa_edges_by(&all_edges, "to");
    let join = request.get("join") == Some(&Value::Bool(true));
    let inputs = wk_edge_inputs(join, &edges, &before, &loops, &steps);
    string_result(Value::Array(inputs.into_iter().map(Value::String).collect()).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "nextActions" => {
            let rendered = wa_next_actions(&request);
            string_result(rendered)
        }

        "answerChanged" => wk_op_answer_changed(&request),
        "currentAnswers" => wk_op_current_answers(&request),
        "reach" => wk_op_reach(&request),
        "edgesBy" => wk_op_edges_by(&request),
        "textEdges" => wk_op_text_edges(&request),
        "edgeFile" => wk_op_edge_file(&request),
        "missingAnswer" => wk_op_missing_answer(&request),
        "edgeInputs" => wk_op_edge_inputs(&request),
        "soloInputs" => string_result(wk_solo_inputs(&request)),
        "endedWithoutAnswer" => string_result(wk_ended_without_answer(&request)),
        "mediaInputs" => string_result(wk_media_inputs(&request)),
        "agentFileInputs" => string_result(wk_agent_file_inputs(&request)),
        "stepRecord" => string_result(wk_step_record(&request)?),
        "usedMediaSettings" => string_result(wk_used_media_settings(&request)),
        "graphOrder" => string_result(wk_graph_order(&request)),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_actions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_actions_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
