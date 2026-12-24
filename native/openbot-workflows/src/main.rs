mod startup;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, BufRead, Write};
use std::sync::OnceLock;

#[derive(Deserialize, Clone)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Deserialize, Clone)]
struct Node {
    id: String,
    kind: String,
    #[serde(default)]
    at: Option<Point>,
    #[serde(default)]
    fields: HashMap<String, Value>,
}

#[derive(Deserialize, Clone)]
struct Edge {
    id: String,
    from: String,
    to: String,
    #[serde(rename = "type", default)]
    edge_type: String,
    #[serde(default)]
    branch: Option<String>,
}

#[derive(Deserialize, Clone)]
struct Graph {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
}

#[derive(Deserialize, Clone)]
struct Source {
    from: String,
    #[serde(rename = "type", default)]
    source_type: String,
    #[serde(rename = "stepId", default)]
    step_id: Option<String>,
}

#[derive(Deserialize, Clone)]
struct Step {
    id: String,
    #[serde(rename = "runId", default)]
    run_id: Option<String>,
    #[serde(rename = "nodeId")]
    node_id: String,
    kind: String,
    status: String,
    #[serde(default)]
    output: Option<String>,
    #[serde(default)]
    branch: Option<String>,
    #[serde(rename = "errorClean", default)]
    error_clean: String,
    #[serde(default)]
    sequence: i64,
    #[serde(default)]
    attempt: u64,
    #[serde(default)]
    settings: Option<HashMap<String, Value>>,
    #[serde(default)]
    sources: Option<Vec<Source>>,
}

#[derive(Deserialize)]
struct BasisParam {
    #[serde(rename = "stepId")]
    step_id: String,
    kind: String,
    #[serde(default)]
    graph: Option<Graph>,
}

