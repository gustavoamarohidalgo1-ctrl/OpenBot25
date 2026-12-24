use crate::schema::{TurnKey, input_text, nested_text, text};
use indexmap::IndexMap;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const MINUTE_MS: u64 = 60_000;
const TOOL_LIMIT_MINUTES: u64 = 60;
const RETRY_LIMIT_MINUTES: u64 = 25;
const TURN_LIMIT_MINUTES: u64 = 15;

struct Steer {
    id: i64,
    text: String,
    delivery: String,
    accepted: bool,
}

struct Clock {
    at: u64,
    retrying: bool,
    items: HashSet<String>,
}

#[derive(Default)]
pub struct Observed {
    pub unread: Vec<String>,
    pub stop_threads: Vec<String>,
    pub stop_turn: bool,
}

pub struct Stalled {
    pub key: TurnKey,
    pub open_items: usize,
    pub silent_minutes: u64,
}

#[derive(Default)]
pub struct Turns {
    steers: HashMap<TurnKey, Vec<Steer>>,
    inputs: HashMap<TurnKey, HashSet<String>>,
    late_steers: HashMap<i64, String>,
    clocks: IndexMap<TurnKey, Clock>,
    waiting_requests: HashMap<String, TurnKey>,
    parents: IndexMap<String, String>,
    stopped: HashSet<String>,
}

impl Turns {
    pub fn steer(&mut self, id: i64, params: &Value) -> Option<TurnKey> {
        let key = TurnKey::new(text(params, "threadId")?, text(params, "expectedTurnId")?);
        let steer = Steer {
            id,
            text: input_text(params.get("input")),
            delivery: text(params, "clientUserMessageId")?.to_owned(),
            accepted: false,
        };
        self.steers.entry(key.clone()).or_default().push(steer);
        Some(key)
    }

    pub fn settle_steer(&mut self, id: i64, accepted: bool) -> Option<String> {
        if let Some(delivery) = self.late_steers.remove(&id) {
            return accepted.then_some(delivery);
        }
        for steers in self.steers.values_mut() {
            if accepted {
                let steer = steers.iter_mut().find(|steer| steer.id == id);
                if let Some(steer) = steer {
                    steer.accepted = true;
                }
            } else {
                steers.retain(|steer| steer.id != id);
            }
        }
        self.steers.retain(|_, steers| !steers.is_empty());
        None
    }

    fn read_input(&mut self, key: &TurnKey, item_id: &str, text: &str) {
        let inputs = self.inputs.entry(key.clone()).or_default();
        if !inputs.insert(item_id.to_owned()) {
            return;
        }
        let Some(steers) = self.steers.get_mut(key) else {
            return;
        };
        if let Some(index) = steers.iter().position(|steer| steer.text == text) {
            steers.remove(index);
        } else if inputs.len() > 1 && !steers.is_empty() {
            steers.remove(0);
        }
    }

    fn complete(&mut self, key: &TurnKey, interrupted: bool) -> Vec<String> {
        self.inputs.remove(key);
        self.clocks.shift_remove(key);
        self.waiting_requests.retain(|_, turn| turn != key);
        let steers = self.steers.remove(key).unwrap_or_default();
        let mut unread = Vec::new();
        for steer in steers.into_iter().filter(|_| !interrupted) {
            if steer.accepted {
                unread.push(steer.delivery);
            } else {
                self.late_steers.insert(steer.id, steer.delivery);
            }
        }
        unread
    }

    fn with_ancestors<'a>(&'a self, thread: &'a str) -> impl Iterator<Item = &'a str> {
        std::iter::successors(Some(thread), |current| {
            self.parents.get(*current).map(String::as_str)
        })
    }

    fn note_activity(&mut self, thread: &str, now: u64, retry: bool) {
        let threads: HashSet<String> = self.with_ancestors(thread).map(str::to_owned).collect();
        for (key, clock) in &mut self.clocks {
            if threads.contains(&key.thread) && !(retry && clock.retrying) {
                clock.retrying = retry;
                clock.at = now;
            }
        }
    }

    pub fn stop_subagents(&mut self, thread: &str) -> Vec<String> {
        let mut threads = self.stop_with_subagents(thread);
        threads.remove(0);
        threads
    }

    fn stop_with_subagents(&mut self, thread: &str) -> Vec<String> {
        let mut threads = vec![thread.to_owned()];
        self.stopped.insert(thread.to_owned());
        let children: Vec<String> = self
            .parents
            .iter()
            .filter(|(_, parent)| *parent == thread)
            .map(|(child, _)| child.clone())
            .collect();
        for child in children {
            threads.extend(self.stop_with_subagents(&child));
        }
        threads
    }

