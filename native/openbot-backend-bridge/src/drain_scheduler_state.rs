use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct SessionRetryState {
    generation: u64,
    refusals: u64,
    waiting: bool,
    resume_timeouts: HashMap<String, u64>,
}

struct DrainSchedulerState {
    slot_waiters: HashSet<String>,
    waking_slot_waiters: bool,
    draining_lanes: HashSet<String>,
    requeued_at_limit: HashSet<String>,
    settings_holds: HashMap<String, u64>,
    provider_turn_holds: HashSet<String>,
    busy_retries: HashMap<String, SessionRetryState>,
    next_retry_generation: u64,
    drain_calls: HashMap<String, u64>,
    reported_holds: HashMap<String, String>,
    turn_models: HashMap<String, (String, String)>,
    starting_deliveries: HashMap<String, u64>,
    scheduled_drains: HashSet<String>,
    settling_turns: HashSet<String>,
    recovering_agents: HashSet<String>,
    start_attempts: HashMap<String, u64>,
    next_attempt_id: u64,
}

impl DrainSchedulerState {
    fn new() -> Self {
        Self {
            slot_waiters: HashSet::new(),
            waking_slot_waiters: false,
            draining_lanes: HashSet::new(),
            requeued_at_limit: HashSet::new(),
            settings_holds: HashMap::new(),
            provider_turn_holds: HashSet::new(),
            busy_retries: HashMap::new(),
            next_retry_generation: 1,
            drain_calls: HashMap::new(),
            reported_holds: HashMap::new(),
            turn_models: HashMap::new(),
            starting_deliveries: HashMap::new(),
            scheduled_drains: HashSet::new(),
            settling_turns: HashSet::new(),
            recovering_agents: HashSet::new(),
            start_attempts: HashMap::new(),
            next_attempt_id: 1,
        }
    }

    fn flag_set(&self, name: &str) -> Option<&HashSet<String>> {
        match name {
            "slotWaiters" => Some(&self.slot_waiters),
            "drainingLanes" => Some(&self.draining_lanes),
            "requeuedAtLimit" => Some(&self.requeued_at_limit),
            "providerTurnHolds" => Some(&self.provider_turn_holds),
            "scheduledDrains" => Some(&self.scheduled_drains),
            "settlingTurns" => Some(&self.settling_turns),
            "recoveringAgents" => Some(&self.recovering_agents),
            _ => None,
        }
    }

    fn flag_set_mut(&mut self, name: &str) -> Option<&mut HashSet<String>> {
        match name {
            "slotWaiters" => Some(&mut self.slot_waiters),
            "drainingLanes" => Some(&mut self.draining_lanes),
            "requeuedAtLimit" => Some(&mut self.requeued_at_limit),
            "providerTurnHolds" => Some(&mut self.provider_turn_holds),
            "scheduledDrains" => Some(&mut self.scheduled_drains),
            "settlingTurns" => Some(&mut self.settling_turns),
            "recoveringAgents" => Some(&mut self.recovering_agents),
            _ => None,
        }
    }

    fn ensure_busy_retry(&mut self, agent_id: &str) -> &mut SessionRetryState {
        if !self.busy_retries.contains_key(agent_id) {
            let generation = self.next_retry_generation;
            self.next_retry_generation += 1;
            self.busy_retries.insert(
                agent_id.to_string(),
                SessionRetryState {
                    generation,
                    refusals: 0,
                    waiting: false,
                    resume_timeouts: HashMap::new(),
                },
            );
        }
        self.busy_retries
            .get_mut(agent_id)
            .expect("busy retry entry inserted")
    }
}