#[derive(Deserialize)]
struct CurrentAnswersParams {
    graph: Graph,
    answered: Vec<Step>,
    #[serde(default)]
    bases: Vec<BasisParam>,
    #[serde(rename = "olderSteps", default)]
    older_steps: HashMap<String, Option<Step>>,
    #[serde(rename = "fieldNames")]
    field_names: HashMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct RunStart {
    #[serde(rename = "triggerNodeId", default)]
    trigger_node_id: Option<String>,
    #[serde(rename = "fromNodeId", default)]
    from_node_id: Option<String>,
}

#[derive(Deserialize)]
struct NextActionsParams {
    graph: Graph,
    scope: Vec<String>,
    latest: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanRunParams {
    run_id: String,
    graph: Graph,
    start: RunStart,
    status: String,
    latest: Vec<Step>,
}

#[derive(Serialize)]
#[serde(
    tag = "action",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
enum WalkAction {
    Skip { node_id: String },
    Run { node_id: String, inputs: Vec<String> },
}

#[derive(Deserialize)]
struct RunScopeParams {
    graph: Graph,
    start: RunStart,
    answered: Vec<String>,
}

#[derive(Deserialize)]
struct SoloInputsParams {
    graph: Graph,
    #[serde(rename = "nodeId")]
    node_id: String,
    answered: Vec<Step>,
}

fn is_step_kind(kind: &str) -> bool {
    !matches!(kind, "text" | "note" | "shape")
}

fn is_open_step(step: &Step) -> bool {
    matches!(step.status.as_str(), "running" | "approval")
}

fn edge_active(edge: &Edge, source: &Step) -> bool {
    source.status == "done"
        && (source.kind != "condition" || (edge.branch.is_some() && edge.branch == source.branch))
}

fn edges_by(edges: &[Edge], to_end: bool) -> HashMap<String, Vec<Edge>> {
    let mut map: HashMap<String, Vec<Edge>> = HashMap::new();
    for edge in edges {
        let key = if to_end { &edge.to } else { &edge.from };
        map.entry(key.clone()).or_default().push(edge.clone());
    }
    map
}

fn outgoing(edges: &[Edge]) -> HashMap<String, Vec<Edge>> {
    edges_by(edges, false)
}

fn incoming(edges: &[Edge]) -> HashMap<String, Vec<Edge>> {
    edges_by(edges, true)
}

fn reach(origin: &str, next: &HashMap<String, Vec<Edge>>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    let mut pending: Vec<String> = vec![origin.to_string()];
    seen.insert(origin.to_string());
    order.push(origin.to_string());
    while let Some(id) = pending.pop() {
        if let Some(edges) = next.get(&id) {
            for edge in edges {
                if seen.contains(&edge.to) {
                    continue;
                }
                seen.insert(edge.to.clone());
                order.push(edge.to.clone());
                pending.push(edge.to.clone());
            }
        }
    }
    order
}

fn reached_by(origin: &str, edges: &HashMap<String, Vec<Edge>>, to_end: bool) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    let mut pending: Vec<String> = vec![origin.to_string()];
    seen.insert(origin.to_string());
    order.push(origin.to_string());
    while let Some(id) = pending.pop() {
        if let Some(list) = edges.get(&id) {
            for edge in list {
                let next_id = if to_end { &edge.to } else { &edge.from };
                if seen.contains(next_id) {
                    continue;
                }
                seen.insert(next_id.clone());
                order.push(next_id.clone());
                pending.push(next_id.clone());
            }
        }
    }
    order
}

fn walk_order(nodes: &[Node], edges: &[Edge]) -> (HashMap<String, usize>, bool) {
    let next = edges_by(edges, false);
    let entered: HashSet<String> = edges.iter().map(|edge| edge.to.clone()).collect();
    let mut starts: Vec<String> = nodes.iter().filter(|node| !entered.contains(&node.id)).map(|node| node.id.clone()).collect();
    starts.extend(nodes.iter().filter(|node| entered.contains(&node.id)).map(|node| node.id.clone()));
    let mut order: HashMap<String, usize> = HashMap::new();
    let mut open: HashSet<String> = HashSet::new();
    let mut cyclic = false;
    for start in starts {
        if order.contains_key(&start) {
            continue;
        }
        order.insert(start.clone(), order.len());
        open.insert(start.clone());
        let mut stack: Vec<(String, usize)> = vec![(start, 0)];
        while !stack.is_empty() {
            let top_index = stack.len() - 1;
            let (top_id, top_edge_index) = stack[top_index].clone();
            let edge = next.get(&top_id).and_then(|list| list.get(top_edge_index)).cloned();
            match edge {
                None => {
                    stack.pop();
                    open.remove(&top_id);
                }
                Some(edge) => {
                    stack[top_index].1 += 1;
                    if open.contains(&edge.to) {
                        cyclic = true;
                    } else if !order.contains_key(&edge.to) {
                        order.insert(edge.to.clone(), order.len());
                        open.insert(edge.to.clone());
                        stack.push((edge.to.clone(), 0));
                    }
                }
            }
        }
    }
    (order, cyclic)
}

fn top_left(ids: &[String], place: &HashMap<String, Option<Point>>) -> Vec<String> {
    let placed: Vec<String> = ids.iter().filter(|id| matches!(place.get(*id), Some(Some(_)))).cloned().collect();
    if placed.len() < ids.len() {
        return ids.to_vec();
    }
    let coord = |id: &String, pick: fn(&Point) -> f64| place.get(id).and_then(|point| point.as_ref()).map(pick);
    let min_x = placed.iter().filter_map(|id| coord(id, |point| point.x)).fold(f64::INFINITY, f64::min);
    let left: Vec<String> = placed.into_iter().filter(|id| coord(id, |point| point.x) == Some(min_x)).collect();
    let min_y = left.iter().filter_map(|id| coord(id, |point| point.y)).fold(f64::INFINITY, f64::min);
    left.into_iter().filter(|id| coord(id, |point| point.y) == Some(min_y)).collect()
}

fn first_reached(ids: &[String], order: &HashMap<String, usize>) -> String {
    let mut best = ids[0].clone();
    for id in &ids[1..] {
        let candidate = order.get(id).copied().unwrap_or(usize::MAX);
        let current = order.get(&best).copied().unwrap_or(usize::MAX);
        if candidate < current {
            best = id.clone();
        }
    }
    best
}

fn loop_groups(group: &[String], inside: &[Edge]) -> Vec<Vec<String>> {
    let next = edges_by(inside, false);
    let back = edges_by(inside, true);
    let mut placed: HashSet<String> = HashSet::new();
    let mut loops: Vec<Vec<String>> = Vec::new();
    for id in group {
        if placed.contains(id) {
            continue;
        }
        let behind: HashSet<String> = reached_by(id, &back, false).into_iter().collect();
        let forward = reached_by(id, &next, true);
        let loop_set: Vec<String> = forward.into_iter().filter(|each| behind.contains(each)).collect();
        for each in &loop_set {
            placed.insert(each.clone());
        }
        if loop_set.len() > 1 {
            loops.push(loop_set);
        }
    }
    loops
}

fn workflow_loop_edges(nodes: &[Node], edges: &[Edge]) -> HashSet<String> {
    let (order, cyclic) = walk_order(nodes, edges);
    let mut loops: HashSet<String> = edges.iter().filter(|edge| edge.from == edge.to).map(|edge| edge.id.clone()).collect();
    if !cyclic {
        return loops;
    }
    let place: HashMap<String, Option<Point>> = nodes.iter().map(|node| (node.id.clone(), node.at.clone())).collect();
    let into = edges_by(edges, true);
    let mut pending: Vec<Vec<String>> = vec![nodes.iter().map(|node| node.id.clone()).collect()];
    while let Some(group) = pending.pop() {
        let group_set: HashSet<String> = group.iter().cloned().collect();
        let inside: Vec<Edge> = edges.iter().filter(|edge| group_set.contains(&edge.from) && group_set.contains(&edge.to) && !loops.contains(&edge.id)).cloned().collect();
        for loop_set in loop_groups(&group, &inside) {
            let loop_members: HashSet<String> = loop_set.iter().cloned().collect();
            let entries: Vec<String> = loop_set.iter().filter(|id| {
                into.get(*id).is_some_and(|list| list.iter().any(|edge| !loop_members.contains(&edge.from)))
            }).cloned().collect();
            let start = if !entries.is_empty() {
                let top = top_left(&entries, &place);
                first_reached(&top, &order)
            } else {
                first_reached(&loop_set, &order)
            };
            for edge in &inside {
                if edge.to == start && loop_members.contains(&edge.from) {
                    loops.insert(edge.id.clone());
                }
            }
            pending.push(loop_set);
        }
    }
    loops
}

fn graph_order(nodes: &[Node], forward: &[Edge], scope: &HashSet<String>) -> Vec<String> {
    let edges: Vec<&Edge> = forward.iter().filter(|edge| scope.contains(&edge.from) && scope.contains(&edge.to)).collect();
    let mut remaining: HashMap<String, i64> = scope.iter().map(|id| (id.clone(), 0)).collect();
    for edge in &edges {
        *remaining.entry(edge.to.clone()).or_insert(0) += 1;
    }
    let next: HashMap<String, Vec<Edge>> = {
        let owned: Vec<Edge> = edges.into_iter().cloned().collect();
        outgoing(&owned)
    };
    let mut ready: VecDeque<String> = nodes.iter().filter(|node| remaining.get(&node.id) == Some(&0)).map(|node| node.id.clone()).collect();
    let mut order: Vec<String> = Vec::new();
    while let Some(id) = ready.pop_front() {
        order.push(id.clone());
        if let Some(list) = next.get(&id) {
            for edge in list {
                let left = remaining.get(&edge.to).copied().unwrap_or(1) - 1;
                remaining.insert(edge.to.clone(), left);
                if left == 0 {
                    ready.push_back(edge.to.clone());
                }
            }
        }
    }
    order
}

fn run_scope(
    graph: &Graph,
    start: &RunStart,
    answered: &HashSet<String>,
) -> (Vec<String>, Vec<String>) {
    let loops = workflow_loop_edges(&graph.nodes, &graph.edges);
    scope_with_loops(graph, start, answered, &loops)
}

fn scope_with_loops(
    graph: &Graph,
    start: &RunStart,
    answered: &HashSet<String>,
    loops: &HashSet<String>,
) -> (Vec<String>, Vec<String>) {
    let steps: Vec<&Node> = graph
        .nodes
        .iter()
        .filter(|node| is_step_kind(&node.kind))
        .collect();
    let step_map: HashMap<&str, &Node> =
        steps.iter().map(|node| (node.id.as_str(), *node)).collect();
    let origin = start
        .trigger_node_id
        .clone()
        .or_else(|| start.from_node_id.clone());
    let Some(origin_id) = origin else {
        return (
            steps.iter().map(|node| node.id.clone()).collect(),
            Vec::new(),
        );
    };
    if !step_map.contains_key(origin_id.as_str()) {
        return (
            steps.iter().map(|node| node.id.clone()).collect(),
            Vec::new(),
        );
    }
    let forward: Vec<Edge> = graph
        .edges
        .iter()
        .filter(|edge| !loops.contains(&edge.id))
        .cloned()
        .collect();
    let ahead: HashSet<String> = reach(&origin_id, &outgoing(&forward)).into_iter().collect();
    let after = reach(&origin_id, &outgoing(&graph.edges));
    let before = incoming(&graph.edges);
    let mut nodes_set: HashSet<String> = after.iter().cloned().collect();
    let mut nodes_order: Vec<String> = after.clone();
    let mut reused_set: HashSet<String> = HashSet::new();
    if start.from_node_id.is_some() {
        for id in &after {
            if !ahead.contains(id) && answered.contains(id) {
                reused_set.insert(id.clone());
            }
        }
    }
    let mut pending: Vec<String> = after
        .into_iter()
        .filter(|id| !reused_set.contains(id))
        .collect();
    while let Some(id) = pending.pop() {
        if let Some(edges) = before.get(&id) {
            for edge in edges {
                let Some(source) = step_map.get(edge.from.as_str()) else {
                    continue;
                };
                if nodes_set.contains(&source.id) {
                    continue;
                }
                if start.trigger_node_id.is_some() && source.kind == "trigger" {
                    continue;
                }
                nodes_set.insert(source.id.clone());
                nodes_order.push(source.id.clone());
                if start.from_node_id.is_some() && answered.contains(&source.id) {
                    reused_set.insert(source.id.clone());
                    continue;
                }
                pending.push(source.id.clone());
            }
        }
    }
    let reused = graph_order(&graph.nodes, &forward, &reused_set);
    (nodes_order, reused)
}

fn step_map(steps: &[Step]) -> HashMap<String, Step> {
    let mut map: HashMap<String, Step> = HashMap::new();
    for step in steps {
        map.insert(step.node_id.clone(), step.clone());
    }
    map
}

fn is_join(kind: Option<&String>, edges: &[Edge], loops: &HashSet<String>) -> bool {
    matches!(kind.map(|value| value.as_str()), Some("llm") | Some("agent"))
        && edges.iter().filter(|edge| !loops.contains(&edge.id)).count() > 1
}

fn text_edges<'a>(kinds: &HashMap<String, String>, edges: &[&'a Edge]) -> Vec<&'a Edge> {
    edges.iter().filter(|edge| {
        kinds.get(&edge.from).is_none_or(|kind| kind != "image" && kind != "asset")
    }).cloned().collect()
}

