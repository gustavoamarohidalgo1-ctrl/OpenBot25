use crate::channel_graph::{conflicting_resource, reserves};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Assignment {
    task_id: String,
    channel_id: String,
    agent_id: String,
    resources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueueTask {
    id: String,
    state: Option<String>,
    #[serde(default)]
    resources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Task {
    owner_agent_id: Option<String>,
    state: Option<String>,
    #[serde(default)]
    queued: bool,
    #[serde(default)]
    resource_conflict: bool,
    #[serde(default)]
    resources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Channel {
    channel_id: String,
    tasks: Vec<Task>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueueChanges {
    previous: String,
    active: String,
    channels: Vec<Channel>,
    #[serde(default)]
    assignments: Vec<(String, Vec<String>)>,
    #[serde(default)]
    sep: String,
}

impl QueueChanges {
    fn notifications(&self) -> Value {
        let mut agents = HashSet::new();
        let mut changed = HashSet::new();
        for value in [&self.previous, &self.active] {
            let mut ids = HashSet::new();
            for entry in value.split(',').filter(|entry| !entry.is_empty()) {
                let (id, agent) = entry.split_once(':').unwrap_or(("", entry));
                agents.insert(agent);
                ids.insert(id);
            }
            changed = changed.symmetric_difference(&ids).copied().collect();
        }
        let resources: Vec<_> = self
            .assignments
            .iter()
            .filter(|(id, _)| changed.contains(id.as_str()))
            .flat_map(|(_, resources)| resources.iter().cloned())
            .collect();
        let notify: Vec<_> = self
            .channels
            .iter()
            .filter(|channel| {
                channel.tasks.iter().any(|task| {
                    (task.queued || task.state.as_deref() == Some("queued"))
                        && task.owner_agent_id.as_deref().is_some_and(|owner| {
                            agents.contains(owner)
                                || task.resource_conflict
                                || conflicting_resource(&task.resources, &resources, &self.sep)
                                    .is_some()
                        })
                })
            })
            .map(|channel| &channel.channel_id)
            .collect();
        json!({"changed": self.previous != self.active, "notifyChannelIds": notify})
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Work {
    task_id: String,
    channel_id: String,
    owner: String,
    root: Option<String>,
    dependencies: Vec<bool>,
    assignments: Vec<Assignment>,
    parallel_limit: usize,
    turn_limit: f64,
}

impl Work {
    fn blocked(&self) -> bool {
        if matches!(
            self.root.as_deref(),
            Some("paused" | "failed" | "cancelled")
        ) {
            return true;
        }
        let mut channels = HashSet::new();
        let mut active = 0;
        for assignment in &self.assignments {
            let same_channel = assignment.channel_id == self.channel_id;
            let same_owner = assignment.agent_id == self.owner;
            if assignment.task_id == self.task_id || (same_channel && same_owner) {
                return true;
            }
            active += usize::from(same_channel);
            if same_owner {
                channels.insert(&assignment.channel_id);
            }
        }
        channels.len() as f64 >= self.turn_limit
            || active >= self.parallel_limit
            || self.dependencies.contains(&false)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Resources {
    task_id: String,
    resources: Vec<String>,
    assignments: Vec<Assignment>,
    queue: Vec<QueueTask>,
    page: bool,
    sep: String,
}

impl Resources {
    fn holds(&self) -> Vec<Value> {
        let conflict =
            |resources: &[String]| conflicting_resource(&self.resources, resources, &self.sep);
        for assignment in &self.assignments {
            if let Some(resource) = conflict(&assignment.resources) {
                return vec![json!({"agentId": assignment.agent_id, "resource": resource})];
            }
        }
        let place = self.queue.iter().position(|task| task.id == self.task_id);
        if self.page && place.is_none() {
            return vec![];
        }
        let mut holds = Vec::new();
        for (index, task) in self.queue.iter().enumerate() {
            if task.state.as_deref() != Some("queued") {
                holds.push(json!({"stale": task.id}));
            } else if place.is_none_or(|own| index < own)
                && let Some(resource) = conflict(&task.resources)
            {
                holds.push(json!({"taskId": task.id, "resource": resource}));
            }
        }
        holds
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageWait {
    task_id: String,
    agent_id: String,
    elsewhere: Vec<(String, String)>,
    active: Vec<String>,
    parallel_limit: usize,
    turn_limit: Option<f64>,
    resources: Vec<String>,
}

impl PageWait {
    fn reason(&self) -> Value {
        if let Some((id, name)) = self.elsewhere.first() {
            let count = self
                .elsewhere
                .iter()
                .map(|(id, _)| id)
                .collect::<HashSet<_>>()
                .len();
            if self.turn_limit.is_some_and(|limit| count as f64 >= limit) {
                return json!({"taskId": self.task_id, "agentId": self.agent_id, "reason": "agent-busy",
                              "channelId": id, "channelName": name});
            }
        }
        if self.active.len() >= self.parallel_limit {
            let mut seen = HashSet::new();
            let workers: Vec<_> = self
                .active
                .iter()
                .filter(|agent| seen.insert(*agent))
                .collect();
            return json!({"taskId": self.task_id, "agentId": self.agent_id, "reason": "channel-full",
                          "workingAgentIds": workers});
        }
        if self.resources.iter().any(|resource| reserves(resource)) {
            return json!("resource");
        }
        Value::Null
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    WorkBlocked(Work),
    ResourceHolds(Resources),
    SyncQueueHolds(QueueChanges),
    PageWait(PageWait),
}

pub(super) fn run(request: Value) -> Result<Value, String> {
    let input: Request =
        serde_json::from_value(request).map_err(|_| "invalidRequest".to_owned())?;
    super::cs_value_result(match input {
        Request::WorkBlocked(work) => Value::Bool(work.blocked()),
        Request::ResourceHolds(resources) => Value::Array(resources.holds()),
        Request::SyncQueueHolds(changes) => changes.notifications(),
        Request::PageWait(wait) => Value::String(wait.reason().to_string()),
    })
}
