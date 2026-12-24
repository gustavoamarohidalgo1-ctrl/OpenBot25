use serde_json::{Map, Value};
use std::collections::HashSet;

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn opt_text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn reserves(resource: &str) -> bool {
    resource == "browser" || resource.starts_with("workspace:")
}

fn conflicting_resource<'a>(
    left: &'a [String],
    right: &[String],
    sep: &str,
) -> Option<&'a str> {
    let nested = |path: &str, parent: &str| {
        path.strip_prefix(parent)
            .is_some_and(|tail| tail.starts_with(sep))
    };
    left.iter()
        .find(|resource| {
            reserves(resource)
                && right.iter().any(|other| {
                    *resource == other
                        || (resource.starts_with("workspace:")
                            && other.starts_with("workspace:")
                            && (nested(resource, other) || nested(other, resource)))
                })
        })
        .map(String::as_str)
}

struct Assignment {
    task_id: String,
    channel_id: String,
    agent_id: String,
    resources: Vec<String>,
}

fn assignments(request: &Value) -> Vec<Assignment> {
    rows(request, "assignments")
        .iter()
        .map(|item| Assignment {
            task_id: text(item, "taskId").to_string(),
            channel_id: text(item, "channelId").to_string(),
            agent_id: text(item, "agentId").to_string(),
            resources: strings(item, "resources"),
        })
        .collect()
}

struct QueueTask {
    id: String,
    state: Option<String>,
    resources: Vec<String>,
}

struct Task {
    owner_agent_id: Option<String>,
    state: Option<String>,
    queued: bool,
    resource_conflict: bool,
    resources: Vec<String>,
}

struct Channel {
    channel_id: String,
    tasks: Vec<Task>,
}

fn sync_queue_holds(request: &Value) -> Result<Value, String> {
    let previous = text(request, "previous");
    let active = text(request, "active");
    let sep = text(request, "sep");
    let mut agents: HashSet<String> = HashSet::new();
    let mut changed: HashSet<String> = HashSet::new();
    for value in [previous, active] {
        let mut ids: HashSet<String> = HashSet::new();
        for entry in value.split(',').filter(|entry| !entry.is_empty()) {
            let (id, agent) = entry.split_once(':').unwrap_or(("", entry));
            agents.insert(agent.to_string());
            ids.insert(id.to_string());
        }
        changed = changed.symmetric_difference(&ids).cloned().collect();
    }
    let mut assignment_rows: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(items) = request.get("assignments").and_then(Value::as_array) {
        for item in items {
            if let Some(pair) = item.as_array()
                && pair.len() >= 2
            {
                let id = pair[0].as_str().unwrap_or("").to_string();
                let resources = pair[1]
                    .as_array()
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                assignment_rows.push((id, resources));
            }
        }
    }
    let resources: Vec<String> = assignment_rows
        .iter()
        .filter(|(id, _)| changed.contains(id.as_str()))
        .flat_map(|(_, values)| values.iter().cloned())
        .collect();
    let mut channels: Vec<Channel> = Vec::new();
    for item in rows(request, "channels") {
        let mut tasks: Vec<Task> = Vec::new();
        for task in rows(item, "tasks") {
            tasks.push(Task {
                owner_agent_id: opt_text(task, "ownerAgentId"),
                state: opt_text(task, "state"),
                queued: flag(task, "queued"),
                resource_conflict: flag(task, "resourceConflict"),
                resources: strings(task, "resources"),
            });
        }
        channels.push(Channel {
            channel_id: text(item, "channelId").to_string(),
            tasks,
        });
    }
    let notify: Vec<Value> = channels
        .into_iter()
        .filter(|channel| {
            channel.tasks.iter().any(|task| {
                (task.queued || task.state.as_deref() == Some("queued"))
                    && task.owner_agent_id.as_deref().is_some_and(|owner| {
                        agents.contains(owner)
                            || task.resource_conflict
                            || conflicting_resource(&task.resources, &resources, sep).is_some()
                    })
            })
        })
        .map(|channel| Value::String(channel.channel_id))
        .collect();
    let mut out = Map::new();
    out.insert(
        "changed".to_string(),
        Value::Bool(previous != active),
    );
    out.insert("notifyChannelIds".to_string(), Value::Array(notify));
    value_result(Value::Object(out))
}

fn work_blocked(request: &Value) -> Result<Value, String> {
    let task_id = text(request, "taskId");
    let channel_id = text(request, "channelId");
    let owner = text(request, "owner");
    let root = opt_text(request, "root");
    let dependencies: Vec<bool> = rows(request, "dependencies")
        .iter()
        .filter_map(Value::as_bool)
        .collect();
    let assigned = assignments(request);
    let parallel_limit = request
        .get("parallelLimit")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let turn_limit = request
        .get("turnLimit")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if matches!(
        root.as_deref(),
        Some("paused" | "failed" | "cancelled")
    ) {
        return value_result(Value::Bool(true));
    }
    let mut channels: HashSet<String> = HashSet::new();
    let mut active = 0usize;
    for assignment in &assigned {
        let same_channel = assignment.channel_id == channel_id;
        let same_owner = assignment.agent_id == owner;
        if assignment.task_id == task_id || (same_channel && same_owner) {
            return value_result(Value::Bool(true));
        }
        if same_channel {
            active += 1;
        }
        if same_owner && !assignment.channel_id.is_empty() {
            channels.insert(assignment.channel_id.clone());
        } else if same_owner {
            channels.insert(String::new());
        }
    }
    let blocked = channels.len() as f64 >= turn_limit
        || active >= parallel_limit
        || dependencies.contains(&false);
    value_result(Value::Bool(blocked))
}

