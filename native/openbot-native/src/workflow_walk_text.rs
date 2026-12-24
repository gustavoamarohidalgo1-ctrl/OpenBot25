mod answers;

use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;








fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn nullable_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn reach_pairs(origin: &str, pairs: &[(String, String)]) -> Vec<String> {
    let mut seen: Vec<String> = vec![origin.to_string()];
    let mut pending: Vec<String> = vec![origin.to_string()];
    while let Some(id) = pending.pop() {
        for (from, to) in pairs {
            if *from == id && !seen.contains(to) {
                seen.push(to.clone());
                pending.push(to.clone());
            }
        }
    }
    seen
}

fn graph_order(
    nodes_in: &[Value],
    forward: &[(String, String, String)],
    scope: &[String],
) -> Vec<String> {
    let scoped_edges: Vec<&(String, String, String)> = forward
        .iter()
        .filter(|(_, from, to)| scope.contains(from) && scope.contains(to))
        .collect();
    let mut remaining: Vec<(String, i64)> = scope
        .iter()
        .map(|id| {
            let count = scoped_edges.iter().filter(|(_, _, to)| to == id).count() as i64;
            (id.clone(), count)
        })
        .collect();
    let mut ready: Vec<String> = nodes_in
        .iter()
        .filter_map(|node| node.get("id").and_then(Value::as_str).map(str::to_string))
        .filter(|id| {
            remaining
                .iter()
                .find(|(candidate, _)| candidate == id)
                .is_some_and(|(_, count)| *count == 0)
        })
        .collect();
    let mut order: Vec<String> = Vec::new();
    while let Some(id) = ready.first().cloned() {
        ready.remove(0);
        order.push(id.clone());
        for (_, from, to) in &scoped_edges {
            if **from == id
                && let Some(entry) = remaining.iter_mut().find(|(candidate, _)| candidate == to)
            {
                entry.1 -= 1;
                if entry.1 == 0 {
                    ready.push(to.clone());
                }
            }
        }
    }
    order
}

fn wt_same_step(earlier: &Value, step: &Value) -> bool {
    fn js_stringify(value: Option<&Value>) -> String {
        match value {
            None => "undefined".to_string(),
            Some(entry) => entry.to_string(),
        }
    }
    let text_of = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    text_of(earlier, "kind") == text_of(step, "kind")
        && text_of(earlier, "input") == text_of(step, "input")
        && js_stringify(earlier.get("settings")) == js_stringify(step.get("settings"))
        && js_stringify(earlier.get("sources")) == js_stringify(step.get("sources"))
}

fn wt_op_earlier_job_ids(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let step = record.get("step").cloned().unwrap_or(Value::Null);
    let attempts = record.get("attempts").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut ids: Vec<Value> = Vec::new();
    for earlier in &attempts {
        let status = earlier.get("status").and_then(Value::as_str).unwrap_or("");
        if status != "failed" && status != "stopped" {
            break;
        }
        if !wt_same_step(earlier, &step) {
            break;
        }
        ids.push(Value::String(earlier.get("id").and_then(Value::as_str).unwrap_or("").to_string()));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(ids));
    Ok(Value::Object(result))
}