const MISSING_ERROR_LIMIT: usize = 300;

fn missing_with_error(text: &str, clean: &str) -> String {
    if clean.is_empty() {
        return text.to_string();
    }
    let characters: Vec<char> = clean.chars().collect();
    let quoted = if characters.len() > MISSING_ERROR_LIMIT {
        let head: String = characters.iter().take(MISSING_ERROR_LIMIT).collect();
        format!("{head}\u{2026}")
    } else {
        clean.to_string()
    };
    format!("{text} Error: {quoted}")
}

fn missing_answer(
    source: &Step,
    before: &HashMap<String, Vec<Edge>>,
    loops: &HashSet<String>,
    latest: &HashMap<String, Step>,
    seen: &mut HashSet<String>,
) -> Option<String> {
    if source.status == "failed" {
        return Some(missing_with_error("No answer: this step failed.", &source.error_clean));
    }
    if source.status == "stopped" {
        return Some(missing_with_error("No answer: this step was stopped.", &source.error_clean));
    }
    if source.status != "skipped" || seen.contains(&source.node_id) {
        return None;
    }
    seen.insert(source.node_id.clone());
    if let Some(edges) = before.get(&source.node_id) {
        for edge in edges {
            if loops.contains(&edge.id) {
                continue;
            }
            let Some(earlier) = latest.get(&edge.from) else { continue };
            if earlier.status == "done" {
                continue;
            }
            if let Some(text) = missing_answer(earlier, before, loops, latest, seen) {
                return Some(text.replacen("No answer: this step", "No answer: a step before this one", 1));
            }
        }
    }
    None
}

fn edge_inputs(
    join: bool,
    edges: &[&Edge],
    before: &HashMap<String, Vec<Edge>>,
    loops: &HashSet<String>,
    latest: &HashMap<String, Step>,
) -> Vec<String> {
    let mut inputs: Vec<String> = Vec::new();
    for edge in edges {
        let Some(source) = latest.get(&edge.from) else { continue };
        if edge_active(edge, source) {
            inputs.push(source.output.clone().unwrap_or_default());
            continue;
        }
        if !join || loops.contains(&edge.id) {
            continue;
        }
        if let Some(text) = missing_answer(source, before, loops, latest, &mut HashSet::new()) {
            inputs.push(text);
        }
    }
    inputs
}

fn next_actions(
    graph: &Graph,
    scope: &HashSet<String>,
    latest: &HashMap<String, Step>,
    loops: &HashSet<String>,
    before: &HashMap<String, Vec<Edge>>,
) -> Vec<WalkAction> {
    let forward: Vec<Edge> = graph
        .edges
        .iter()
        .filter(|edge| !loops.contains(&edge.id))
        .cloned()
        .collect();
    let kinds: HashMap<String, String> = graph
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.kind.clone()))
        .collect();
    let mut due: HashSet<String> = HashSet::new();
    let mut this_round: HashSet<String> = HashSet::new();
    let mut actions = Vec::new();
    for node_id in graph_order(&graph.nodes, &forward, scope) {
        let current = latest.get(&node_id);
        if current.is_some_and(is_open_step) {
            continue;
        }
        let all_edges: Vec<Edge> = before.get(&node_id).cloned().unwrap_or_default();
        let edges: Vec<Edge> = all_edges
            .iter()
            .filter(|edge| scope.contains(&edge.from))
            .cloned()
            .collect();
        let ahead: Vec<&Edge> = edges
            .iter()
            .filter(|edge| !loops.contains(&edge.id))
            .collect();
        let back: Vec<&Edge> = edges
            .iter()
            .filter(|edge| loops.contains(&edge.id))
            .collect();
        let newer = |edge: &Edge| -> bool {
            latest
                .get(&edge.from)
                .is_some_and(|source| current.is_none_or(|now| source.sequence > now.sequence))
        };
        let fresh = |edge: &Edge| -> bool {
            latest
                .get(&edge.from)
                .is_some_and(|source| edge_active(edge, source) && newer(edge))
        };
        let next_pass = back.iter().any(|edge| fresh(edge));
        let input_changes = ahead
            .iter()
            .any(|edge| newer(edge) || this_round.contains(&edge.from));
        if current.is_some() && !next_pass && !input_changes {
            continue;
        }
        due.insert(node_id.clone());
        if current.is_none() || input_changes {
            this_round.insert(node_id.clone());
        }
        if ahead
            .iter()
            .any(|edge| due.contains(&edge.from) || latest.get(&edge.from).is_none_or(is_open_step))
        {
            continue;
        }
        let outside = all_edges.len() > edges.len();
        let answered = edges.iter().any(fresh);
        if !answered && (!ahead.is_empty() || outside) {
            actions.push(WalkAction::Skip { node_id });
            continue;
        }
        let join = is_join(kinds.get(&node_id), &all_edges, loops);
        let text = text_edges(&kinds, &edges.iter().collect::<Vec<_>>());
        let inputs = edge_inputs(join, &text, before, loops, latest);
        actions.push(WalkAction::Run { node_id, inputs });
    }
    actions
}

fn run_status(stopping: bool, steps: &[Step]) -> &'static str {
    let has = |status: &str| steps.iter().any(|step| step.status == status);
    if stopping {
        if steps.iter().any(is_open_step) {
            "stopping"
        } else {
            "stopped"
        }
    } else if has("running") {
        "running"
    } else if has("approval") {
        "approval"
    } else if has("failed") {
        "failed"
    } else if has("stopped") {
        "stopped"
    } else {
        "done"
    }
}