fn resource_holds(request: &Value) -> Result<Value, String> {
    let task_id = text(request, "taskId");
    let resources = strings(request, "resources");
    let assigned = assignments(request);
    let sep = text(request, "sep");
    let page = flag(request, "page");
    let mut queue: Vec<QueueTask> = Vec::new();
    for item in rows(request, "queue") {
        queue.push(QueueTask {
            id: text(item, "id").to_string(),
            state: opt_text(item, "state"),
            resources: strings(item, "resources"),
        });
    }
    let conflict = |candidate: &[String]| conflicting_resource(&resources, candidate, sep);
    for assignment in &assigned {
        if let Some(resource) = conflict(&assignment.resources) {
            let mut out = Map::new();
            out.insert(
                "agentId".to_string(),
                Value::String(assignment.agent_id.clone()),
            );
            out.insert("resource".to_string(), Value::String(resource.to_string()));
            return value_result(Value::Array(vec![Value::Object(out)]));
        }
    }
    let place = queue.iter().position(|task| task.id == task_id);
    if page && place.is_none() {
        return value_result(Value::Array(Vec::new()));
    }
    let mut holds: Vec<Value> = Vec::new();
    for (index, task) in queue.iter().enumerate() {
        if task.state.as_deref() != Some("queued") {
            let mut entry = Map::new();
            entry.insert("stale".to_string(), Value::String(task.id.clone()));
            holds.push(Value::Object(entry));
        } else if place.is_none_or(|own| index < own)
            && let Some(resource) = conflict(&task.resources)
        {
            let mut entry = Map::new();
            entry.insert("taskId".to_string(), Value::String(task.id.clone()));
            entry.insert("resource".to_string(), Value::String(resource.to_string()));
            holds.push(Value::Object(entry));
        }
    }
    value_result(Value::Array(holds))
}

fn page_wait(request: &Value) -> Result<Value, String> {
    let task_id = text(request, "taskId");
    let agent_id = text(request, "agentId");
    let elsewhere: Vec<(String, String)> = rows(request, "elsewhere")
        .iter()
        .filter_map(|item| {
            let pair = item.as_array()?;
            if pair.len() < 2 {
                return None;
            }
            Some((
                pair[0].as_str().unwrap_or("").to_string(),
                pair[1].as_str().unwrap_or("").to_string(),
            ))
        })
        .collect();
    let active = strings(request, "active");
    let parallel_limit = request
        .get("parallelLimit")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let turn_limit = request.get("turnLimit").and_then(Value::as_f64);
    let resources = strings(request, "resources");
    let reason = if let Some((id, name)) = elsewhere.first() {
        let count = elsewhere
            .iter()
            .map(|(id, _)| id)
            .collect::<HashSet<_>>()
            .len();
        if turn_limit.is_some_and(|limit| count as f64 >= limit) {
            let mut out = Map::new();
            out.insert("taskId".to_string(), Value::String(task_id.to_string()));
            out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
            out.insert(
                "reason".to_string(),
                Value::String("agent-busy".to_string()),
            );
            out.insert("channelId".to_string(), Value::String(id.clone()));
            out.insert("channelName".to_string(), Value::String(name.clone()));
            Value::Object(out)
        } else if active.len() >= parallel_limit {
            let mut seen: HashSet<&String> = HashSet::new();
            let workers: Vec<Value> = active
                .iter()
                .filter(|agent| seen.insert(*agent))
                .map(|agent| Value::String(agent.clone()))
                .collect();
            let mut out = Map::new();
            out.insert("taskId".to_string(), Value::String(task_id.to_string()));
            out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
            out.insert(
                "reason".to_string(),
                Value::String("channel-full".to_string()),
            );
            out.insert("workingAgentIds".to_string(), Value::Array(workers));
            Value::Object(out)
        } else if resources.iter().any(|resource| reserves(resource)) {
            Value::String("resource".to_string())
        } else {
            Value::Null
        }
    } else if active.len() >= parallel_limit {
        let mut seen: HashSet<&String> = HashSet::new();
        let workers: Vec<Value> = active
            .iter()
            .filter(|agent| seen.insert(*agent))
            .map(|agent| Value::String(agent.clone()))
            .collect();
        let mut out = Map::new();
        out.insert("taskId".to_string(), Value::String(task_id.to_string()));
        out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
        out.insert(
            "reason".to_string(),
            Value::String("channel-full".to_string()),
        );
        out.insert("workingAgentIds".to_string(), Value::Array(workers));
        Value::Object(out)
    } else if resources.iter().any(|resource| reserves(resource)) {
        Value::String("resource".to_string())
    } else {
        Value::Null
    };
    value_result(Value::String(reason.to_string()))
}

pub fn run(request: &Value) -> Result<Value, String> {
    let op = text(request, "op");
    match op {
        "syncQueueHolds" => sync_queue_holds(request),
        "workBlocked" => work_blocked(request),
        "resourceHolds" => resource_holds(request),
        "pageWait" => page_wait(request),
        _ => Err("invalidRequest".to_string()),
    }
}