fn wt_op_answer_changed_payload(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let cloned = |key: &str| record.get(key).cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("step".to_string(), cloned("step"));
    out.insert("basisKind".to_string(), Value::String(text_of("basisKind")));
    out.insert("settingsNull".to_string(), Value::Bool(flag("settingsNull")));
    out.insert("nowPresent".to_string(), Value::Bool(flag("nowPresent")));
    out.insert("nowKind".to_string(), Value::String(text_of("nowKind")));
    out.insert("kindSame".to_string(), Value::Bool(flag("kindSame")));
    out.insert("nowFields".to_string(), cloned("nowFields"));
    out.insert("resolvedSettings".to_string(), cloned("resolvedSettings"));
    out.insert("inputsBasis".to_string(), Value::String(text_of("inputsBasis")));
    out.insert("inputsCurrent".to_string(), Value::String(text_of("inputsCurrent")));
    out.insert("readsBefore".to_string(), Value::String(text_of("readsBefore")));
    out.insert("readsNow".to_string(), Value::String(text_of("readsNow")));
    out.insert("beforePresent".to_string(), Value::Bool(flag("beforePresent")));
    out.insert("edgesTo".to_string(), cloned("edgesTo"));
    out.insert("sources".to_string(), cloned("sources"));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn wt_op_answer_changed_payload_build(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let cloned = |key: &str| record.get(key).cloned().unwrap_or(Value::Null);
    let step = cloned("step");
    let step_id = text_of(&step, "nodeId");
    let basis_kind = record.get("basisKind").and_then(Value::as_str).unwrap_or("").to_string();
    let current = cloned("current");
    let basis_graph = cloned("basisGraph");
    let find_node = |graph: &Value, id: &str| -> Option<Value> {
        graph
            .get("nodes")
            .and_then(Value::as_array)
            .and_then(|nodes| nodes.iter().find(|node| text_of(node, "id") == id).cloned())
    };
    let inputs_of = |graph: &Value| -> String {
        let rows: Vec<Value> = graph
            .get("edges")
            .and_then(Value::as_array)
            .map(|edges| {
                edges
                    .iter()
                    .filter(|edge| text_of(edge, "to") == step_id)
                    .map(|edge| {
                        Value::Array(vec![
                            edge.get("from").cloned().unwrap_or(Value::Null),
                            edge.get("type").cloned().unwrap_or(Value::Null),
                            edge.get("branch").cloned().unwrap_or(Value::Null),
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        Value::Array(rows).to_string()
    };
    let now = find_node(&current, &step_id);
    let before = if basis_kind == "run" {
        find_node(&basis_graph, &step_id)
    } else {
        None
    };
    let now_fields = cloned("nowFields");
    let before_fields = cloned("beforeFields");
    let mut inputs_basis = String::new();
    let mut inputs_current = String::new();
    let mut reads_before = String::new();
    let mut reads_now = String::new();
    if basis_kind != "alone" {
        let previous = record
            .get("projectedBasis")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| inputs_of(&basis_graph));
        let current_inputs = record
            .get("projectedCurrent")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| inputs_of(&current));
        if basis_kind == "run" {
            if before.is_some() {
                reads_before = Value::Array(vec![before_fields.clone(), Value::String(previous)]).to_string();
            }
            if !now_fields.is_null() {
                reads_now = Value::Array(vec![now_fields.clone(), Value::String(current_inputs)]).to_string();
            }
        } else {
            inputs_basis = previous;
            inputs_current = current_inputs;
        }
    }
    let edges_to: Vec<Value> = current
        .get("edges")
        .and_then(Value::as_array)
        .map(|edges| {
            edges
                .iter()
                .filter(|edge| text_of(edge, "to") == step_id)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let sources = match step.get("sources") {
        Some(value) if !value.is_null() => value.clone(),
        _ => Value::Array(Vec::new()),
    };
    let mut out = Map::new();
    out.insert("step".to_string(), step.clone());
    out.insert("basisKind".to_string(), Value::String(basis_kind));
    out.insert(
        "settingsNull".to_string(),
        Value::Bool(step.get("settings") == Some(&Value::Null)),
    );
    out.insert("nowPresent".to_string(), Value::Bool(now.is_some()));
    out.insert(
        "nowKind".to_string(),
        Value::String(now.as_ref().map(|node| text_of(node, "kind")).unwrap_or_default()),
    );
    out.insert(
        "kindSame".to_string(),
        Value::Bool(now.is_some() && text_of(now.as_ref().unwrap(), "kind") == text_of(&step, "kind")),
    );
    out.insert("nowFields".to_string(), now_fields);
    out.insert("resolvedSettings".to_string(), cloned("resolvedSettings"));
    out.insert("inputsBasis".to_string(), Value::String(inputs_basis));
    out.insert("inputsCurrent".to_string(), Value::String(inputs_current));
    out.insert("readsBefore".to_string(), Value::String(reads_before));
    out.insert("readsNow".to_string(), Value::String(reads_now));
    out.insert("beforePresent".to_string(), Value::Bool(before.is_some()));
    out.insert("edgesTo".to_string(), Value::Array(edges_to));
    out.insert("sources".to_string(), sources);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Object(out).to_string()));
    Ok(Value::Object(result))
}

fn wt_op_output_error(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let code = match record.get("reason").and_then(Value::as_str) {
        Some("not-running") => "notRunning",
        Some("gone") => "connectionOff",
        Some("refused") => "refused",
        _ => "uncertain",
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "projectAnswers" => answers::project(&request),
        "outputError" => wt_op_output_error(&request),
        "answerChangedPayload" => wt_op_answer_changed_payload(&request),
        "answerChangedPayloadBuild" => wt_op_answer_changed_payload_build(&request),
        "earlierJobIds" => wt_op_earlier_job_ids(&request),
        "feedsWorkingStep" => {
            let nodes = request.get("nodes").and_then(Value::as_array).ok_or_else(invalid)?;
            let edges = request.get("textEdges").and_then(Value::as_array).ok_or_else(invalid)?;
            let origin = field_str(&request, "nodeId").ok_or_else(invalid)?;
            let kind_of = |id: &str| -> Option<String> {
                nodes
                    .iter()
                    .find(|node| node.get("id").and_then(Value::as_str) == Some(id))
                    .and_then(|node| node.get("kind").and_then(Value::as_str).map(str::to_string))
            };
            let mut seen: Vec<String> = vec![origin.to_string()];
            let mut pending: Vec<String> = vec![origin.to_string()];
            let mut found = false;
            while let Some(id) = pending.pop() {
                let mut stop = false;
                for edge in edges {
                    if edge.get("from").and_then(Value::as_str) != Some(id.as_str()) {
                        continue;
                    }
                    let Some(to) = edge.get("to").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(reader) = kind_of(to) else {
                        continue;
                    };
                    if seen.iter().any(|entry| entry == to) {
                        continue;
                    }
                    if reader == "agent" || reader == "llm" || reader == "image" {
                        found = true;
                        stop = true;
                        break;
                    }
                    if reader != "condition" && reader != "approval" {
                        continue;
                    }
                    seen.push(to.to_string());
                    pending.push(to.to_string());
                }
                if stop {
                    break;
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(found));
            Ok(Value::Object(result))
        }
        "inputsOfJson" => {
            let node_id = field_str(&request, "nodeId").ok_or_else(invalid)?;
            let edges = request.get("edges").and_then(Value::as_array).ok_or_else(invalid)?;
            let rows: Vec<Value> = edges
                .iter()
                .filter(|edge| edge.get("to").and_then(Value::as_str) == Some(node_id))
                .map(|edge| {
                    Value::Array(vec![
                        edge.get("from").cloned().unwrap_or(Value::Null),
                        edge.get("type").cloned().unwrap_or(Value::Null),
                        edge.get("branch").cloned().unwrap_or(Value::Null),
                    ])
                })
                .collect();
            string_result(&serde_json::to_string(&Value::Array(rows)).map_err(|_| invalid())?)
        }
        "nodeTimezone" => {
            let value = field_str(&request, "value");
            nullable_result(value.filter(|text| !text.is_empty()).map(str::to_string))
        }
        "runtimeFieldNames" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let names: Vec<Value> = entries
                .iter()
                .filter(|entry| {
                    entry.get("present").and_then(Value::as_bool) == Some(true)
                        && entry.get("emptyString").and_then(Value::as_bool) != Some(true)
                })
                .filter_map(|entry| entry.get("name").cloned())
                .collect();
            let mut result = Map::new();
            result.insert("names".to_string(), Value::Array(names));
            Ok(Value::Object(result))
        }
        "unsupportedNodeKind" => {
            let kind = field_str(&request, "kind").unwrap_or("");
            let value = match kind {
                "asset" => field_bool(&request, "fileIdEmpty"),
                "trigger" => field_bool(&request, "triggerIsMessage"),
                "output" => field_bool(&request, "targetIsFile"),
                _ => false,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(value));
            Ok(Value::Object(result))
        }
        "walkKeyOf" => {
            let reached = request
                .get("reached")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let reached_ids: Vec<&str> = reached.iter().filter_map(Value::as_str).collect();
            let has = |id: &str| reached_ids.contains(&id);
            let nodes_in = request.get("nodes").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut node_rows: Vec<String> = Vec::new();
            for node in nodes_in.iter() {
                let is_step = node.get("isStep").and_then(Value::as_bool).unwrap_or(false);
                let id = node.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
                if is_step && has(id) {
                    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("");
                    let answer = node.get("answerField").and_then(Value::as_str).unwrap_or("");
                    node_rows.push(format!("{id}\u{0}{kind}\u{0}{answer}"));
                }
            }
            node_rows.sort_by_key(|row| row.encode_utf16().collect::<Vec<u16>>());
            let edges_in = request.get("edges").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut edge_rows: Vec<String> = Vec::new();
            for edge in edges_in.iter() {
                let from = edge.get("from").and_then(Value::as_str).ok_or_else(invalid)?;
                let to = edge.get("to").and_then(Value::as_str).ok_or_else(invalid)?;
                if has(from) || has(to) {
                    let edge_type = edge.get("type").and_then(Value::as_str).unwrap_or("");
                    let branch = edge.get("branch").and_then(Value::as_str).unwrap_or("");
                    edge_rows.push(format!("{from}\u{0}{to}\u{0}{edge_type}\u{0}{branch}"));
                }
            }
            edge_rows.sort_by_key(|row| row.encode_utf16().collect::<Vec<u16>>());
            let key = serde_json::to_string(&(node_rows, edge_rows)).map_err(|_| invalid())?;
            string_result(&key)
        }
        "reachSet" => {
            let origin = field_str(&request, "origin").ok_or_else(invalid)?;
            let edges = request.get("edges").and_then(Value::as_array).ok_or_else(invalid)?;
            let pairs: Vec<(String, String)> = edges
                .iter()
                .map(|edge| {
                    Ok((
                        edge.get("from").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                        edge.get("to").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let reached = reach_pairs(origin, &pairs);
            let mut result = Map::new();
            result.insert(
                "ids".to_string(),
                Value::Array(reached.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "runScopeSets" => {
            let nodes_in = request.get("nodes").and_then(Value::as_array).ok_or_else(invalid)?;
            let edges_in = request.get("edges").and_then(Value::as_array).ok_or_else(invalid)?;
            let loop_ids = request
                .get("loopEdgeIds")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let loop_set: Vec<&str> = loop_ids.iter().filter_map(Value::as_str).collect();
            let answered = request.get("answered").and_then(Value::as_array).ok_or_else(invalid)?;
            let answered_ids: Vec<&str> = answered.iter().filter_map(Value::as_str).collect();
            let trigger_node_id = field_str(&request, "triggerNodeId");
            let from_node_id = field_str(&request, "fromNodeId");
            let origin = trigger_node_id.or(from_node_id);
            let step_ids: Vec<String> = nodes_in
                .iter()
                .filter(|node| node.get("isStep").and_then(Value::as_bool) == Some(true))
                .filter_map(|node| node.get("id").and_then(Value::as_str).map(str::to_string))
                .collect();
            let kind_of = |id: &str| -> Option<String> {
                nodes_in
                    .iter()
                    .find(|node| node.get("id").and_then(Value::as_str) == Some(id))
                    .and_then(|node| node.get("kind").and_then(Value::as_str).map(str::to_string))
            };
            let edge_pairs: Vec<(String, String, String)> = edges_in
                .iter()
                .map(|edge| {
                    Ok((
                        edge.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                        edge.get("from").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                        edge.get("to").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let (mut nodes_set, mut reused_set): (Vec<String>, Vec<String>) =
                if origin.is_none() || !step_ids.iter().any(|id| Some(id.as_str()) == origin) {
                    (step_ids.clone(), Vec::new())
                } else {
                    let origin_text = origin.unwrap_or("");
                    let forward: Vec<(String, String)> = edge_pairs
                        .iter()
                        .filter(|(id, _, _)| !loop_set.contains(&id.as_str()))
                        .map(|(_, from, to)| (from.clone(), to.clone()))
                        .collect();
                    let all: Vec<(String, String)> = edge_pairs
                        .iter()
                        .map(|(_, from, to)| (from.clone(), to.clone()))
                        .collect();
                    let ahead = reach_pairs(origin_text, &forward);
                    let after = reach_pairs(origin_text, &all);
                    let mut nodes: Vec<String> = after.clone();
                    let mut reused: Vec<String> = if from_node_id.is_none() {
                        Vec::new()
                    } else {
                        after
                            .iter()
                            .filter(|id| !ahead.contains(*id) && answered_ids.contains(&id.as_str()))
                            .cloned()
                            .collect()
                    };
                    let mut pending: Vec<String> = after
                        .iter()
                        .filter(|id| !reused.contains(*id))
                        .cloned()
                        .collect();
                    while let Some(id) = pending.pop() {
                        for (edge_id, from, to) in &edge_pairs {
                            let _ = edge_id;
                            if to != &id {
                                continue;
                            }
                            let Some(source_kind) = kind_of(from) else { continue };
                            if nodes.contains(from) {
                                continue;
                            }
                            if trigger_node_id.is_some() && source_kind == "trigger" {
                                continue;
                            }
                            nodes.push(from.clone());
                            if from_node_id.is_some() && answered_ids.contains(&from.as_str()) {
                                reused.push(from.clone());
                                continue;
                            }
                            pending.push(from.clone());
                        }
                    }
                    (nodes, reused)
                };
            let forward_pairs: Vec<(String, String, String)> = edge_pairs
                    .iter()
                    .filter(|(id, _, _)| !loop_set.contains(&id.as_str()))
                    .cloned()
                    .collect();
            let reused_ordered = graph_order(nodes_in, &forward_pairs, &reused_set);
            if origin.is_some() && step_ids.iter().any(|id| Some(id.as_str()) == origin) {
                reused_set = reused_ordered;
            }
            let mut result = Map::new();
            result.insert(
                "nodes".to_string(),
                Value::Array(nodes_set.drain(..).map(Value::String).collect()),
            );
            result.insert(
                "reused".to_string(),
                Value::Array(reused_set.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "fieldText" => string_result(field_str(&request, "value").unwrap_or("")),
        "inputText" => {
            let inputs = request.get("inputs").and_then(Value::as_array).ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let parts: Vec<&str> = inputs
                .iter()
                .filter_map(Value::as_str)
                .map(js_trim)
                .filter(|part| !part.is_empty())
                .collect();
            if parts.len() != inputs.len() {
                let valid_trimmed: Vec<&str> = inputs.iter().filter_map(Value::as_str).map(js_trim).collect();
                let _ = valid_trimmed;
            }
            let text = if parts.len() <= 1 {
                parts.first().copied().unwrap_or("").to_string()
            } else {
                parts
                    .iter()
                    .enumerate()
                    .map(|(index, part)| format!("Input {}:\n\n{part}", index + 1))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            if utf16_len(&text) > limit {
                string_result(&slice_utf16(&text, limit)?)
            } else {
                string_result(&text)
            }
        }
        "agentStepText" => {
            let title = field_str(&request, "workflowTitle").ok_or_else(invalid)?;
            let task = field_str(&request, "task").ok_or_else(invalid)?;
            let input = field_str(&request, "input").unwrap_or("");
            let task_trimmed = js_trim(task);
            let task_line = if task_trimmed.is_empty() {
                "Do this step of the workflow with the input below."
            } else {
                task_trimmed
            };
            let text = format!("The workflow \"{title}\" gives you one step.\n\n{task_line}");
            if input.is_empty() {
                string_result(&text)
            } else {
                string_result(&format!("{text}\n\n--- input ---\n{input}"))
            }
        }
        "agentHandoffText" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let files = request.get("files").and_then(Value::as_i64).ok_or_else(invalid)?;
            if files == 0 {
                return string_result(text);
            }
            let note = if files == 1 {
                "The attached file comes from a step before this one. Use it as given: keep what it shows, and do not invent a substitute.".to_string()
            } else {
                format!("The {files} attached files come from the steps before this one. Use them together as given: keep what they show, and do not invent a substitute.")
            };
            match text.find("\n\n--- input ---\n") {
                None => string_result(&format!("{text}\n\n{note}")),
                Some(index) => string_result(&format!(
                    "{}\n\n{}{}",
                    &text[..index],
                    note,
                    &text[index..]
                )),
            }
        }
        "modelStepPrompt" => {
            let system = js_trim(field_str(&request, "system").unwrap_or(""));
            let prompt = js_trim(field_str(&request, "prompt").unwrap_or(""));
            let input = field_str(&request, "input").unwrap_or("");
            let mut parts: Vec<String> = Vec::new();
            if !system.is_empty() {
                parts.push(system.to_string());
            }
            if !prompt.is_empty() {
                parts.push(prompt.to_string());
            }
            if !input.is_empty() {
                parts.push(format!("--- input ---\n{input}"));
            }
            string_result(&parts.join("\n\n"))
        }
        "mediaStepPrompt" => {
            let provider = field_str(&request, "provider").unwrap_or("");
            let kind = field_str(&request, "kind").unwrap_or("");
            let ask = if matches!(provider, "sunra" | "higgsfield" | "openbot") {
                String::new()
            } else if kind == "video" {
                let duration = request.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
                let duration_text = if duration.fract() == 0.0 && duration.is_finite() {
                    format!("{}", duration as i64)
                } else {
                    duration.to_string()
                };
                let resolution = field_str(&request, "resolution").unwrap_or("720p");
                let aspect = field_str(&request, "aspect").unwrap_or("");
                format!("Make one video of {duration_text} seconds at {resolution}, aspect ratio {aspect}.")
            } else {
                let aspect = field_str(&request, "aspect").unwrap_or("");
                let mut ask = format!("Make one image, aspect ratio {aspect}.");
                if field_bool(&request, "transparent") {
                    let extra = if provider == "grok" {
                        field_str(&request, "transparentGrok").unwrap_or("")
                    } else {
                        field_str(&request, "transparentCodex").unwrap_or("")
                    };
                    if !extra.is_empty() {
                        ask.push(' ');
                        ask.push_str(extra);
                    }
                }
                ask
            };
            let description = js_trim(field_str(&request, "description").unwrap_or(""));
            let input = field_str(&request, "input").unwrap_or("");
            let fallback = if ask.is_empty() && description.is_empty() && input.is_empty() {
                format!("Make one {kind} from the input pictures.")
            } else {
                String::new()
            };
            let mut parts: Vec<String> = Vec::new();
            if !ask.is_empty() {
                parts.push(ask);
            }
            if !description.is_empty() {
                parts.push(description.to_string());
            }
            if !input.is_empty() {
                parts.push(format!("--- input ---\n{input}"));
            }
            if !fallback.is_empty() {
                parts.push(fallback);
            }
            string_result(&parts.join("\n\n"))
        }
        "mediaInputText" => {
            let provider = field_str(&request, "provider").unwrap_or("");
            let kind = field_str(&request, "kind").unwrap_or("");
            let voice = field_str(&request, "voice").map(str::to_string);
            let images = request.get("images").and_then(Value::as_array).ok_or_else(invalid)?;
            let paths_for = |role: &str| -> Vec<String> {
                images
                    .iter()
                    .filter(|image| image.get("role").and_then(Value::as_str) == Some(role))
                    .filter_map(|image| image.get("path").and_then(Value::as_str).map(str::to_string))
                    .collect()
            };
            let references = paths_for("reference");
            if provider == "codex" {
                return string_result(if references.is_empty() {
                    ""
                } else {
                    "Use the attached pictures as references for the new image."
                });
            }
            if kind == "image" {
                if references.is_empty() {
                    return string_result("");
                }
                let mut lines = vec!["Edit these pictures into the new image with the image_edit tool:".to_string()];
                for path in &references {
                    lines.push(format!("- {path}"));
                }
                return string_result(&lines.join("\n"));
            }
            if images.is_empty() && voice.is_none() {
                return string_result("");
            }
            let limit = request.get("grokReferenceLimit").and_then(Value::as_u64).unwrap_or(14) as usize;
            let mut lines = vec!["Make the video with the reference_to_video tool and these inputs:".to_string()];
            if let Some(first) = paths_for("first").first() {
                lines.push(format!("- first_frame: {first}"));
            }
            if let Some(last) = paths_for("last").first() {
                lines.push(format!("- last_frame: {last}"));
            }
            if !references.is_empty() {
                lines.push("- images, in this order; refer to each in the prompt with its <IMAGE_n> tag:".to_string());
                for path in references.iter().take(limit) {
                    lines.push(format!("  - {path}"));
                }
            }
            if let Some(voice) = &voice {
                lines.push(format!("- voices: [\"{voice}\"]; the person who speaks is <AUDIO_1> in the prompt."));
            }
            string_result(&lines.join("\n"))
        }
        "conditionPrompt" => {
            let rule = field_str(&request, "rule").unwrap_or("");
            let rule_trimmed = js_trim(rule);
            let rule_line = if rule_trimmed.is_empty() {
                "The input is not empty."
            } else {
                rule_trimmed
            };
            let input = field_str(&request, "input").unwrap_or("");
            let input_line = if input.is_empty() { "(empty)" } else { input };
            string_result(&format!(
                "You judge one condition of a workflow. Read the input, then answer with one English word: yes or no. Answer in English also when the condition or the input uses another language.\n\nCondition: {rule_line}\n\n--- input ---\n{input_line}"
            ))
        }
        "conditionAnswer" => {
            let text = field_str(&request, "text").unwrap_or("");
            let trimmed = js_trim(text);
            let mut word = String::new();
            let mut started = false;
            for ch in trimmed.chars() {
                if ch.is_ascii_alphabetic() {
                    started = true;
                    word.push(ch.to_ascii_lowercase());
                } else if started {
                    break;
                }
            }
            let answer = if word == "yes" || word == "true" {
                Some("yes".to_string())
            } else if word == "no" || word == "false" {
                Some("no".to_string())
            } else {
                None
            };
            nullable_result(answer)
        }
        "mediaVoice" => {
            let kind = field_str(&request, "kind").unwrap_or("");
            let has_voices = field_bool(&request, "hasVoices");
            let voice = field_str(&request, "voice");
            let presets = request.get("presetIds").and_then(Value::as_array).ok_or_else(invalid)?;
            let picked = if kind == "video"
                && has_voices
                && voice.is_some_and(|value| presets.iter().any(|preset| preset.as_str() == Some(value)))
            {
                voice.map(str::to_string)
            } else {
                None
            };
            nullable_result(picked)
        }
        "mediaAccount" => {
            let account = field_str(&request, "account");
            let default_id = field_str(&request, "defaultId").unwrap_or("");
            let picked = account
                .filter(|value| !value.is_empty() && *value != default_id)
                .map(str::to_string);
            nullable_result(picked)
        }
        "withErrorText" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let error_clean = field_str(&request, "errorClean").unwrap_or("");
            if error_clean.is_empty() {
                return string_result(text);
            }
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let chars: Vec<char> = error_clean.chars().collect();
            let quoted = if chars.len() > limit {
                let head: String = chars.iter().take(limit).collect();
                format!("{head}…")
            } else {
                error_clean.to_string()
            };
            string_result(&format!("{text} Error: {quoted}"))
        }
        "mediaImagesRoles" => {
            let kind = field_str(&request, "kind").unwrap_or("");
            let first_frame = field_str(&request, "firstFrame");
            let last_frame = field_str(&request, "lastFrame");
            let inputs = request.get("inputs").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut out: Vec<Value> = Vec::new();
            for input in inputs {
                let attachment_id = input
                    .get("attachmentId")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                if field_bool(input, "file") {
                    if kind == "video" {
                        let mut entry = Map::new();
                        entry.insert("role".to_string(), Value::String("file".to_string()));
                        entry.insert("attachmentId".to_string(), Value::String(attachment_id.to_string()));
                        out.push(Value::Object(entry));
                    }
                    continue;
                }
                let from = field_str(input, "from");
                let mut roles: Vec<&str> = Vec::new();
                if from.is_some() && from == first_frame {
                    roles.push("first");
                }
                if from.is_some() && from == last_frame {
                    roles.push("last");
                }
                if roles.is_empty() {
                    roles.push("reference");
                }
                for role in roles {
                    let mut entry = Map::new();
                    entry.insert("role".to_string(), Value::String(role.to_string()));
                    entry.insert("attachmentId".to_string(), Value::String(attachment_id.to_string()));
                    out.push(Value::Object(entry));
                }
            }
            let mut result = Map::new();
            result.insert("images".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_workflow_walk_text_v1(request: *const c_char) -> *mut c_char {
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