fn plan_run(params: PlanRunParams) -> Value {
    let stopping = params.status == "stopping";
    if !stopping {
        let graph = &params.graph;
        let latest = step_map(&params.latest);
        let answered = params
            .latest
            .iter()
            .filter(|step| step.status == "done")
            .map(|step| step.node_id.clone())
            .collect();
        let loops = workflow_loop_edges(&graph.nodes, &graph.edges);
        let (scope, _) = scope_with_loops(graph, &params.start, &answered, &loops);
        let before = incoming(&graph.edges);
        let actions = next_actions(
            graph,
            &scope.into_iter().collect(),
            &latest,
            &loops,
            &before,
        );
        if !actions.is_empty() {
            let nodes = graph
                .nodes
                .iter()
                .map(|node| (node.id.as_str(), node))
                .collect();
            let mut planned = Vec::with_capacity(actions.len());
            for action in actions {
                let (node_id, inputs) = match action {
                    WalkAction::Skip { node_id } => (node_id, None),
                    WalkAction::Run { node_id, inputs } => (node_id, Some(inputs)),
                };
                let attempt = latest.get(&node_id).map_or(1, |step| step.attempt + 1);
                let request_id = format!("{}:{node_id}:{attempt}", params.run_id);
                planned.push(if let Some(inputs) = inputs {
                    let edges = before.get(&node_id).map(Vec::as_slice).unwrap_or_default();
                    json!({
                        "nodeId": node_id, "requestId": request_id, "status": "running",
                        "inputs": inputs, "sources": sources_for_edges(edges, &nodes, &latest)
                    })
                } else {
                    json!({"nodeId": node_id, "requestId": request_id, "status": "skipped"})
                });
            }
            return json!({"actions": planned});
        }
    }
    let step_kinds: Vec<_> = params
        .latest
        .iter()
        .filter(|step| step.status != "skipped")
        .map(|step| &step.kind)
        .collect();
    json!({"status": run_status(stopping, &params.latest), "stepKinds": step_kinds})
}

fn solo_inputs(graph: &Graph, node_id: &str, answered: &HashMap<String, Step>) -> Vec<String> {
    let kinds: HashMap<String, String> = graph.nodes.iter().map(|node| (node.id.clone(), node.kind.clone())).collect();
    let loops = workflow_loop_edges(&graph.nodes, &graph.edges);
    let before = incoming(&graph.edges);
    let edges: Vec<Edge> = before.get(node_id).cloned().unwrap_or_default();
    let join = is_join(kinds.get(node_id), &edges, &loops);
    let refs: Vec<&Edge> = edges.iter().collect();
    let text = text_edges(&kinds, &refs);
    edge_inputs(join, &text, &before, &loops, answered)
}

type RuntimeFields = HashMap<String, HashMap<String, Value>>;

const RESOLVED_SETTINGS: [&str; 7] = [
    "provider",
    "model",
    "effort",
    "aspect",
    "background",
    "resolution",
    "duration",
];

type InputsOf = Vec<(String, String, Option<String>)>;

fn inputs_of(id: &str, graph: &Graph) -> InputsOf {
    graph.edges.iter().filter(|edge| edge.to == id).map(|edge| (edge.from.clone(), edge.edge_type.clone(), edge.branch.clone())).collect()
}

fn reads_of(
    node: &Node,
    graph: &Graph,
    runtime_fields: &RuntimeFields,
) -> (HashMap<String, Value>, InputsOf) {
    let empty = HashMap::new();
    (runtime_fields.get(&node.id).unwrap_or(&empty).clone(), inputs_of(&node.id, graph))
}

fn node_changed(
    id: &str,
    earlier: &Graph,
    current: &Graph,
    earlier_runtime: &RuntimeFields,
    current_runtime: &RuntimeFields,
) -> bool {
    let before = earlier.nodes.iter().find(|node| node.id == id);
    let now = current.nodes.iter().find(|node| node.id == id);
    let (Some(before_node), Some(now_node)) = (before, now) else { return true };
    if before_node.kind != now_node.kind {
        return true;
    }
    now_node.kind != "trigger" && reads_of(before_node, earlier, earlier_runtime) != reads_of(now_node, current, current_runtime)
}

fn answer_changed(
    step: &Step,
    kind: &str,
    earlier: Option<&Graph>,
    earlier_runtime: &RuntimeFields,
    current: &Graph,
    current_runtime: &RuntimeFields,
) -> bool {
    if kind == "run" {
        let Some(basis_graph) = earlier else { return true };
        return node_changed(&step.node_id, basis_graph, current, earlier_runtime, current_runtime);
    }
    let Some(settings) = &step.settings else { return false };
    let Some(now) = current.nodes.iter().find(|node| node.id == step.node_id) else { return true };
    if now.kind != step.kind {
        return true;
    }
    if now.kind == "trigger" {
        return false;
    }
    let empty = HashMap::new();
    let fields = current_runtime.get(&step.node_id).unwrap_or(&empty);
    let mut names: Vec<&String> = settings.keys().collect();
    for name in fields.keys() {
        if !settings.contains_key(name) {
            names.push(name);
        }
    }
    let field_changed = names.iter().any(|name| {
        !RESOLVED_SETTINGS.contains(&name.as_str()) && settings.get(*name) != fields.get(*name)
    });
    if field_changed {
        return true;
    }
    if kind == "retry" {
        let Some(basis_graph) = earlier else { return true };
        return inputs_of(&step.node_id, basis_graph) != inputs_of(&step.node_id, current);
    }
    let edges_to: Vec<&Edge> = current.edges.iter().filter(|edge| edge.to == step.node_id).collect();
    step.sources.as_ref().is_some_and(|sources| {
        sources.iter().any(|source| !edges_to.iter().any(|edge| edge.from == source.from && edge.edge_type == source.source_type))
    })
}

fn current_answers(params: &CurrentAnswersParams) -> Vec<String> {
    let loops = workflow_loop_edges(&params.graph.nodes, &params.graph.edges);
    let current_runtime = startup::runtime_fields(&params.graph, &params.field_names);
    let bases: HashMap<&str, (String, Option<Graph>, RuntimeFields)> = params
        .bases
        .iter()
        .map(|basis| {
            let fields = basis
                .graph
                .as_ref()
                .map_or_else(RuntimeFields::new, |graph| startup::runtime_fields(graph, &params.field_names));
            (basis.step_id.as_str(), (basis.kind.clone(), basis.graph.clone(), fields))
        })
        .collect();
    kept_answers(&params.graph, &params.answered, &params.older_steps, &loops, |step| {
        bases.get(step.id.as_str()).is_some_and(|(kind, graph, fields)| {
            answer_changed(
                step,
                kind,
                graph.as_ref(),
                fields,
                &params.graph,
                &current_runtime,
            )
        })
    })
}