    pub fn request(&mut self, id: &str, key: TurnKey) {
        self.waiting_requests.insert(id.to_owned(), key);
    }

    pub fn respond(&mut self, id: &str, now: u64) {
        if let Some(key) = self.waiting_requests.remove(id) {
            self.note_activity(&key.thread, now, false);
        }
    }

    pub fn observe(
        &mut self,
        method: &str,
        thread: &str,
        params: &Value,
        interrupted: bool,
        now: u64,
    ) -> Observed {
        let mut observed = Observed::default();
        let key = TurnKey::of(params);
        if method == "turn/completed" {
            observed.unread = key.map_or_else(Vec::new, |key| self.complete(&key, interrupted));
            return observed;
        }
        let item = params.get("item").unwrap_or(&Value::Null);
        let of_item = matches!(method, "item/started" | "item/completed");
        if of_item && let (Some(key), Some(id)) = (&key, text(item, "id")) {
            self.observe_item(method, key, id, item);
        }
        if method == "turn/started" && nested_text(params, "turn", "id").is_some() {
            if let Some(key) = key {
                let clock = Clock {
                    at: now,
                    retrying: false,
                    items: HashSet::new(),
                };
                self.clocks.insert(key, clock);
            }
            let parent = self.parents.get(thread);
            observed.stop_turn = parent.is_some_and(|parent| self.stopped.contains(parent));
            if !observed.stop_turn && !interrupted {
                self.stopped.remove(thread);
            }
        }
        if text(item, "type") != Some("userMessage") {
            let retry = method == "error" && params.get("willRetry") == Some(&Value::Bool(true));
            self.note_activity(thread, now, retry);
        }
        if of_item {
            observed.stop_threads = self.add_subagents(thread, item);
        }
        observed
    }

    fn observe_item(&mut self, method: &str, key: &TurnKey, id: &str, item: &Value) {
        match text(item, "type") {
            Some("userMessage") => self.read_input(key, id, &input_text(item.get("content"))),
            Some("agentMessage" | "reasoning" | "plan") => {}
            _ => {
                if let Some(clock) = self.clocks.get_mut(key) {
                    if method == "item/started" {
                        clock.items.insert(id.to_owned());
                    } else {
                        clock.items.remove(id);
                    }
                }
            }
        }
    }

    fn add_subagents(&mut self, thread: &str, item: &Value) -> Vec<String> {
        let mut stop = Vec::new();
        for child in subagents(item) {
            let known = self
                .parents
                .get(child)
                .is_some_and(|parent| parent == thread);
            if known
                || self
                    .with_ancestors(thread)
                    .any(|ancestor| ancestor == child)
            {
                continue;
            }
            self.parents.insert(child.to_owned(), thread.to_owned());
            if self.stopped.contains(thread) {
                stop.extend(self.stop_with_subagents(child));
            }
        }
        stop
    }

    pub fn stalled(
        &mut self,
        last_check: u64,
        now: u64,
        interrupted: &HashSet<TurnKey>,
    ) -> Vec<Stalled> {
        let asleep = now.saturating_sub(last_check).saturating_sub(MINUTE_MS);
        if asleep > MINUTE_MS {
            for clock in self.clocks.values_mut() {
                clock.at = now.min(clock.at + asleep);
            }
        }
        let mut stalled = Vec::new();
        for (key, clock) in &self.clocks {
            let silent_minutes = now.saturating_sub(clock.at) / MINUTE_MS;
            let limit = if !clock.items.is_empty() {
                TOOL_LIMIT_MINUTES
            } else if clock.retrying {
                RETRY_LIMIT_MINUTES
            } else {
                TURN_LIMIT_MINUTES
            };
            if silent_minutes >= limit
                && !self.parents.contains_key(&key.thread)
                && !interrupted.contains(key)
                && !self.waits_for_openbot(&key.thread)
            {
                stalled.push(Stalled {
                    key: key.clone(),
                    open_items: clock.items.len(),
                    silent_minutes,
                });
            }
        }
        stalled
    }

    fn waits_for_openbot(&self, thread: &str) -> bool {
        self.waiting_requests.values().any(|request| {
            self.with_ancestors(&request.thread)
                .any(|ancestor| ancestor == thread)
        })
    }
}

fn subagents(item: &Value) -> Vec<&str> {
    match text(item, "type") {
        Some("collabAgentToolCall")
            if matches!(
                text(item, "tool"),
                Some("spawnAgent" | "resumeAgent" | "sendInput")
            ) =>
        {
            let threads = item.get("receiverThreadIds").and_then(Value::as_array);
            threads
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect()
        }
        Some("subAgentActivity") => text(item, "agentThreadId").into_iter().collect(),
        _ => Vec::new(),
    }
}
