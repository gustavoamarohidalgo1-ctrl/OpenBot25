mod children;
mod recovery;

use super::{invalid, keep_turn_timing};
use children::{Children, Parent};
use indexmap::{IndexMap, IndexSet};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

thread_local! {
    static SESSIONS: RefCell<HashMap<String, Runtime>> = RefCell::default();
}

#[derive(Default)]
struct Runtime {
    retries: HashMap<String, Retry>,
    exhausted: IndexMap<String, u64>,
    deliveries: IndexMap<String, Value>,
    timings: IndexMap<String, Value>,
    ended: IndexSet<String>,
    children: Children,
    recovery: recovery::Recovery,
}

#[derive(Default)]
struct Retry {
    attempts: u64,
    notified: bool,
    capacity: bool,
    last_item: Option<String>,
    answers: HashSet<String>,
}

impl Retry {
    fn retry(&mut self, at_capacity: bool, threshold: u64) -> Value {
        self.attempts += 1;
        let notice = if at_capacity {
            !std::mem::replace(&mut self.capacity, true)
        } else {
            self.attempts >= threshold && !std::mem::replace(&mut self.notified, true)
        };
        json!({"attempts":self.attempts,"notice":notice})
    }
    fn replace(&mut self, replacement: &str, candidates: Vec<Answer>) -> Vec<String> {
        if self.answers.is_empty()
            || (self.answers.len() == 1 && self.answers.contains(replacement))
        {
            return Vec::new();
        }
        let retried = std::mem::take(&mut self.answers);
        candidates
            .into_iter()
            .filter(|a| a.id != replacement && retried.contains(&a.id) && a.complete())
            .map(|a| a.id)
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    id: String,
    author: String,
    item_type: Option<String>,
    status: Option<String>,
    has_text: bool,
}

impl Answer {
    fn complete(&self) -> bool {
        self.author == "assistant"
            && self.item_type.as_deref() == Some("final_answer")
            && self.status.as_deref() == Some("completed")
            && self.has_text
    }
}

fn remember<T>(entries: &mut IndexMap<String, T>, id: String, value: T, limit: usize) {
    entries.shift_remove(&id);
    entries.insert(id, value);
    if entries.len() > limit {
        entries.shift_remove_index(0);
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Command {
    Dispose,
    Queue {
        client: String,
        thread_id: String,
        owned: bool,
        children: Vec<String>,
    },
    Drained {
        client: String,
        thread_id: String,
    },
    Retry {
        turn_id: String,
        at_capacity: bool,
        threshold: u64,
    },
    Recovery {
        event: recovery::Event,
    },
    Progress {
        turn_id: String,
        event: Value,
    },
    Item {
        turn_id: String,
        id: Option<String>,
        user: bool,
    },
    RememberAnswer {
        turn_id: String,
        candidates: Vec<Answer>,
    },
    ReplaceAnswer {
        turn_id: String,
        replacement: String,
        candidates: Vec<Answer>,
    },
    ClearRetry {
        turn_id: String,
    },
    GiveUp {
        turn_id: String,
        attempts: u64,
        limit: usize,
    },
    Exhausted {
        turn_id: String,
    },
    Requeue {
        turn_id: String,
    },
    Starting {
        ids: Vec<String>,
        start: Value,
        limit: usize,
    },
    TakeStart {
        id: String,
    },
    KeepTiming {
        turn_id: String,
        timing: Map<String, Value>,
        limit: usize,
    },
    TakeTiming {
        turn_id: String,
    },
    End {
        turn_id: String,
        limit: usize,
    },
    Ended {
        turn_id: String,
    },
    Reopen {
        turn_id: String,
    },
    Track {
        agent_id: String,
        turn_id: String,
        running: bool,
    },
    BindThread {
        parent: Parent,
    },
    Subagents {
        agents: HashSet<String>,
    },
    ForgetAgent {
        agent_id: String,
    },
    ForgetThread {
        thread_id: String,
    },
    ThreadTurns {
        agent_id: String,
        thread_id: String,
    },
    Working {
        agent_id: String,
        turn_id: String,
    },
    Children {
        parent: Parent,
        updates: Vec<(String, bool)>,
    },
    Activity {
        parent: Parent,
        child: String,
        kind: Option<String>,
    },
    RemoveChild {
        child: String,
    },
    Parent {
        child: String,
    },
    WorkingChildren {
        turn_id: String,
        agent_id: Option<String>,
        running: HashSet<String>,
        live: HashSet<String>,
    },
    FinishChild {
        child: String,
        running: HashSet<String>,
    },
    Prune {
        turn_id: String,
        keep: HashSet<String>,
    },
}

impl Runtime {
    fn apply(&mut self, command: Command) -> Result<Value, String> {
        match command {
            Command::Dispose => return Err(invalid()),
            Command::Queue {
                client,
                thread_id,
                owned,
                children,
            } => {
                let key = self.children.enqueue(client, thread_id, owned, children);
                return Ok(json!({"key":key}));
            }
            Command::Drained { client, thread_id } => self.children.drained(&client, &thread_id),
            Command::Retry {
                turn_id,
                at_capacity,
                threshold,
            } => {
                return Ok(self
                    .retries
                    .entry(turn_id)
                    .or_default()
                    .retry(at_capacity, threshold));
            }
            Command::Recovery { event } => return self.recovery.apply(event),
            Command::Progress { turn_id, event } => {
                if let Some(retry) = self.retries.get_mut(&turn_id) {
                    retry.notified = false;
                    retry.capacity = false;
                }
                return crate::turn_lifecycle::tl_op_handle_delta(&event);
            }
            Command::Item { turn_id, id, user } => {
                let state = self.retries.entry(turn_id).or_default();
                if id.is_some() {
                    state.last_item = id;
                }
                if user {
                    state.answers.clear();
                }
                return Ok(json!({"value":!state.answers.is_empty()}));
            }
            Command::RememberAnswer {
                turn_id,
                candidates,
            } => {
                if let Some(retry) = self.retries.get_mut(&turn_id)
                    && let Some(last) = &retry.last_item
                    && candidates.iter().any(|a| a.id == *last && a.complete())
                {
                    retry.answers.insert(last.clone());
                }
            }
            Command::ReplaceAnswer {
                turn_id,
                replacement,
                candidates,
            } => {
                let ids = self
                    .retries
                    .get_mut(&turn_id)
                    .map(|r| r.replace(&replacement, candidates))
                    .unwrap_or_default();
                return Ok(json!({"ids":ids}));
            }
            Command::ClearRetry { turn_id } => {
                self.retries.remove(&turn_id);
            }
            Command::GiveUp {
                turn_id,
                attempts,
                limit,
            } => remember(&mut self.exhausted, turn_id, attempts, limit),
            Command::Exhausted { turn_id } => {
                return Ok(json!({"attempts":self.exhausted.get(&turn_id)}));
            }
            Command::Requeue { turn_id } => {
                self.exhausted.shift_remove(&turn_id);
            }
            Command::Starting { ids, start, limit } => {
                for id in ids {
                    remember(&mut self.deliveries, id, start.clone(), limit);
                }
            }
            Command::TakeStart { id } => {
                return Ok(json!({"value":self.deliveries.shift_remove(&id)}));
            }
            Command::KeepTiming {
                turn_id,
                timing,
                limit,
            } => remember(
                &mut self.timings,
                turn_id,
                keep_turn_timing(&timing)?,
                limit,
            ),
            Command::TakeTiming { turn_id } => {
                return Ok(json!({"value":self.timings.shift_remove(&turn_id)}));
            }
            Command::End { turn_id, limit } => {
                self.ended.insert(turn_id);
                if self.ended.len() > limit {
                    self.ended.shift_remove_index(0);
                }
            }
            Command::Ended { turn_id } => {
                return Ok(json!({"value":self.ended.contains(&turn_id)}));
            }
            Command::Reopen { turn_id } => {
                self.ended.shift_remove(&turn_id);
            }
            Command::Track {
                agent_id,
                turn_id,
                running,
            } => return Ok(json!({"value":self.children.track(agent_id,turn_id,running)})),
            Command::BindThread { parent } => self.children.bind(parent),
            Command::Subagents { agents } => return Ok(self.children.latest(&agents)),
            Command::ForgetAgent { agent_id } => {
                self.children.forget_agent(&agent_id);
                self.recovery.forget(&agent_id);
            }
            Command::ForgetThread { thread_id } => {
                return Ok(json!({"value":self.children.forget_thread(&thread_id)}));
            }
            Command::ThreadTurns {
                agent_id,
                thread_id,
            } => return Ok(json!({"ids":self.children.on_thread(&agent_id,&thread_id)})),
            Command::Working { agent_id, turn_id } => {
                return Ok(json!({"value":self.children.working(&agent_id,&turn_id)}));
            }
            Command::Children { parent, updates } => self.children.update(parent, updates),
            Command::Activity {
                parent,
                child,
                kind,
            } => return Ok(self.children.activity(parent, child, kind.as_deref())),
            Command::Parent { child } => return Ok(json!({"parent":self.children.parent(&child)})),
            Command::RemoveChild { child } => self.children.remove(&child),
            Command::WorkingChildren {
                turn_id,
                agent_id,
                running,
                live,
            } => {
                return Ok(
                    json!({"ids":self.children.live(&turn_id,agent_id.as_deref(),&running,&live)}),
                );
            }
            Command::FinishChild { child, running } => {
                return Ok(json!({"parent":self.children.finish(&child,&running)}));
            }
            Command::Prune { turn_id, keep } => self.children.prune(&turn_id, &keep),
        }
        Ok(json!({}))
    }
}

pub(super) fn run(mut request: Value) -> Result<Value, String> {
    let key = request
        .get_mut("scope")
        .map(Value::take)
        .ok_or_else(invalid)?;
    let Value::String(key) = key else {
        return Err(invalid());
    };
    let command: Command = serde_json::from_value(request).map_err(|_| invalid())?;
    SESSIONS.with(|sessions| {
        let mut scopes = sessions.try_borrow_mut().map_err(|_| invalid())?;
        if matches!(command, Command::Dispose) {
            scopes.remove(&key);
            return Ok(json!({}));
        }
        scopes.entry(key).or_default().apply(command)
    })
}