fn kept_answers(
    graph: &Graph,
    answered: &[Step],
    older_steps: &HashMap<String, Option<Step>>,
    loops: &HashSet<String>,
    changed_basis: impl Fn(&Step) -> bool,
) -> Vec<String> {
    let answered_map: HashMap<_, _> = answered.iter().map(|step| (step.node_id.as_str(), step)).collect();
    let read_older_input = |step: &Step| -> bool {
        let Some(sources) = &step.sources else { return false };
        sources.iter().any(|source| {
            let Some(step_id) = &source.step_id else { return false };
            let Some(newest) = answered_map.get(source.from.as_str()) else { return false };
            if newest.id == *step_id {
                return false;
            }
            let forward = graph.edges.iter().any(|edge| {
                edge.from == source.from && edge.to == step.node_id && !loops.contains(&edge.id)
            });
            if !forward {
                return false;
            }
            match older_steps.get(step_id) {
                Some(Some(read)) => read.output != newest.output || read.branch != newest.branch,
                _ => false,
            }
        })
    };
    let changed: Vec<String> = answered.iter().filter(|step| {
        changed_basis(step) || read_older_input(step)
    }).map(|step| step.node_id.clone()).collect();
    let forward_edges: Vec<Edge> = graph.edges.iter().filter(|edge| !loops.contains(&edge.id)).cloned().collect();
    let next = outgoing(&forward_edges);
    let mut stale: HashSet<String> = HashSet::new();
    for id in &changed {
        for reached in reach(id, &next) {
            stale.insert(reached);
        }
    }
    answered.iter().filter(|step| !stale.contains(&step.node_id)).map(|step| step.node_id.clone()).collect()
}