fn lane_owner(key: &str) -> &str {
    key.split_once('\0').map_or(key, |(agent, _)| agent)
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, DrainSchedulerState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, DrainSchedulerState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn string_vec(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = request.as_object().ok_or_else(invalid)?;
    let op = text_field(input, "op")?;
    if op == "drainSchedulerState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, DrainSchedulerState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "drainSchedulerState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "drainSchedulerState.flagHas" => {
            let name = text_field(input, "set")?;
            let key = text_field(input, "key")?;
            Value::Bool(state.flag_set(name).ok_or_else(invalid)?.contains(key))
        }
        "drainSchedulerState.flagAdd" => {
            let name = text_field(input, "set")?;
            let key = text_field(input, "key")?.to_string();
            state.flag_set_mut(name).ok_or_else(invalid)?.insert(key);
            Value::Null
        }
        "drainSchedulerState.flagDelete" => {
            let name = text_field(input, "set")?;
            let key = text_field(input, "key")?;
            Value::Bool(state.flag_set_mut(name).ok_or_else(invalid)?.remove(key))
        }
        "drainSchedulerState.settingsHoldAcquire" => {
            let agent_id = text_field(input, "agentId")?.to_string();
            let entry = state.settings_holds.entry(agent_id).or_insert(0);
            *entry += 1;
            Value::Null
        }
        "drainSchedulerState.settingsHoldRelease" => {
            let agent_id = text_field(input, "agentId")?;
            let remove = match state.settings_holds.get_mut(agent_id) {
                Some(count) => {
                    *count = count.saturating_sub(1);
                    *count == 0
                }
                None => false,
            };
            if remove {
                state.settings_holds.remove(agent_id);
            }
            Value::Null
        }
        "drainSchedulerState.settingsHoldHas" => {
            let agent_id = text_field(input, "agentId")?;
            Value::Bool(state.settings_holds.contains_key(agent_id))
        }
        "drainSchedulerState.drainCallIncrement" => {
            let agent_id = text_field(input, "agentId")?;
            let count = state.drain_calls.entry(agent_id.to_string()).or_insert(0);
            *count += 1;
            state
                .provider_turn_holds
                .retain(|key| lane_owner(key) != agent_id);
            Value::from(*count)
        }
        "drainSchedulerState.drainCallCount" => {
            let agent_id = text_field(input, "agentId")?;
            Value::from(state.drain_calls.get(agent_id).copied().unwrap_or(0))
        }
        "drainSchedulerState.reportedHoldMatches" => {
            let key = text_field(input, "key")?;
            let reason = text_field(input, "reason")?;
            Value::Bool(
                state
                    .reported_holds
                    .get(key)
                    .is_some_and(|existing| existing == reason),
            )
        }
        "drainSchedulerState.reportedHoldSet" => {
            let key = text_field(input, "key")?.to_string();
            let reason = text_field(input, "reason")?.to_string();
            state.reported_holds.insert(key, reason);
            Value::Null
        }
        "drainSchedulerState.reportedHoldDelete" => {
            let key = text_field(input, "key")?;
            state.reported_holds.remove(key);
            Value::Null
        }
        "drainSchedulerState.turnModelSet" => {
            let key = text_field(input, "key")?.to_string();
            let turn_id = text_field(input, "turnId")?.to_string();
            let model = text_field(input, "model")?.to_string();
            state.turn_models.insert(key, (turn_id, model));
            Value::Null
        }
        "drainSchedulerState.turnModelForTurn" => {
            let agent_id = text_field(input, "agentId")?;
            let turn_id = text_field(input, "turnId")?;
            let found = state
                .turn_models
                .iter()
                .find(|(key, (recorded_turn, _))| {
                    recorded_turn == turn_id && lane_owner(key) == agent_id
                })
                .map(|(_, (_, model))| model.clone());
            found.map_or(Value::Null, Value::String)
        }
        "drainSchedulerState.startingAdjust" => {
            let providers = string_vec(input, "providers")?;
            let delta = input
                .get("delta")
                .and_then(Value::as_i64)
                .ok_or_else(invalid)?;
            for provider in providers {
                let current = state.starting_deliveries.get(&provider).copied().unwrap_or(0);
                let next = if delta >= 0 {
                    current.saturating_add(delta as u64)
                } else {
                    current.saturating_sub((-delta) as u64)
                };
                if next == 0 {
                    state.starting_deliveries.remove(&provider);
                } else {
                    state.starting_deliveries.insert(provider, next);
                }
            }
            Value::Null
        }
        "drainSchedulerState.startingCount" => {
            let provider = text_field(input, "provider")?;
            Value::from(
                state
                    .starting_deliveries
                    .get(provider)
                    .copied()
                    .unwrap_or(0),
            )
        }
        "drainSchedulerState.busyRetryStart" => {
            let agent_id = text_field(input, "agentId")?;
            let entry = state.ensure_busy_retry(agent_id);
            if entry.waiting {
                json!({ "skip": true, "delay": 0.0, "generation": entry.generation })
            } else {
                entry.waiting = true;
                entry.refusals += 1;
                let exponent = (entry.refusals.saturating_sub(1)) as i32;
                let delay = (15_000.0 * 2f64.powi(exponent)).min(120_000.0);
                json!({ "skip": false, "delay": delay, "generation": entry.generation })
            }
        }
        "drainSchedulerState.busyRetryFinish" => {
            let agent_id = text_field(input, "agentId")?;
            let generation = u64_field(input, "generation")?;
            let matched = match state.busy_retries.get_mut(agent_id) {
                Some(entry) if entry.generation == generation => {
                    entry.waiting = false;
                    true
                }
                _ => false,
            };
            Value::Bool(matched)
        }
        "drainSchedulerState.busyRetryResume" => {
            let agent_id = text_field(input, "agentId")?;
            let lane = text_field(input, "lane")?.to_string();
            let entry = state.ensure_busy_retry(agent_id);
            let tries = entry.resume_timeouts.get(&lane).copied().unwrap_or(0);
            if tries >= 3 {
                entry.resume_timeouts.remove(&lane);
                let delete_entry = entry.resume_timeouts.is_empty() && !entry.waiting;
                if delete_entry {
                    state.busy_retries.remove(agent_id);
                }
                Value::Bool(false)
            } else {
                entry.resume_timeouts.insert(lane, tries + 1);
                Value::Bool(true)
            }
        }
        "drainSchedulerState.busyRetryDelete" => {
            let agent_id = text_field(input, "agentId")?;
            state.busy_retries.remove(agent_id);
            Value::Null
        }
        "drainSchedulerState.slotWaitersBeginWake" => {
            if state.waking_slot_waiters || state.slot_waiters.is_empty() {
                Value::Null
            } else {
                state.waking_slot_waiters = true;
                let waiters: Vec<Value> = state
                    .slot_waiters
                    .drain()
                    .map(Value::String)
                    .collect();
                Value::Array(waiters)
            }
        }
        "drainSchedulerState.slotWaitersEndWake" => {
            state.waking_slot_waiters = false;
            Value::Null
        }
        "drainSchedulerState.startAttemptNew" => {
            let id = state.next_attempt_id;
            state.next_attempt_id += 1;
            Value::from(id)
        }
        "drainSchedulerState.startAttemptSet" => {
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            let attempt_id = u64_field(input, "attemptId")?;
            state.start_attempts.insert(delivery_id, attempt_id);
            Value::Null
        }
        "drainSchedulerState.startAttemptMatches" => {
            let delivery_id = text_field(input, "deliveryId")?;
            let attempt_id = u64_field(input, "attemptId")?;
            Value::Bool(state.start_attempts.get(delivery_id) == Some(&attempt_id))
        }
        "drainSchedulerState.startAttemptForget" => {
            let delivery_ids = string_vec(input, "deliveryIds")?;
            let attempt_id = u64_field(input, "attemptId")?;
            for delivery_id in delivery_ids {
                if state.start_attempts.get(&delivery_id) == Some(&attempt_id) {
                    state.start_attempts.remove(&delivery_id);
                }
            }
            Value::Null
        }
        "drainSchedulerState.forgetAgent" => {
            let agent_id = text_field(input, "agentId")?;
            state.draining_lanes.retain(|key| lane_owner(key) != agent_id);
            state
                .scheduled_drains
                .retain(|key| lane_owner(key) != agent_id);
            state.slot_waiters.retain(|key| lane_owner(key) != agent_id);
            state
                .provider_turn_holds
                .retain(|key| lane_owner(key) != agent_id);
            state
                .reported_holds
                .retain(|key, _| lane_owner(key) != agent_id);
            state
                .turn_models
                .retain(|key, _| lane_owner(key) != agent_id);
            state.requeued_at_limit.remove(agent_id);
            state.drain_calls.remove(agent_id);
            state.busy_retries.remove(agent_id);
            Value::Null
        }
        "drainSchedulerState.dispose" => {
            state.busy_retries.clear();
            state.draining_lanes.clear();
            state.scheduled_drains.clear();
            state.slot_waiters.clear();
            state.reported_holds.clear();
            state.requeued_at_limit.clear();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
