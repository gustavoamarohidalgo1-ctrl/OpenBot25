use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Parent {
    agent_id: String,
    thread_id: String,
    turn_id: String,
}

#[derive(Default)]
pub(super) struct Children {
    queued: HashMap<String, HashMap<String, String>>,
    turns: IndexMap<String, IndexSet<String>>,
    threads: HashMap<String, String>,
    parents: IndexMap<String, Parent>,
}

impl Children {
    pub(super) fn enqueue(
        &mut self,
        client: String,
        thread: String,
        owned: bool,
        children: Vec<String>,
    ) -> String {
        if !owned {
            if let Some(parent) = self
                .queued
                .get(&client)
                .and_then(|entries| entries.get(&thread))
            {
                return parent.clone();
            }
            if let Some(parent) = self.parents.get(&thread) {
                return parent.thread_id.clone();
            }
        } else if !children.is_empty() {
            let aliases = self.queued.entry(client).or_default();
            for child in children {
                if !child.is_empty() && child != thread {
                    aliases.insert(child, thread.clone());
                }
            }
        }
        thread
    }
    pub(super) fn drained(&mut self, client: &str, thread: &str) {
        if let Some(aliases) = self.queued.get_mut(client) {
            aliases.retain(|_, parent| parent != thread);
            if aliases.is_empty() {
                self.queued.remove(client);
            }
        }
    }

    pub(super) fn track(&mut self, agent: String, turn: String, running: bool) -> bool {
        if running {
            return self.turns.entry(agent).or_default().insert(turn);
        }
        let Some(turns) = self.turns.get_mut(&agent) else {
            return false;
        };
        if !turns.shift_remove(&turn) {
            return false;
        }
        self.threads.remove(&turn);
        if turns.is_empty() {
            self.turns.shift_remove(&agent);
        }
        true
    }
    pub(super) fn bind(&mut self, parent: Parent) {
        if self
            .turns
            .get(&parent.agent_id)
            .is_some_and(|turns| turns.contains(&parent.turn_id))
        {
            self.threads.insert(parent.turn_id, parent.thread_id);
        }
    }
    pub(super) fn latest(&self, agents: &HashSet<String>) -> Value {
        let mut rows = Vec::new();
        for (agent, turns) in &self.turns {
            if agents.contains(agent)
                && let Some(turn) = turns.last().filter(|id| !id.is_empty())
            {
                rows.push(json!({"agentId":agent,"turnId":turn}));
            }
        }
        json!({"rows":rows})
    }
    pub(super) fn forget_agent(&mut self, agent: &str) {
        if let Some(turns) = self.turns.shift_remove(agent) {
            for turn in turns {
                self.threads.remove(&turn);
            }
        }
        self.parents.retain(|_, parent| parent.agent_id != agent);
    }
    pub(super) fn forget_thread(&mut self, thread: &str) -> bool {
        let mut changed = false;
        self.turns.retain(|_, turns| {
            turns.retain(|id| {
                let remove = self.threads.get(id).is_some_and(|value| value == thread);
                changed |= remove;
                !remove
            });
            !turns.is_empty()
        });
        self.threads.retain(|_, value| value != thread);
        changed
    }
    pub(super) fn on_thread(&self, agent: &str, thread: &str) -> Vec<&String> {
        self.turns
            .get(agent)
            .into_iter()
            .flatten()
            .filter(|turn| self.threads.get(*turn).is_some_and(|value| value == thread))
            .collect()
    }
    pub(super) fn working(&self, agent: &str, turn: &str) -> bool {
        self.turns
            .get(agent)
            .is_some_and(|turns| turns.contains(turn))
            || self.parents.values().any(|parent| parent.turn_id == turn)
    }
    pub(super) fn update(&mut self, parent: Parent, updates: Vec<(String, bool)>) {
        for (child, running) in updates {
            if running {
                self.parents.insert(child, parent.clone());
            } else {
                self.parents.shift_remove(&child);
            }
        }
    }
    pub(super) fn activity(&mut self, parent: Parent, child: String, kind: Option<&str>) -> Value {
        let starts = matches!(kind, Some("started" | "interacted"));
        if kind == Some("started") || (starts && !self.parents.contains_key(&child)) {
            self.parents.insert(child.clone(), parent.clone());
        }
        json!({"parent":self.parents.get(&child).unwrap_or(&parent),"starts":starts})
    }
    pub(super) fn parent(&self, child: &str) -> Option<&Parent> {
        self.parents.get(child)
    }
    pub(super) fn remove(&mut self, child: &str) {
        self.parents.shift_remove(child);
    }
    pub(super) fn live(
        &self,
        turn: &str,
        agent: Option<&str>,
        running: &HashSet<String>,
        live: &HashSet<String>,
    ) -> Vec<&String> {
        let Some(agent) = agent else {
            return self
                .parents
                .iter()
                .filter_map(|(child, parent)| {
                    (parent.turn_id == turn && live.contains(child)).then_some(child)
                })
                .collect();
        };
        let mut groups: IndexMap<&str, Vec<&String>> = IndexMap::new();
        for (child, parent) in &self.parents {
            if parent.agent_id != agent || running.contains(&parent.turn_id) {
                continue;
            }
            let entries = groups.entry(&parent.turn_id).or_default();
            if live.contains(child) {
                entries.push(child);
            }
        }
        if groups.get(turn).is_none_or(Vec::is_empty) {
            return Vec::new();
        }
        groups.into_values().flatten().collect()
    }
    pub(super) fn finish(&mut self, child: &str, running: &HashSet<String>) -> Option<Parent> {
        if running.contains(&self.parents.get(child)?.turn_id) {
            return None;
        }
        self.parents.shift_remove(child)
    }
    pub(super) fn prune(&mut self, turn: &str, keep: &HashSet<String>) {
        self.parents
            .retain(|child, parent| parent.turn_id != turn || keep.contains(child));
    }
}