fn field_text(fields: &HashMap<String, Value>, name: &str) -> String {
    match fields.get(name) {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

fn field_string(fields: &HashMap<String, Value>, name: &str) -> String {
    match fields.get(name) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => other.to_string(),
    }
}

#[derive(Deserialize)]
struct MediaSpecs {
    aspect: String,
    #[serde(default)]
    duration: Value,
    #[serde(default)]
    resolution: Option<String>,
    #[serde(default)]
    transparent: bool,
    #[serde(default)]
    size: Option<Value>,
}

#[derive(Deserialize)]
struct MediaModel {
    id: String,
    #[serde(default)]
    voices: Option<bool>,
    #[serde(default)]
    transparent: Option<bool>,
}

#[derive(Deserialize, Clone)]
struct MediaInputParam {
    from: String,
    #[serde(rename = "attachmentId")]
    attachment_id: String,
    #[serde(default)]
    file: Option<bool>,
}

#[derive(Deserialize)]
struct WalksAlikeParams {
    left: Graph,
    right: Graph,
    #[serde(rename = "fromNodeId")]
    from_node_id: String,
    #[serde(rename = "answerField")]
    answer_field: String,
}

#[derive(Deserialize)]
struct UnsupportedNodeParams {
    node: Node,
}

fn unsupported_node(node: &Node) -> bool {
    if node.kind == "asset" {
        return field_text(&node.fields, "fileId").is_empty();
    }
    if node.kind == "trigger" {
        return node.fields.get("trigger") == Some(&Value::String("message".to_string()));
    }
    if node.kind == "output" {
        return node.fields.get("target") == Some(&Value::String("file".to_string()));
    }
    false
}

fn walk_key(graph: &Graph, reached: &HashSet<String>, answer_field: &str) -> String {
    let mut nodes: Vec<String> = graph.nodes.iter()
        .filter(|node| is_step_kind(&node.kind) && reached.contains(&node.id))
        .map(|node| [node.id.clone(), node.kind.clone(), field_string(&node.fields, answer_field)].join("\u{0}"))
        .collect();
    nodes.sort();
    let mut edges: Vec<String> = graph.edges.iter()
        .filter(|edge| reached.contains(&edge.from) || reached.contains(&edge.to))
        .map(|edge| [edge.from.clone(), edge.to.clone(), edge.edge_type.clone(), edge.branch.clone().unwrap_or_default()].join("\u{0}"))
        .collect();
    edges.sort();
    serde_json::to_string(&(nodes, edges)).unwrap_or_default()
}

fn walks_alike(left: &Graph, right: &Graph, from_node_id: &str, answer_field: &str) -> bool {
    let start = RunStart { trigger_node_id: None, from_node_id: Some(from_node_id.to_string()) };
    let empty: HashSet<String> = HashSet::new();
    let mut reached: HashSet<String> = run_scope(left, &start, &empty).0.into_iter().collect();
    reached.extend(run_scope(right, &start, &empty).0);
    walk_key(left, &reached, answer_field) == walk_key(right, &reached, answer_field)
}

fn edge_file(node: Option<&Node>, latest: &HashMap<String, Step>) -> Vec<(String, String)> {
    let Some(node) = node else { return Vec::new() };
    if node.kind == "asset" {
        let attachment_id = field_text(&node.fields, "fileId");
        return if attachment_id.is_empty() { Vec::new() } else { vec![(node.id.clone(), attachment_id)] };
    }
    if node.kind != "image" {
        return Vec::new();
    }
    match latest.get(&node.id) {
        Some(source) if source.status == "done" => match &source.output {
            Some(output) if !output.is_empty() => vec![(node.id.clone(), output.clone())],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

#[derive(Deserialize)]
struct MediaInputsParams {
    graph: Graph,
    #[serde(rename = "nodeId")]
    node_id: String,
    latest: Vec<Step>,
}

fn media_inputs(graph: &Graph, node_id: &str, latest: &HashMap<String, Step>) -> Vec<Value> {
    let nodes: HashMap<&str, &Node> = graph.nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    let mut out: Vec<Value> = Vec::new();
    for edge in &graph.edges {
        if edge.to != node_id || (edge.edge_type != "image" && edge.edge_type != "file") {
            continue;
        }
        for (from, attachment_id) in edge_file(nodes.get(edge.from.as_str()).copied(), latest) {
            if edge.edge_type == "file" {
                out.push(json!({"from": from, "attachmentId": attachment_id, "file": true}));
            } else {
                out.push(json!({"from": from, "attachmentId": attachment_id}));
            }
        }
    }
    out
}

fn agent_file_inputs(graph: &Graph, node_id: &str, latest: &HashMap<String, Step>) -> Vec<String> {
    let nodes: HashMap<&str, &Node> = graph.nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for edge in &graph.edges {
        if edge.to != node_id {
            continue;
        }
        for (_, attachment_id) in edge_file(nodes.get(edge.from.as_str()).copied(), latest) {
            if seen.insert(attachment_id.clone()) {
                out.push(attachment_id);
            }
        }
    }
    out
}

#[derive(Deserialize)]
struct StepRecordParams {
    graph: Graph,
    node: Node,
    latest: Vec<Step>,
    #[serde(rename = "fieldNames", default)]
    field_names: HashMap<String, Vec<String>>,
}

fn step_record_sources(graph: &Graph, node: &Node, latest: &HashMap<String, Step>) -> Vec<Value> {
    let nodes: HashMap<&str, &Node> = graph
        .nodes
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    sources_for_edges(
        graph.edges.iter().filter(|edge| edge.to == node.id),
        &nodes,
        latest,
    )
}

fn sources_for_edges<'a>(
    edges: impl IntoIterator<Item = &'a Edge>,
    nodes: &HashMap<&str, &Node>,
    latest: &HashMap<String, Step>,
) -> Vec<Value> {
    let mut sources: Vec<Value> = Vec::new();
    for edge in edges {
        let source = latest.get(&edge.from);
        let step_id: Option<String> = match source {
            Some(source_step) if edge_active(edge, source_step) => Some(source_step.id.clone()),
            _ => None,
        };
        let attachment_id = edge_file(nodes.get(edge.from.as_str()).copied(), latest)
            .first()
            .map(|(_, id)| id.clone());
        if step_id.is_none() && attachment_id.is_none() {
            continue;
        }
        sources.push(json!({"from": edge.from, "type": edge.edge_type, "stepId": step_id, "attachmentId": attachment_id}));
    }
    sources
}

#[derive(Deserialize)]
struct UsedMediaSettingsParams {
    kind: String,
    model: MediaModel,
    specs: MediaSpecs,
}

fn used_media_settings(kind: &str, model: &MediaModel, specs: &MediaSpecs) -> Vec<(String, Value)> {
    let mut entries: Vec<(String, Value)> = vec![("model".to_string(), json!(model.id))];
    if specs.size.is_none() {
        entries.push(("aspect".to_string(), json!(specs.aspect)));
    }
    if kind == "image" && model.transparent == Some(true) {
        entries.push(("background".to_string(), json!(if specs.transparent { "transparent" } else { "solid" })));
    }
    if let Some(resolution) = &specs.resolution {
        entries.push(("resolution".to_string(), json!(resolution)));
    }
    if kind == "video" {
        entries.push(("duration".to_string(), specs.duration.clone()));
    }
    entries
}

#[derive(Deserialize)]
struct MediaImagesParams {
    fields: HashMap<String, Value>,
    kind: String,
    inputs: Vec<MediaInputParam>,
}

fn media_images(fields: &HashMap<String, Value>, kind: &str, inputs: &[MediaInputParam]) -> Vec<Value> {
    let frame = |name: &str| -> Option<String> {
        if kind == "video" {
            fields.get(name).and_then(|value| value.as_str()).map(|text| text.to_string())
        } else {
            None
        }
    };
    let first = frame("firstFrame");
    let last = frame("lastFrame");
    let mut out: Vec<Value> = Vec::new();
    for input in inputs {
        if input.file == Some(true) {
            if kind == "video" {
                out.push(json!({"role": "file", "attachmentId": input.attachment_id}));
            }
            continue;
        }
        let mut roles: Vec<&str> = Vec::new();
        if first.as_deref() == Some(input.from.as_str()) {
            roles.push("first");
        }
        if last.as_deref() == Some(input.from.as_str()) {
            roles.push("last");
        }
        if roles.is_empty() {
            roles.push("reference");
        }
        for role in roles {
            out.push(json!({"role": role, "attachmentId": input.attachment_id}));
        }
    }
    out
}

#[derive(Deserialize)]
struct MediaVoiceParams {
    fields: HashMap<String, Value>,
    kind: String,
    model: MediaModel,
    #[serde(rename = "voiceIds", default)]
    voice_ids: Vec<String>,
}

fn media_voice(fields: &HashMap<String, Value>, kind: &str, model: &MediaModel, voice_ids: &[String]) -> Option<String> {
    if kind != "video" || model.voices != Some(true) {
        return None;
    }
    let voice = fields.get("voice").and_then(|value| value.as_str())?;
    if voice_ids.iter().any(|id| id == voice) { Some(voice.to_string()) } else { None }
}

#[derive(Deserialize)]
struct MediaAccountParams {
    fields: HashMap<String, Value>,
    #[serde(rename = "defaultAccountId")]
    default_account_id: String,
}

fn media_account(fields: &HashMap<String, Value>, default_account_id: &str) -> Option<String> {
    match fields.get("account").and_then(|value| value.as_str()) {
        Some(account) if !account.is_empty() && account != default_account_id => Some(account.to_string()),
        _ => None,
    }
}

#[derive(Deserialize)]
struct EndedWithoutAnswerParams {
    graph: Graph,
    #[serde(rename = "nodeId")]
    node_id: String,
    latest: Vec<Step>,
}

#[derive(Deserialize)]
struct EndedWithoutAnswersParams {
    graph: Graph,
    latest: Vec<Step>,
}

fn ended_without_answers(graph: &Graph, steps: &[Step]) -> Vec<String> {
    let mut ended = HashSet::new();
    let mut skipped = HashSet::new();
    let mut pending = VecDeque::new();
    for step in steps {
        match step.status.as_str() {
            "failed" | "stopped" => {
                ended.insert(step.node_id.as_str());
                pending.push_back(step.node_id.as_str());
            }
            "skipped" => {
                skipped.insert(step.node_id.as_str());
            }
            _ => {}
        }
    }
    if !pending.is_empty() && !skipped.is_empty() {
        let loops = workflow_loop_edges(&graph.nodes, &graph.edges);
        let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
        for edge in &graph.edges {
            if skipped.contains(edge.to.as_str()) && !loops.contains(&edge.id) {
                next.entry(&edge.from).or_default().push(&edge.to);
            }
        }
        while let Some(id) = pending.pop_front() {
            if let Some(targets) = next.get(id) {
                for &target in targets {
                    if ended.insert(target) {
                        pending.push_back(target);
                    }
                }
            }
        }
    }
    graph
        .nodes
        .iter()
        .filter(|node| ended.contains(node.id.as_str()))
        .map(|node| node.id.clone())
        .collect()
}

fn ended_without_answer(graph: &Graph, node_id: &str, latest: &HashMap<String, Step>) -> bool {
    let Some(source) = latest.get(node_id) else { return false };
    let before = incoming(&graph.edges);
    let loops = workflow_loop_edges(&graph.nodes, &graph.edges);
    let mut seen: HashSet<String> = HashSet::new();
    missing_answer(source, &before, &loops, latest, &mut seen).is_some()
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

#[derive(Deserialize)]
struct InputTextParams {
    inputs: Vec<String>,
    limit: usize,
}

fn input_text(inputs: &[String], limit: usize) -> String {
    let parts: Vec<&str> = inputs.iter().map(|input| js_trim(input)).filter(|part| !part.is_empty()).collect();
    let text = if parts.len() <= 1 {
        parts.first().copied().unwrap_or_default().to_string()
    } else {
        parts.iter().enumerate().map(|(index, part)| format!("Input {}:\n\n{}", index + 1, part)).collect::<Vec<_>>().join("\n\n")
    };
    if text.chars().count() > limit {
        text.chars().take(limit).collect()
    } else {
        text
    }
}

const AGENT_INPUT_BLOCK: &str = "\n\n--- input ---\n";

#[derive(Deserialize)]
struct AgentStepTextParams {
    #[serde(rename = "workflowTitle")]
    workflow_title: String,
    task: String,
    input: String,
}

fn agent_step_text(title: &str, task: &str, input: &str) -> String {
    let trimmed = js_trim(task);
    let task_text = if trimmed.is_empty() { "Do this step of the workflow with the input below." } else { trimmed };
    let text = format!("The workflow \"{title}\" gives you one step.\n\n{task_text}");
    if input.is_empty() { text } else { format!("{text}{AGENT_INPUT_BLOCK}{input}") }
}

#[derive(Deserialize)]
struct AgentHandoffTextParams {
    text: String,
    files: usize,
}

fn agent_handoff_text(text: &str, files: usize) -> String {
    if files == 0 {
        return text.to_string();
    }
    let note = if files == 1 {
        "The attached file comes from a step before this one. Use it as given: keep what it shows, and do not invent a substitute.".to_string()
    } else {
        format!("The {files} attached files come from the steps before this one. Use them together as given: keep what they show, and do not invent a substitute.")
    };
    match text.find(AGENT_INPUT_BLOCK) {
        None => format!("{text}\n\n{note}"),
        Some(index) => format!("{}\n\n{}{}", &text[..index], note, &text[index..]),
    }
}

#[derive(Deserialize)]
struct ModelStepPromptParams {
    system: String,
    prompt: String,
    input: String,
}

fn model_step_prompt(system: &str, prompt: &str, input: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for part in [js_trim(system), js_trim(prompt)] {
        if !part.is_empty() {
            parts.push(part.to_string());
        }
    }
    if !input.is_empty() {
        parts.push(format!("--- input ---\n{input}"));
    }
    parts.join("\n\n")
}

const TRANSPARENT_ASK_CODEX: &str =
    "Give it a transparent background: a cut-out PNG with clear pixels around the subject.";
const TRANSPARENT_ASK_GROK: &str = "Put the subject on one flat, solid background colour, with no shadow, floor, gradient or texture, and keep a margin around the subject. Use pure green #00FF00, or pure magenta #FF00FF when the subject is green. Do not use that colour in the subject.";

#[derive(Deserialize)]
struct MediaStepPromptParams {
    fields: HashMap<String, Value>,
    kind: String,
    input: String,
    specs: MediaSpecs,
    provider: String,
}

fn js_number_text(value: &Value) -> String {
    match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => value.to_string(),
    }
}

fn media_step_prompt(fields: &HashMap<String, Value>, kind: &str, input: &str, specs: &MediaSpecs, provider: &str) -> String {
    let ask: String = if matches!(provider, "sunra" | "higgsfield" | "openbot") {
        String::new()
    } else if kind == "video" {
        format!("Make one video of {} seconds at {}, aspect ratio {}.", js_number_text(&specs.duration), specs.resolution.as_deref().unwrap_or("720p"), specs.aspect)
    } else {
        let transparent_ask = if specs.transparent {
            match provider {
                "codex" => TRANSPARENT_ASK_CODEX,
                "grok" => TRANSPARENT_ASK_GROK,
                _ => "",
            }
        } else {
            ""
        };
        [format!("Make one image, aspect ratio {}.", specs.aspect), transparent_ask.to_string()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
    };
    let description = fields.get("prompt").and_then(|value| value.as_str()).map(js_trim).unwrap_or_default();
    let fallback = if ask.is_empty() && description.is_empty() && input.is_empty() {
        format!("Make one {kind} from the input pictures.")
    } else {
        String::new()
    };
    let mut parts: Vec<String> = Vec::new();
    for part in [ask, description.to_string()] {
        if !part.is_empty() {
            parts.push(part);
        }
    }
    if !input.is_empty() {
        parts.push(format!("--- input ---\n{input}"));
    }
    if !fallback.is_empty() {
        parts.push(fallback);
    }
    parts.join("\n\n")
}

#[derive(Deserialize)]
struct ConditionPromptParams {
    rule: String,
    input: String,
}

fn condition_prompt(rule: &str, input: &str) -> String {
    let trimmed = js_trim(rule);
    let condition = if trimmed.is_empty() { "The input is not empty." } else { trimmed };
    format!(
        "You judge one condition of a workflow. Read the input, then answer with one English word: yes or no. Answer in English also when the condition or the input uses another language.\n\nCondition: {condition}\n\n--- input ---\n{}",
        if input.is_empty() { "(empty)" } else { input }
    )
}

fn condition_answer_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)^[^a-z]*([a-z]+)").expect("condition answer pattern"))
}

#[derive(Deserialize)]
struct ConditionAnswerParams {
    text: String,
}

fn condition_answer(text: &str) -> Option<String> {
    let word = condition_answer_re().captures(js_trim(text))?.get(1)?.as_str().to_lowercase();
    match word.as_str() {
        "yes" | "true" => Some("yes".to_string()),
        "no" | "false" => Some("no".to_string()),
        _ => None,
    }
}

#[derive(Deserialize)]
struct FeedsWorkingStepParams {
    graph: Graph,
    #[serde(rename = "nodeId")]
    node_id: String,
}

fn feeds_working_step(graph: &Graph, node_id: &str) -> bool {
    let kinds: HashMap<String, String> = graph.nodes.iter().map(|node| (node.id.clone(), node.kind.clone())).collect();
    let text_edges: Vec<Edge> = graph.edges.iter().filter(|edge| edge.edge_type == "text").cloned().collect();
    let next = outgoing(&text_edges);
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(node_id.to_string());
    let mut pending: Vec<String> = vec![node_id.to_string()];
    while let Some(id) = pending.pop() {
        if let Some(edges) = next.get(&id) {
            for edge in edges {
                let Some(reader) = kinds.get(&edge.to) else { continue };
                if seen.contains(&edge.to) {
                    continue;
                }
                if matches!(reader.as_str(), "agent" | "llm" | "image") {
                    return true;
                }
                if !matches!(reader.as_str(), "condition" | "approval") {
                    continue;
                }
                seen.insert(edge.to.clone());
                pending.push(edge.to.clone());
            }
        }
    }
    false
}

#[derive(Deserialize)]
struct MediaInputTextParams {
    provider: String,
    kind: String,
    images: Vec<MediaPictureInput>,
    #[serde(default)]
    voice: Option<String>,
}

#[derive(Deserialize)]
struct MediaPictureInput {
    role: String,
    path: String,
}

const GROK_VIDEO_REFERENCE_LIMIT: usize = 14;

fn media_input_text(provider: &str, kind: &str, images: &[MediaPictureInput], voice: Option<&str>) -> String {
    let paths = |role: &str| -> Vec<&str> {
        images.iter().filter(|image| image.role == role).map(|image| image.path.as_str()).collect()
    };
    let references = paths("reference");
    if provider == "codex" {
        return if references.is_empty() { String::new() } else { "Use the attached pictures as references for the new image.".to_string() };
    }
    if kind == "image" {
        if references.is_empty() {
            return String::new();
        }
        let mut lines: Vec<String> = vec!["Edit these pictures into the new image with the image_edit tool:".to_string()];
        lines.extend(references.iter().map(|path| format!("- {path}")));
        return lines.join("\n");
    }
    if images.is_empty() && voice.is_none() {
        return String::new();
    }
    let mut lines: Vec<String> = vec!["Make the video with the reference_to_video tool and these inputs:".to_string()];
    if let Some(first) = paths("first").first() {
        lines.push(format!("- first_frame: {first}"));
    }
    if let Some(last) = paths("last").first() {
        lines.push(format!("- last_frame: {last}"));
    }
    if !references.is_empty() {
        lines.push("- images, in this order; refer to each in the prompt with its <IMAGE_n> tag:".to_string());
        lines.extend(references.iter().take(GROK_VIDEO_REFERENCE_LIMIT).map(|path| format!("  - {path}")));
    }
    if let Some(voice) = voice {
        lines.push(format!("- voices: [\"{voice}\"]; the person who speaks is <AUDIO_1> in the prompt."));
    }
    lines.join("\n")
}

fn dispatch(method: &str, params: Value) -> Result<Value, String> {
    match method {
        "prepareRun" => startup::prepare_run(params),
        "prepareStep" => startup::prepare_step(params),
        "planRun" => {
            let parsed = serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(plan_run(parsed))
        }
        "endedWithoutAnswers" => {
            let parsed: EndedWithoutAnswersParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(ended_without_answers(&parsed.graph, &parsed.latest)))
        }
        "nextActions" => {
            let parsed: NextActionsParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let scope: HashSet<String> = parsed.scope.into_iter().collect();
            let latest = step_map(&parsed.latest);
            let loops = workflow_loop_edges(&parsed.graph.nodes, &parsed.graph.edges);
            let before = incoming(&parsed.graph.edges);
            Ok(json!(next_actions(&parsed.graph, &scope, &latest, &loops, &before)))
        }
        "runScope" => {
            let parsed: RunScopeParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let answered: HashSet<String> = parsed.answered.into_iter().collect();
            let (nodes, reused) = run_scope(&parsed.graph, &parsed.start, &answered);
            Ok(json!({"nodes": nodes, "reused": reused}))
        }
        "currentAnswers" => {
            let parsed: CurrentAnswersParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(current_answers(&parsed)))
        }
        "soloInputs" => {
            let parsed: SoloInputsParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let answered = step_map(&parsed.answered);
            Ok(json!(solo_inputs(&parsed.graph, &parsed.node_id, &answered)))
        }
        "walksAlike" => {
            let parsed: WalksAlikeParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(walks_alike(&parsed.left, &parsed.right, &parsed.from_node_id, &parsed.answer_field)))
        }
        "unsupportedNode" => {
            let parsed: UnsupportedNodeParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(unsupported_node(&parsed.node)))
        }
        "mediaInputs" => {
            let parsed: MediaInputsParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let latest = step_map(&parsed.latest);
            Ok(json!(media_inputs(&parsed.graph, &parsed.node_id, &latest)))
        }
        "agentFileInputs" => {
            let parsed: MediaInputsParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let latest = step_map(&parsed.latest);
            Ok(json!(agent_file_inputs(&parsed.graph, &parsed.node_id, &latest)))
        }
        "stepRecord" => {
            let parsed: StepRecordParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let latest = step_map(&parsed.latest);
            let settings = startup::node_runtime_fields(&parsed.node, &parsed.field_names);
            Ok(json!({
                "settings": settings,
                "sources": step_record_sources(&parsed.graph, &parsed.node, &latest)
            }))
        }
        "usedMediaSettings" => {
            let parsed: UsedMediaSettingsParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let settings: serde_json::Map<String, Value> =
                used_media_settings(&parsed.kind, &parsed.model, &parsed.specs).into_iter().collect();
            Ok(Value::Object(settings))
        }
        "mediaImages" => {
            let parsed: MediaImagesParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(media_images(&parsed.fields, &parsed.kind, &parsed.inputs)))
        }
        "mediaVoice" => {
            let parsed: MediaVoiceParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(media_voice(&parsed.fields, &parsed.kind, &parsed.model, &parsed.voice_ids)))
        }
        "mediaAccount" => {
            let parsed: MediaAccountParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(media_account(&parsed.fields, &parsed.default_account_id)))
        }
        "endedWithoutAnswer" => {
            let parsed: EndedWithoutAnswerParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let latest = step_map(&parsed.latest);
            Ok(json!(ended_without_answer(&parsed.graph, &parsed.node_id, &latest)))
        }
        "inputText" => {
            let parsed: InputTextParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(input_text(&parsed.inputs, parsed.limit)))
        }
        "agentStepText" => {
            let parsed: AgentStepTextParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(agent_step_text(&parsed.workflow_title, &parsed.task, &parsed.input)))
        }
        "agentHandoffText" => {
            let parsed: AgentHandoffTextParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(agent_handoff_text(&parsed.text, parsed.files)))
        }
        "modelStepPrompt" => {
            let parsed: ModelStepPromptParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(model_step_prompt(&parsed.system, &parsed.prompt, &parsed.input)))
        }
        "mediaStepPrompt" => {
            let parsed: MediaStepPromptParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(media_step_prompt(&parsed.fields, &parsed.kind, &parsed.input, &parsed.specs, &parsed.provider)))
        }
        "conditionPrompt" => {
            let parsed: ConditionPromptParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(condition_prompt(&parsed.rule, &parsed.input)))
        }
        "feedsWorkingStep" => {
            let parsed: FeedsWorkingStepParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(feeds_working_step(&parsed.graph, &parsed.node_id)))
        }
        "mediaInputText" => {
            let parsed: MediaInputTextParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(media_input_text(&parsed.provider, &parsed.kind, &parsed.images, parsed.voice.as_deref())))
        }
        "conditionAnswer" => {
            let parsed: ConditionAnswerParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!(condition_answer(&parsed.text)))
        }
        other => Err(format!("unknown method {other}")),
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    {
        let mut out = stdout.lock();
        let _ = writeln!(out, "{{\"kind\":\"ready\"}}");
        let _ = out.flush();
    }
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        let id = request.get("id").and_then(|value| value.as_u64()).unwrap_or(0);
        let method = request.get("method").and_then(|value| value.as_str()).unwrap_or_default().to_string();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let answer = match dispatch(&method, params) {
            Ok(result) => json!({"id": id, "result": result}),
            Err(message) => json!({"id": id, "error": {"message": message}}),
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{answer}");
        let _ = out.flush();
    }
}
