use super::{card_size, compact_run, compact_step, field_str, step_label};
use crate::github_matching::trigger_repositories;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub(super) fn read_fields(
    mut fields: Map<String, Value>,
    name: &str,
    name_key: &str,
    repositories: Option<&[String]>,
) -> Value {
    if !name.is_empty() {
        fields.insert(name_key.to_owned(), Value::String(name.to_owned()));
    }
    if let Some(repositories) = repositories {
        let joined = repositories.join("\n");
        fields.remove("repositories");
        if !joined.is_empty() {
            fields.insert("repositories".to_owned(), Value::String(joined));
        }
    }
    Value::Object(fields)
}

fn step_name<'a>(fields: &'a Map<String, Value>, key: &str) -> &'a str {
    fields
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
}

fn node_fields(request: &Value, node: &Value) -> Option<Value> {
    let kind = field_str(node, "kind")?;
    let fields = node.get("fields")?.as_object()?;
    let name_key = field_str(request, "nameKey")?;
    let runtime = request.get("runtimeFields")?.get(kind)?.as_array()?;
    let mut selected = Map::new();
    for key in runtime {
        let key = key.as_str()?;
        if let Some(value) = fields.get(key)
            && value.as_str() != Some("")
        {
            selected.insert(key.to_owned(), value.clone());
        }
    }
    let repositories = (kind == "trigger"
        && fields.get("trigger").and_then(Value::as_str) == Some("github"))
    .then(|| trigger_repositories(fields));
    Some(read_fields(
        selected,
        step_name(fields, name_key),
        name_key,
        repositories.as_deref(),
    ))
}

pub(super) fn graph(request: &Value, prepared: bool) -> Option<Value> {
    let layout = request.get("layout")?.as_bool()?;
    let nodes = request.get("nodes")?.as_array()?;
    let mut projected = Vec::with_capacity(nodes.len());
    for node in nodes {
        let fields = if prepared {
            node["compactFields"].clone()
        } else {
            node_fields(request, node)?
        };
        let mut item = json!({"id": node["id"], "kind": node["kind"], "fields": fields});
        if !node["schedule"].is_null() {
            item["schedule"] = node["schedule"].clone();
        }
        if node["locked"] == true {
            item["locked"] = Value::Bool(true);
        }
        if layout {
            item["at"] = node["at"].clone();
            item["size"] = if prepared {
                node["cardSize"].clone()
            } else {
                let (width, height) = card_size(node);
                json!({"width": width, "height": height})
            };
        }
        projected.push(item);
    }
    let edges: Vec<_> = request
        .get("edges")?
        .as_array()?
        .iter()
        .map(|edge| {
            let mut item = json!({"from": edge["from"], "to": edge["to"]});
            if edge["type"] != "text" {
                item["type"] = edge["type"].clone();
            }
            if !edge["branch"].is_null() {
                item["branch"] = edge["branch"].clone();
            }
            item
        })
        .collect();
    Some(json!({"nodes": projected, "edges": edges}))
}

fn label(node: &Value, name_key: &str) -> Option<Map<String, Value>> {
    let kind = field_str(node, "kind")?;
    let fields = node.get("fields")?.as_object()?;
    let key = match kind {
        "trigger" => Some("trigger"),
        "agent" => Some("agentId"),
        "llm" | "image" => Some("prompt"),
        "condition" => Some("rule"),
        "approval" => Some("question"),
        "output" => Some("target"),
        "prompt" => Some("text"),
        _ => None,
    };
    let fallback = key.and_then(|key| fields.get(key)).and_then(Value::as_str);
    let encoded = step_label(kind, fallback, step_name(fields, name_key));
    let (_, text) = encoded.split_once('\0')?;
    let mut result = Map::new();
    result.insert("kind".to_owned(), Value::String(kind.to_owned()));
    if !text.is_empty() {
        result.insert("label".to_owned(), Value::String(text.to_owned()));
    }
    Some(result)
}

fn cut(text: &str) -> String {
    let prefix = crate::utf16_text::utf16_head(text, 600);
    if prefix.len() < text.len() {
        format!("{prefix}… (cut)")
    } else {
        text.to_owned()
    }
}

pub(super) fn settings(fields: &Map<String, Value>, sources: &[Value]) -> Map<String, Value> {
    let fields = fields
        .iter()
        .map(|(key, value)| {
            let value = match value {
                Value::String(text) => Value::String(cut(text)),
                other => other.clone(),
            };
            (key.clone(), value)
        })
        .collect();
    let mut result = Map::new();
    result.insert("settings".to_owned(), Value::Object(fields));
    if !sources.is_empty() {
        let inputs = sources
            .iter()
            .map(|source| {
                let mut entry = json!({"from": source["from"], "type": source["type"]});
                if !source["stepId"].is_null() {
                    entry["stepId"] = source["stepId"].clone();
                }
                entry
            })
            .collect();
        result.insert("inputs".to_owned(), Value::Array(inputs));
    }
    result
}

struct History<'a> {
    nodes: HashMap<&'a str, &'a Value>,
    saved: &'a Map<String, Value>,
    name_key: &'a str,
}

impl History<'_> {
    fn step(&self, step: &Value) -> Option<Value> {
        let label = match self.nodes.get(field_str(step, "nodeId")?) {
            Some(node) => label(node, self.name_key)?,
            None => Map::new(),
        };
        let saved = self.saved.get(field_str(step, "id")?)?;
        let fields = match saved["settings"].as_object() {
            Some(fields) => settings(
                fields,
                saved["sources"].as_array().map_or(&[], Vec::as_slice),
            ),
            None => Map::new(),
        };
        let output = field_str(step, "output")
            .filter(|text| !text.is_empty())
            .map(cut);
        Some(Value::Object(compact_step(
            step.as_object()?,
            &label,
            output.as_deref(),
            &fields,
        )))
    }

    fn steps(&self, steps: &[Value]) -> Option<Vec<Value>> {
        steps.iter().map(|step| self.step(step)).collect()
    }

    fn detail(&self, detail: &Value) -> Option<Value> {
        let steps = self.steps(detail["steps"].as_array()?)?;
        Some(Value::Object(compact_run(
            detail["run"].as_object()?,
            &steps,
        )))
    }
}

pub(super) fn history(request: &Value) -> Option<Value> {
    let history = History {
        nodes: request["nodes"]
            .as_array()?
            .iter()
            .map(|node| Some((field_str(node, "id")?, node)))
            .collect::<Option<_>>()?,
        saved: request["saved"].as_object()?,
        name_key: field_str(request, "nameKey")?,
    };
    if let Some(detail) = request.get("detail") {
        return history.detail(detail);
    }
    let page = request.get("page")?;
    let runs = page["runs"]
        .as_array()?
        .iter()
        .map(|detail| history.detail(detail))
        .collect::<Option<Vec<_>>>()?;
    let mut result = Map::new();
    result.insert("runs".to_owned(), Value::Array(runs));
    let solo = page["soloSteps"].as_array()?;
    if !solo.is_empty() {
        result.insert("steps".to_owned(), Value::Array(history.steps(solo)?));
    }
    Some(Value::Object(result))
}
