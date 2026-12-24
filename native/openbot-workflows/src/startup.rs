use super::{
    Graph, Node, RunStart, RuntimeFields, Step, answer_changed, kept_answers, scope_with_loops,
    solo_inputs, step_map, step_record_sources, unsupported_node, workflow_loop_edges,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub(super) type FieldNames = HashMap<String, Vec<String>>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attempt {
    node_id: String,
    attempt: u64,
    status: String,
}

#[derive(Deserialize)]
struct History {
    id: String,
    graph: Graph,
    attempts: Vec<Attempt>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrepareRun {
    graph: Graph,
    start: RunStart,
    answered: Vec<Step>,
    older_steps: HashMap<String, Option<Step>>,
    history: Vec<History>,
    field_names: FieldNames,
}

struct PreviousRun {
    graph: Graph,
    fields: RuntimeFields,
    retries: HashMap<String, HashSet<u64>>,
}

pub(super) fn node_runtime_fields(node: &Node, names: &FieldNames) -> HashMap<String, Value> {
    names
        .get(&node.kind)
        .into_iter()
        .flatten()
        .filter_map(|key| {
            let value = node.fields.get(key)?;
            (value.as_str() != Some("")).then(|| (key.clone(), value.clone()))
        })
        .collect()
}

pub(super) fn runtime_fields(graph: &Graph, names: &FieldNames) -> RuntimeFields {
    graph
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node_runtime_fields(node, names)))
        .collect()
}

impl PreviousRun {
    fn new(history: History, names: &FieldNames) -> Self {
        let mut retries = HashMap::<String, HashSet<u64>>::new();
        for attempt in history.attempts {
            if matches!(attempt.status.as_str(), "failed" | "stopped")
                && let Some(next) = attempt.attempt.checked_add(1)
            {
                retries.entry(attempt.node_id).or_default().insert(next);
            }
        }
        Self {
            fields: runtime_fields(&history.graph, names),
            graph: history.graph,
            retries,
        }
    }

    fn basis(&self, step: &Step) -> &'static str {
        if self
            .retries
            .get(&step.node_id)
            .is_some_and(|attempts| attempts.contains(&step.attempt))
        {
            "retry"
        } else {
            "run"
        }
    }
}

pub(super) fn prepare_run(params: Value) -> Result<Value, String> {
    let request: PrepareRun = serde_json::from_value(params).map_err(|error| error.to_string())?;
    let graph = &request.graph;
    let loops = workflow_loop_edges(&graph.nodes, &graph.edges);
    let answered = if request.start.from_node_id.is_some() {
        let previous: HashMap<_, _> = request
            .history
            .into_iter()
            .map(|run| (run.id.clone(), PreviousRun::new(run, &request.field_names)))
            .collect();
        let current_fields = runtime_fields(graph, &request.field_names);
        let empty = RuntimeFields::new();
        kept_answers(
            graph,
            &request.answered,
            &request.older_steps,
            &loops,
            |step| {
                let (kind, earlier, fields) = match &step.run_id {
                    None => ("alone", None, &empty),
                    Some(id) => match previous.get(id) {
                        Some(run) => (run.basis(step), Some(&run.graph), &run.fields),
                        None => return false,
                    },
                };
                answer_changed(step, kind, earlier, fields, graph, &current_fields)
            },
        )
        .into_iter()
        .collect()
    } else {
        HashSet::new()
    };
    let (scope, reused) = scope_with_loops(graph, &request.start, &answered, &loops);
    let included: HashSet<_> = scope.into_iter().collect();
    let unsupported = graph
        .nodes
        .iter()
        .any(|node| included.contains(&node.id) && unsupported_node(node));
    Ok(json!({"unsupported": unsupported, "reused": reused}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrepareStep {
    graph: Graph,
    node: Node,
    latest: Vec<Step>,
    settled: Option<HashMap<String, String>>,
    answer_sources: Vec<String>,
}

pub(super) fn prepare_step(params: Value) -> Result<Value, String> {
    let request: PrepareStep = serde_json::from_value(params).map_err(|error| error.to_string())?;
    let node = &request.node;
    let graph = &request.graph;
    if let Some(settled) = &request.settled {
        let direct = graph
            .edges
            .iter()
            .filter(|edge| edge.to == node.id)
            .map(|edge| &edge.from);
        if direct.chain(&request.answer_sources).any(|source| {
            matches!(
                settled.get(source).map(String::as_str),
                Some("failed" | "stopped")
            )
        }) {
            return Ok(Value::Null);
        }
    }
    let latest = step_map(&request.latest);
    let inputs = if request.settled.is_none() && node.kind != "agent" {
        None
    } else {
        Some(solo_inputs(graph, &node.id, &latest))
    };
    let sources = step_record_sources(graph, node, &latest);
    Ok(json!({"inputs": inputs, "sources": sources}))
}
