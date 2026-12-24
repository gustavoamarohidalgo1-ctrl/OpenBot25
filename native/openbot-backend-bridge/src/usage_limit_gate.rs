use indexmap::IndexMap;
use openbot_usage_limit_gate::{backup_deadline, backup_wait_end, failure_delay, failure_end, future_reset, limit_key, refused_hold};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, GateState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

const USAGE_LIMIT_RECHECK_MS: f64 = 15.0 * 60_000.0;
const RESET_GRACE_MS: f64 = 30_000.0;
const MAX_TIMER_MS: f64 = 2_147_483_647.0;

fn instances() -> Result<MutexGuard<'static, HashMap<u64, GateState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn number(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn optional_number(value: &Value) -> Result<Option<f64>, String> {
    if value.is_null() { Ok(None) } else { value.as_f64().map(Some).ok_or_else(invalid) }
}

fn flag(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn account_id(input: &Map<String, Value>) -> Result<Option<&str>, String> {
    match input.get("accountId") {
        Some(Value::Null) => Ok(None),
        Some(Value::String(id)) => Ok(Some(id)),
        _ => Err(invalid()),
    }
}

fn optional_text(input: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn nullable_text(input: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn usage_limits_have_window(limits: &Value) -> bool {
    let Some(rows) = limits.as_array() else { return false; };
    rows.iter().any(|row| {
        row.get("primary").is_some_and(json_truthy) || row.get("secondary").is_some_and(json_truthy)
    })
}

fn usage_spent_window_reset(limits: &Value, now_ms: f64) -> Option<f64> {
    let now_seconds = now_ms / 1_000.0;
    let mut latest: Option<f64> = None;
    let Some(rows) = limits.as_array() else { return None; };
    for row in rows {
        for field in ["primary", "secondary"] {
            let Some(window) = row.get(field) else { continue; };
            let used = window.get("usedPercent").and_then(Value::as_f64).unwrap_or(0.0);
            let Some(resets_at) = window.get("resetsAt").and_then(Value::as_f64) else { continue; };
            if used < 100.0 || resets_at <= now_seconds { continue; }
            latest = Some(match latest {
                None => resets_at,
                Some(best) => best.max(resets_at),
            });
        }
    }
    latest
}

fn reset_elapsed(resets_at: Option<f64>, now: f64) -> bool {
    resets_at.is_some_and(|reset| reset * 1_000.0 + RESET_GRACE_MS <= now)
}

fn limit_delay(resets_at: Option<f64>, read_blind: bool, now: f64) -> f64 {
    let until_reset = match resets_at {
        Some(reset) => reset * 1_000.0 - now + RESET_GRACE_MS,
        None => USAGE_LIMIT_RECHECK_MS,
    };
    let delay = if read_blind { until_reset } else { until_reset.min(USAGE_LIMIT_RECHECK_MS) };
    delay.clamp(0.0, MAX_TIMER_MS)
}

fn return_delay(resets_at: f64, now: f64) -> f64 {
    (resets_at * 1_000.0 - now + RESET_GRACE_MS).clamp(0.0, USAGE_LIMIT_RECHECK_MS)
}

#[derive(Clone)]
struct FailureReason {
    agent_id: String,
    text: String,
}

#[derive(Clone)]
struct Failure {
    provider: String,
    account_id: Option<String>,
    model: String,
    ends_at: f64,
    spent: bool,
    refused: bool,
    not_offered: bool,
    unlicensed: bool,
    usage_limit: bool,
    reason: Option<FailureReason>,
    timer: u64,
}

impl Failure {
    fn refused_for(&self, provider: &str, account: Option<&str>) -> bool {
        self.refused && self.provider == provider && self.account_id.as_deref() == account
    }
}

struct Limit {
    provider: String,
    account_id: Option<String>,
    model: String,
    resets_at: Option<f64>,
    reset_from_usage: bool,
    read_blind: bool,
    unannounced: bool,
    timer: Option<u64>,
    id: u64,
}

struct ReturnHold {
    spent: bool,
    resets_at: Option<f64>,
    timer: Option<u64>,
    id: u64,
}

struct AgentFact {
    id: String,
    provider: String,
    account_id: Option<String>,
    model: String,
    return_provider: Option<String>,
    return_account_id: Option<String>,
    return_model: Option<String>,
}

fn parse_agents(input: &Map<String, Value>) -> Result<Vec<AgentFact>, String> {
    let Some(rows) = input.get("agents").and_then(Value::as_array) else { return Ok(Vec::new()); };
    let mut agents = Vec::with_capacity(rows.len());
    for row in rows {
        let record = object(row)?;
        agents.push(AgentFact {
            id: text_field(record, "i")?.to_string(),
            provider: text_field(record, "p")?.to_string(),
            account_id: nullable_text(record, "a")?,
            model: text_field(record, "m")?.to_string(),
            return_provider: nullable_text(record, "rp")?,
            return_account_id: nullable_text(record, "ra")?,
            return_model: nullable_text(record, "rm")?,
        });
    }
    Ok(agents)
}

fn held_agent_ids(limit: &Limit, agents: &[AgentFact]) -> Vec<String> {
    agents
        .iter()
        .filter(|agent| {
            agent.provider == limit.provider
                && agent.account_id == limit.account_id
                && agent.model == limit.model
        })
        .map(|agent| agent.id.clone())
        .collect()
}

struct FailureRecord {
    key: String,
    delay_ms: f64,
    timer: u64,
    cancelled: Vec<u64>,
    dropped: bool,
}

struct ReleasedFailure {
    provider: String,
    account_id: Option<String>,
    model: String,
    wake: bool,
    timer: u64,
}

#[derive(Default)]
struct GateState {
    tries: IndexMap<String, String>,
    read_released: IndexMap<String, Value>,
    seen: IndexMap<String, bool>,
    announced: IndexMap<String, bool>,
    failures: IndexMap<String, Failure>,
    refusals: HashMap<String, (f64, f64)>,
    limits: IndexMap<String, Limit>,
    return_holds: IndexMap<String, ReturnHold>,
    next_id: u64,
}

impl GateState {
    fn allocate_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn consume_try(&mut self, agent_id: &str, key: &str) {
        if self.tries.get(agent_id).is_some_and(|saved| saved == key) {
            self.tries.shift_remove(agent_id);
        }
    }

    fn cancel_return_hold(&mut self, key: &str) -> (bool, Vec<u64>) {
        match self.return_holds.shift_remove(key) {
            Some(hold) => (true, hold.timer.into_iter().collect()),
            None => (false, Vec::new()),
        }
    }

    fn release_limit(&mut self, key: &str, reset: bool, agents: &[AgentFact]) -> Option<Value> {
        let limit = self.limits.shift_remove(key)?;
        let mut cancelled = Vec::new();
        if let Some(timer) = limit.timer {
            cancelled.push(timer);
        }
        self.tries.retain(|_, saved| saved != key);
        if reset && !self.limits.values().any(|other| other.provider == limit.provider) {
            self.announced.shift_remove(&limit.provider);
        }
        let drain = held_agent_ids(&limit, agents);
        Some(json!({
            "limit": {
                "provider": limit.provider,
                "accountId": limit.account_id,
                "model": limit.model,
            },
            "x": cancelled,
            "drain": drain,
        }))
    }

    fn failed_matches(
        &self,
        key: &str,
        provider: &str,
        account: Option<&str>,
        agent_id: Option<&str>,
        covers_account: bool,
    ) -> bool {
        let ignored = agent_id.is_some_and(|id| {
            self.tries.get(id).is_some_and(|saved| saved.as_str() == key)
        });
        !ignored
            && (self.failures.contains_key(key)
                || (covers_account
                    && self.failures.values().any(|failure| failure.refused_for(provider, account))))
    }

    fn record_failure(
        &mut self,
        input: &Map<String, Value>,
        reason: Option<String>,
        cancel_hold: bool,
    ) -> Result<FailureRecord, String> {
        let provider = text_field(input, "provider")?.to_string();
        let account = account_id(input)?.map(str::to_string);
        let model = text_field(input, "model")?.to_string();
        let agent = text_field(input, "agentId")?.to_string();
        let key = limit_key(&provider, account.as_deref(), &model);
        let now = number(input, "nowMs")?;
        let reset_delay = optional_number(input.get("resetDelayMs").ok_or_else(invalid)?)?;
        let spent = flag(input, "spent")?;
        let refused = flag(input, "refused")?;
        let not_offered = flag(input, "notOffered")?;
        let unlicensed = flag(input, "unlicensed")?;
        let usage_limit = flag(input, "usageLimit")?;
        let previous = self.failures.get(&key).cloned();
        let hold = refused.then(|| {
            let active = previous.as_ref().is_some_and(|failure| failure.refused && failure.ends_at > now);
            let (count, until, delay) = refused_hold(now, self.refusals.get(&key).copied(), active);
            self.refusals.insert(key.clone(), (count, until));
            delay
        });
        let ends_at = failure_end(
            now,
            previous.as_ref().map_or(0.0, |failure| failure.ends_at),
            reset_delay,
            hold,
            not_offered || unlicensed,
        );
        let token = self.allocate_id();
        let mut cancelled = Vec::new();
        let dropped = if cancel_hold {
            let (dropped, mut hold_cancelled) = self.cancel_return_hold(&key);
            cancelled.append(&mut hold_cancelled);
            dropped
        } else {
            false
        };
        if let Some(old) = previous.as_ref() {
            cancelled.push(old.timer);
        }
        let failure_reason = reason
            .filter(|text| !text.is_empty())
            .map(|text| FailureReason { agent_id: agent.clone(), text });
        let failure = Failure {
            provider,
            account_id: account,
            model,
            ends_at,
            spent: spent || previous.as_ref().is_some_and(|failure| failure.spent),
            refused: refused || previous.as_ref().is_some_and(|failure| failure.refused),
            not_offered: not_offered || previous.as_ref().is_some_and(|failure| failure.not_offered),
            unlicensed: unlicensed || previous.as_ref().is_some_and(|failure| failure.unlicensed),
            usage_limit,
            reason: failure_reason,
            timer: token,
        };
        self.failures.insert(key.clone(), failure);
        self.seen.insert(key.clone(), true);
        self.consume_try(&agent, &key);
        let delay_ms = failure_delay(ends_at, now);
        Ok(FailureRecord { key, delay_ms, timer: token, cancelled, dropped })
    }

    fn remove_failure(
        &mut self,
        key: &str,
        covers_account: bool,
        limited: &HashSet<String>,
    ) -> Option<ReleasedFailure> {
        let failure = self.failures.shift_remove(key)?;
        let Failure { provider, account_id, model, refused, timer, .. } = failure;
        let account = account_id.as_deref();
        let wake = covers_account
            && refused
            && !self.failures.values().any(|failure| failure.refused_for(&provider, account));
        let prefix = limit_key(&provider, account, "");
        self.tries.retain(|_, saved| {
            limited.contains(saved.as_str())
                || (saved != key && !(wake && saved.starts_with(prefix.as_str())))
        });
        Some(ReleasedFailure { provider, account_id, model, wake, timer })
    }

    fn failure_check(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text_field(input, "provider")?;
        let account = account_id(input)?;
        let key = limit_key(provider, account, text_field(input, "model")?);
        let failure = self.failures.get(&key);
        let matched = match text_field(input, "check")? {
            "spent" => failure.is_some_and(|f| f.spent),
            "unlicensed" => failure.is_some_and(|f| f.unlicensed),
            "usageLimit" => failure.is_some_and(|f| f.usage_limit),
            "failed" => {
                let ignored = input.get("agentId").and_then(Value::as_str)
                    .is_some_and(|id| self.tries.get(id) == Some(&key));
                !ignored && (failure.is_some() || (flag(input, "coversAccount")? &&
                    self.failures.values().any(|f| f.refused_for(provider, account))))
            }
            _ => return Err(invalid()),
        };
        Ok(Value::Bool(matched))
    }

    fn backup_wait(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let now = number(input, "nowMs")?;
        let reached = match input.get("limits") {
            Some(Value::Null) | None => self
                .limits
                .iter()
                .map(|(key, limit)| (key.clone(), limit.resets_at))
                .collect::<HashMap<String, Option<f64>>>(),
            Some(value) => {
                let mut reached: HashMap<String, Option<f64>> = HashMap::new();
                for pair in value.as_array().ok_or_else(invalid)? {
                    let key = pair.get(0).and_then(Value::as_str).ok_or_else(invalid)?;
                    reached.insert(key.to_string(), optional_number(pair.get(1).ok_or_else(invalid)?)?);
                }
                reached
            }
        };
        let mut refused = HashMap::new();
        for failure in self.failures.values().filter(|failure| failure.refused) {
            let account = (failure.provider.as_str(), failure.account_id.as_deref());
            let end = refused.entry(account).or_insert(failure.ends_at);
            *end = end.max(failure.ends_at);
        }
        let mut ends = Vec::new();
        for backup in input.get("backups").and_then(Value::as_array).ok_or_else(invalid)? {
            let row = object(backup)?;
            let provider = text_field(row, "provider")?;
            let account = account_id(row)?;
            let key = limit_key(provider, account, text_field(row, "model")?);
            let reset = reached.get(key.as_str()).copied();
            let failed = self.failures.get(&key).map(|failure| failure.ends_at);
            let refusal = if flag(row, "coversAccount")? { refused.get(&(provider, account)).copied() } else { None };
            if reset.is_some() || failed.is_some() || refusal.is_some() {
                ends.push(backup_deadline(reset, failed, refusal));
            }
        }
        Ok(Value::from(backup_wait_end(now, ends.into_iter())))
    }

    fn recover_account(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let prefix = limit_key(text_field(input, "provider")?, account_id(input)?, "");
        let credentials_changed = flag(input, "credentialsChanged")?;
        self.refusals.retain(|key, _| !key.starts_with(&prefix));
        let keys = self.failures.iter()
            .filter(|(key, failure)| key.starts_with(&prefix) && (failure.refused || (credentials_changed && (failure.not_offered || failure.unlicensed))))
            .map(|(key, _)| Value::String(key.clone()))
            .collect();
        Ok(Value::Array(keys))
    }

    fn release_failure(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let covers_account = flag(input, "coversAccount")?;
        let limited: HashSet<String> = input.get("limited").and_then(Value::as_array).ok_or_else(invalid)?
            .iter()
            .map(|id| id.as_str().ok_or_else(invalid).map(str::to_string))
            .collect::<Result<_, _>>()?;
        let Some(released) = self.remove_failure(key, covers_account, &limited) else { return Ok(Value::Null) };
        Ok(json!({
            "limit": {"provider": released.provider, "accountId": released.account_id, "model": released.model},
            "wake": released.wake,
        }))
    }

    fn failure_release(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let covers_account = flag(input, "coversAccount")?;
        let limited: HashSet<String> = self.limits.keys().cloned().collect();
        match self.remove_failure(key, covers_account, &limited) {
            Some(released) => Ok(json!({
                "x": [released.timer],
                "l": {
                    "limit": {"provider": released.provider, "accountId": released.account_id, "model": released.model},
                    "wake": released.wake,
                },
            })),
            None => Ok(json!({"x": [], "l": Value::Null})),
        }
    }

    fn reached(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let now = number(input, "nowMs")?;
        let named = future_reset(optional_number(input.get("resetsAt").ok_or_else(invalid)?)?, now);
        let previous = future_reset(optional_number(input.get("previous").ok_or_else(invalid)?)?, now);
        let from_usage = flag(input, "resetFromUsage")?;
        let blind = flag(input, "readBlind")?;
        let released = self.read_released.shift_remove(key).and_then(|v| v.as_f64());
        let reset = named.or(previous);
        self.seen.insert(key.to_owned(), true);
        Ok(json!({
            "resetsAt": reset,
            "resetFromUsage": named.is_none() && from_usage,
            "readBlind": reset.is_some() && (blind || (named.is_some() && future_reset(released, now).is_some()))
        }))
    }

    fn may_drain(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        Ok(Value::Bool(!self.limits.contains_key(&key)))
    }

    fn retry(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?.to_string();
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        if self.limits.contains_key(&key) {
            self.tries.insert(agent_id, key);
        }
        Ok(Value::Null)
    }

    fn chosen(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?.to_string();
        let provider = text_field(input, "provider")?;
        let account = account_id(input)?;
        let model = text_field(input, "model")?;
        let covers_account = flag(input, "coversAccount")?;
        let key = limit_key(provider, account, model);
        if self.failed_matches(&key, provider, account, None, covers_account) && !self.limits.contains_key(&key) {
            self.tries.insert(agent_id, key);
        }
        Ok(Value::Null)
    }

    fn passes_over(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let provider = text_field(input, "provider")?;
        let account = account_id(input)?;
        let model = text_field(input, "model")?;
        let covers_account = flag(input, "coversAccount")?;
        let key = limit_key(provider, account, model);
        Ok(Value::Bool(self.failed_matches(&key, provider, account, Some(agent_id), covers_account)))
    }

    fn may_try(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        Ok(Value::Bool(self.tries.get(agent_id).is_some_and(|saved| saved.as_str() == key.as_str())))
    }

    fn try_started(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        self.consume_try(agent_id, &key);
        Ok(Value::Null)
    }

    fn is_limited(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        let limited = self.limits.contains_key(&key)
            || self.return_holds.get(&key).is_some_and(|hold| hold.spent);
        Ok(Value::Bool(limited))
    }

    fn return_pending(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        Ok(Value::Bool(self.return_holds.get(&key).is_some_and(|hold| !hold.spent)))
    }

    fn return_confirmed(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text_field(input, "provider")?;
        let account = account_id(input)?;
        let model = text_field(input, "model")?;
        let key = limit_key(provider, account, model);
        if self.seen.contains_key(&key) {
            return Ok(json!({"confirmed": true, "k": key, "hold": Value::Null}));
        }
        if self.return_holds.contains_key(&key) {
            return Ok(json!({"confirmed": false, "k": key, "hold": Value::Null}));
        }
        let hold_id = self.allocate_id();
        self.return_holds.insert(key.clone(), ReturnHold {
            spent: false,
            resets_at: None,
            timer: None,
            id: hold_id,
        });
        Ok(json!({"confirmed": false, "k": key, "hold": hold_id}))
    }

    fn failure_key(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        Ok(Value::String(key))
    }

    fn failure_reason(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        let agent = text_field(input, "agentId")?;
        let text = self.failures.get(&key).and_then(|failure| failure.reason.as_ref())
            .filter(|reason| reason.agent_id.as_str() == agent)
            .map(|reason| reason.text.clone());
        Ok(text.map_or(Value::Null, Value::String))
    }

    fn limited_agents(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agents = parse_agents(input)?;
        let mut rows = Vec::new();
        for agent in agents {
            let key = limit_key(&agent.provider, agent.account_id.as_deref(), &agent.model);
            if let Some(limit) = self.limits.get(&key) {
                rows.push(json!({"agentId": agent.id, "resetsAt": limit.resets_at}));
            }
        }
        Ok(Value::Array(rows))
    }

    fn limited_models(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let count = input.get("count").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
        let rows = self.limits.values().take(count).map(|limit| {
            let mut row = json!({"provider": limit.provider, "model": limit.model});
            if let Some(id) = limit.account_id.as_deref().filter(|id| !id.is_empty()) {
                row["providerAccountId"] = json!(id);
            }
            row
        }).collect();
        Ok(Value::Array(rows))
    }

    fn limit_reached(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text_field(input, "provider")?.to_string();
        let account = account_id(input)?.map(str::to_string);
        let model = text_field(input, "model")?.to_string();
        let now = number(input, "nowMs")?;
        let named_input = optional_number(input.get("resetsAt").ok_or_else(invalid)?)?;
        let agents = parse_agents(input)?;
        let key = limit_key(&provider, account.as_deref(), &model);
        let (dropped, mut cancelled) = self.cancel_return_hold(&key);
        let released_value = self.read_released.shift_remove(key.as_str()).and_then(|value| value.as_f64());
        let existing = self.limits.get(&key).map(|limit| {
            (limit.id, limit.resets_at, limit.reset_from_usage, limit.read_blind, limit.timer)
        });
        let (limit_id, previous_resets, from_usage, blind, old_timer) = match existing {
            Some(values) => values,
            None => {
                let id = self.allocate_id();
                self.limits.insert(key.clone(), Limit {
                    provider: provider.clone(),
                    account_id: account.clone(),
                    model: model.clone(),
                    resets_at: None,
                    reset_from_usage: false,
                    read_blind: false,
                    unannounced: false,
                    timer: None,
                    id,
                });
                (id, None, false, false, None)
            }
        };
        if let Some(old) = old_timer {
            cancelled.push(old);
        }
        let named = future_reset(named_input, now);
        let previous = future_reset(previous_resets, now);
        let reset = named.or(previous);
        let from_usage_next = named.is_none() && from_usage;
        let read_blind_next = reset.is_some()
            && (blind || (named.is_some() && future_reset(released_value, now).is_some()));
        self.seen.insert(key.clone(), true);
        let token = self.allocate_id();
        let delay = limit_delay(reset, read_blind_next, now);
        let held = match self.limits.get_mut(&key) {
            Some(limit) => {
                limit.resets_at = reset;
                limit.reset_from_usage = from_usage_next;
                limit.read_blind = read_blind_next;
                limit.timer = Some(token);
                held_agent_ids(limit, &agents)
            }
            None => Vec::new(),
        };
        Ok(json!({
            "k": key,
            "i": limit_id,
            "r": reset,
            "d": dropped,
            "x": cancelled,
            "t": {"k": token, "d": delay},
            "h": held,
        }))
    }

    fn limit_timer_fired(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let token = input.get("token").and_then(Value::as_u64).ok_or_else(invalid)?;
        let now = number(input, "nowMs")?;
        let snapshot = self.limits.get(key).map(|limit| {
            (limit.id, limit.timer, limit.resets_at, limit.reset_from_usage, limit.read_blind)
        });
        let Some((limit_id, saved_token, resets_at, reset_from_usage, read_blind)) = snapshot else {
            return Ok(json!({"release": false, "t": Value::Null, "i": Value::Null}));
        };
        if saved_token != Some(token) {
            return Ok(json!({"release": false, "t": Value::Null, "i": Value::Null}));
        }
        if let Some(limit) = self.limits.get_mut(key) {
            limit.timer = None;
        }
        if reset_elapsed(resets_at, now) {
            return Ok(json!({"release": true, "t": Value::Null, "i": Value::Null}));
        }
        if read_blind {
            let next_token = self.allocate_id();
            let delay = limit_delay(resets_at, read_blind, now);
            if let Some(limit) = self.limits.get_mut(key) {
                limit.timer = Some(next_token);
            }
            return Ok(json!({"release": false, "t": {"k": next_token, "d": delay}, "i": Value::Null}));
        }
        let known = resets_at;
        let named = if reset_from_usage { None } else { resets_at };
        Ok(json!({"release": false, "t": Value::Null, "i": limit_id, "known": known, "named": named}))
    }

    fn limit_read_reset_begin(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let limit_id = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
        let Some(limit) = self.limits.get(key) else { return Ok(Value::Null); };
        if limit.id != limit_id {
            return Ok(Value::Null);
        }
        let named = if limit.reset_from_usage { None } else { limit.resets_at };
        Ok(json!({
            "p": limit.provider,
            "a": limit.account_id,
            "m": limit.model,
            "n": named,
        }))
    }

    fn limit_read_reset_apply(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let limit_id = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
        let named = optional_number(input.get("named").ok_or_else(invalid)?)?;
        let now = number(input, "nowMs")?;
        let empty = Value::Null;
        let limits = input.get("limits").unwrap_or(&empty);
        let snapshot = self.limits.get(key).map(|limit| {
            (limit.id, limit.resets_at, limit.reset_from_usage, limit.read_blind, limit.timer)
        });
        let Some((id, resets_at, reset_from_usage, read_blind, timer)) = snapshot else {
            return Ok(json!({"s": "stale"}));
        };
        if id != limit_id {
            return Ok(json!({"s": "stale"}));
        }
        if resets_at.is_some() && !reset_from_usage && resets_at != named {
            return Ok(json!({"s": "resets"}));
        }
        if !usage_limits_have_window(limits) {
            return Ok(json!({"s": "no_windows"}));
        }
        let Some(computed) = usage_spent_window_reset(limits, now) else {
            return Ok(json!({"s": "no_reset"}));
        };
        let mut cancelled = Vec::new();
        if let Some(old) = timer {
            cancelled.push(old);
        }
        let token = self.allocate_id();
        if named.is_some() {
            let delay = limit_delay(resets_at, read_blind, now);
            if let Some(limit) = self.limits.get_mut(key) {
                limit.timer = Some(token);
            }
            return Ok(json!({
                "s": "named",
                "x": cancelled,
                "t": {"k": token, "d": delay},
                "c": false,
            }));
        }
        let changed = resets_at != Some(computed);
        let delay = limit_delay(Some(computed), read_blind, now);
        if let Some(limit) = self.limits.get_mut(key) {
            limit.resets_at = Some(computed);
            limit.reset_from_usage = true;
            limit.timer = Some(token);
        }
        Ok(json!({
            "s": "reset",
            "r": computed,
            "x": cancelled,
            "t": {"k": token, "d": delay},
            "c": changed,
        }))
    }

    fn limit_fire_settle(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?.to_string();
        let limit_id = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
        let known = optional_number(input.get("known").ok_or_else(invalid)?)?;
        let named = optional_number(input.get("named").ok_or_else(invalid)?)?;
        let status = text_field(input, "s")?;
        match status {
            "no_reset" | "no_windows" => {}
            _ => return Err(invalid()),
        }
        let now = number(input, "nowMs")?;
        let agents = parse_agents(input)?;
        let snapshot = self.limits.get(&key).map(|limit| (limit.id, limit.timer.is_some()));
        let Some((id, has_timer)) = snapshot else {
            return Ok(json!({"t": Value::Null, "l": Value::Null}));
        };
        if id != limit_id || has_timer {
            return Ok(json!({"t": Value::Null, "l": Value::Null}));
        }
        let should_release = status == "no_reset" || known.is_none();
        if !should_release {
            let snapshot = self.limits.get(&key).map(|limit| (limit.resets_at, limit.read_blind));
            let (resets_at, read_blind) = snapshot.unwrap_or((None, false));
            let token = self.allocate_id();
            let delay = limit_delay(resets_at, read_blind, now);
            if let Some(limit) = self.limits.get_mut(&key) {
                limit.timer = Some(token);
            }
            return Ok(json!({"t": {"k": token, "d": delay}, "l": Value::Null}));
        }
        if let Some(value) = named {
            self.read_released.insert(key.clone(), Value::from(value));
        }
        let released = self.release_limit(&key, false, &agents).unwrap_or(Value::Null);
        Ok(json!({"t": Value::Null, "l": released}))
    }

    fn failure_timer_fired(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let token = input.get("token").and_then(Value::as_u64).ok_or_else(invalid)?;
        let now = number(input, "nowMs")?;
        let snapshot = self.failures.get(key).map(|failure| (failure.timer, failure.ends_at));
        let Some((saved_token, ends_at)) = snapshot else {
            return Ok(json!({"t": Value::Null, "release": false}));
        };
        if saved_token != token {
            return Ok(json!({"t": Value::Null, "release": false}));
        }
        if ends_at > now {
            let next_token = self.allocate_id();
            let delay = failure_delay(ends_at, now);
            if let Some(failure) = self.failures.get_mut(key) {
                failure.timer = next_token;
            }
            return Ok(json!({"t": {"k": next_token, "d": delay}, "release": false}));
        }
        Ok(json!({"t": Value::Null, "release": true}))
    }

    fn returning_agents(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let match_kind = text_field(input, "match")?;
        let provider = text_field(input, "provider")?;
        let agents = parse_agents(input)?;
        let mut ids = Vec::new();
        match match_kind {
            "model" => {
                let model = text_field(input, "model")?;
                for agent in &agents {
                    if agent.return_provider.as_deref() == Some(provider)
                        && agent.return_model.as_deref() == Some(model)
                    {
                        ids.push(Value::String(agent.id.clone()));
                    }
                }
            }
            "account" => {
                let account = optional_text(input, "accountId")?;
                for agent in &agents {
                    if agent.return_provider.as_deref() == Some(provider)
                        && agent.return_account_id.as_deref() == account.as_deref()
                    {
                        ids.push(Value::String(agent.id.clone()));
                    }
                }
            }
            _ => return Err(invalid()),
        }
        Ok(Value::Array(ids))
    }

    fn limit_completed(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text_field(input, "provider")?;
        let account = account_id(input)?;
        let model = text_field(input, "model")?;
        let key = limit_key(provider, account, model);
        self.seen.insert(key.clone(), true);
        self.read_released.shift_remove(key.as_str());
        self.refusals.remove(key.as_str());
        let (dropped, cancelled) = self.cancel_return_hold(&key);
        Ok(json!({"k": key, "d": dropped, "x": cancelled}))
    }

    fn clear_announced_if_unused(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text_field(input, "provider")?;
        if !self.limits.values().any(|limit| limit.provider.as_str() == provider) {
            self.announced.shift_remove(provider);
        }
        Ok(Value::Null)
    }

    fn account_reset_hold_keys(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text_field(input, "provider")?;
        let account = account_id(input)?;
        let prefix = limit_key(provider, account, "");
        self.read_released.retain(|key, _| !key.starts_with(prefix.as_str()));
        let keys: Vec<String> = self.return_holds.keys()
            .filter(|key| key.starts_with(prefix.as_str()))
            .cloned()
            .collect();
        let rows = keys.into_iter().map(|key| {
            let model = key.strip_prefix(prefix.as_str()).unwrap_or("").to_string();
            json!({"k": key, "m": model})
        }).collect();
        Ok(Value::Array(rows))
    }

    fn forget_return_hold(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        self.seen.insert(key.to_string(), true);
        let (forgotten, cancelled) = self.cancel_return_hold(key);
        Ok(json!({"forgotten": forgotten, "x": cancelled}))
    }

    fn account_reset_limit_keys(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text_field(input, "provider")?;
        let account = account_id(input)?;
        let keys = self.limits.iter()
            .filter(|(_, limit)| {
                limit.provider.as_str() == provider && limit.account_id.as_deref() == account
            })
            .map(|(key, _)| Value::String(key.clone()))
            .collect();
        Ok(Value::Array(keys))
    }

    fn return_confirm_begin(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let hold_id = input.get("holdId").and_then(Value::as_u64).ok_or_else(invalid)?;
        if let Some(hold) = self.return_holds.get_mut(key) && hold.id == hold_id {
            hold.timer = None;
        }
        Ok(Value::Null)
    }

    fn return_confirm_result(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?.to_string();
        let hold_id = input.get("holdId").and_then(Value::as_u64).ok_or_else(invalid)?;
        let now = number(input, "nowMs")?;
        let empty = Value::Null;
        let limits = input.get("limits").unwrap_or(&empty);
        let snapshot = self.return_holds.get(&key).map(|hold| (hold.id, hold.spent, hold.resets_at, hold.timer));
        let Some((id, spent, held_resets_at, timer)) = snapshot else {
            return Ok(json!({"stale": true}));
        };
        if id != hold_id {
            return Ok(json!({"stale": true}));
        }
        let resets_at = if usage_limits_have_window(limits) {
            usage_spent_window_reset(limits, now)
        } else {
            held_resets_at
        };
        if let Some(reset) = resets_at && !reset_elapsed(Some(reset), now) {
            let waited = !spent;
            let token = self.allocate_id();
            let delay = return_delay(reset, now);
            if let Some(hold) = self.return_holds.get_mut(&key) {
                hold.spent = true;
                hold.resets_at = Some(reset);
                hold.timer = Some(token);
            }
            return Ok(json!({
                "t": {"k": token, "d": delay},
                "waited": waited,
                "x": [],
            }));
        }
        let mut cancelled = Vec::new();
        if let Some(old) = timer {
            cancelled.push(old);
        }
        self.return_holds.shift_remove(&key);
        self.seen.insert(key, true);
        Ok(json!({"x": cancelled}))
    }

    fn announce_held_target(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = limit_key(text_field(input, "provider")?, account_id(input)?, text_field(input, "model")?);
        match self.limits.get(&key) {
            Some(limit) if limit.unannounced => Ok(json!({"k": key, "i": limit.id})),
            _ => Ok(Value::Null),
        }
    }

    fn announce_prepare(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let limit_id = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
        let agents = parse_agents(input)?;
        let Some(limit) = self.limits.get(key) else { return Ok(Value::Null); };
        if limit.id != limit_id {
            return Ok(Value::Null);
        }
        if self.announced.contains_key(limit.provider.as_str()) {
            return Ok(Value::Null);
        }
        let held = held_agent_ids(limit, &agents);
        Ok(json!({"h": held, "provider": limit.provider, "r": limit.resets_at}))
    }

    fn announce_commit(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = text_field(input, "key")?;
        let limit_id = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
        let agent_id = text_field(input, "agentId")?;
        let waiting: Vec<String> = input.get("waiting").and_then(Value::as_array).ok_or_else(invalid)?
            .iter()
            .map(|value| value.as_str().ok_or_else(invalid).map(str::to_string))
            .collect::<Result<_, _>>()?;
        let provider = text_field(input, "provider")?;
        let resets_at = optional_number(input.get("resetsAt").ok_or_else(invalid)?)?;
        let shown = waiting.iter()
            .find(|id| id.as_str() == agent_id)
            .cloned()
            .or_else(|| waiting.first().cloned());
        if let Some(limit) = self.limits.get_mut(key) && limit.id == limit_id {
            limit.unannounced = shown.is_none();
        }
        let Some(shown_id) = shown else { return Ok(Value::Null); };
        self.announced.insert(provider.to_string(), true);
        Ok(json!({
            "type": "usage-limit-reached",
            "agentId": shown_id,
            "provider": provider,
            "resetsAt": resets_at,
            "agentCount": waiting.len(),
        }))
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "usageLimitGate.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, GateState::default());
        return value_result(json!({ "instance": instance }));
    }
    if op == "usageLimitGate.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "usageLimitGate.clear" => {
            *state = GateState::default();
            Value::Null
        }
        "usageLimitGate.failed" => {
            let record = state.record_failure(input, optional_text(input, "reason")?, false)?;
            json!({"key": record.key, "delayMs": record.delay_ms})
        }
        "usageLimitGate.failureCheck" => state.failure_check(input)?,
        "usageLimitGate.backupWaitEnd" => state.backup_wait(input)?,
        "usageLimitGate.recoverAccount" => state.recover_account(input)?,
        "usageLimitGate.releaseFailure" => state.release_failure(input)?,
        "usageLimitGate.reached" => state.reached(input)?,
        "usageLimitGate.completed" => {
            let key = text_field(input, "key")?;
            state.seen.insert(key.to_owned(), true);
            state.read_released.shift_remove(key);
            state.refusals.remove(key);
            Value::Null
        }
        "usageLimitGate.failureDelay" => {
            let key = text_field(input, "key")?;
            let now = number(input, "nowMs")?;
            match state.failures.get(key) {
                Some(failure) if failure.ends_at > now => Value::from(failure_delay(failure.ends_at, now)),
                _ => Value::Null,
            }
        }
        "usageLimitGate.failedModels" => {
            let count = input.get("count").and_then(Value::as_u64).ok_or_else(invalid)?;
            Value::Array(state.failures.values().take(count as usize).map(|failure| {
                let mut row = json!({"provider": failure.provider, "model": failure.model});
                if let Some(id) = failure.account_id.as_ref().filter(|id| !id.is_empty()) {
                    row["providerAccountId"] = json!(id);
                }
                row
            }).collect())
        }
        "usageLimitGate.md" => state.may_drain(input)?,
        "usageLimitGate.rt" => state.retry(input)?,
        "usageLimitGate.ch" => state.chosen(input)?,
        "usageLimitGate.po" => state.passes_over(input)?,
        "usageLimitGate.mt" => state.may_try(input)?,
        "usageLimitGate.ts" => state.try_started(input)?,
        "usageLimitGate.il" => state.is_limited(input)?,
        "usageLimitGate.rp" => state.return_pending(input)?,
        "usageLimitGate.rc" => state.return_confirmed(input)?,
        "usageLimitGate.fk" => state.failure_key(input)?,
        "usageLimitGate.fr" => state.failure_reason(input)?,
        "usageLimitGate.rf" => {
            let record = state.record_failure(input, optional_text(input, "reason")?, true)?;
            json!({
                "k": record.key,
                "d": record.dropped,
                "x": record.cancelled,
                "t": {"k": record.timer, "d": record.delay_ms},
            })
        }
        "usageLimitGate.la" => state.limited_agents(input)?,
        "usageLimitGate.lm" => state.limited_models(input)?,
        "usageLimitGate.lr" => state.limit_reached(input)?,
        "usageLimitGate.ltf" => state.limit_timer_fired(input)?,
        "usageLimitGate.lrrb" => state.limit_read_reset_begin(input)?,
        "usageLimitGate.lrra" => state.limit_read_reset_apply(input)?,
        "usageLimitGate.lfs" => state.limit_fire_settle(input)?,
        "usageLimitGate.rl" => {
            let key = text_field(input, "key")?;
            let reset = flag(input, "reset")?;
            let agents = parse_agents(input)?;
            state.release_limit(key, reset, &agents).unwrap_or(Value::Null)
        }
        "usageLimitGate.ftf" => state.failure_timer_fired(input)?,
        "usageLimitGate.hft" => {
            Value::Bool(state.failures.contains_key(text_field(input, "key")?))
        }
        "usageLimitGate.frl" => state.failure_release(input)?,
        "usageLimitGate.ra" => state.returning_agents(input)?,
        "usageLimitGate.lc" => state.limit_completed(input)?,
        "usageLimitGate.caiu" => state.clear_announced_if_unused(input)?,
        "usageLimitGate.arhk" => state.account_reset_hold_keys(input)?,
        "usageLimitGate.frh" => state.forget_return_hold(input)?,
        "usageLimitGate.arlk" => state.account_reset_limit_keys(input)?,
        "usageLimitGate.rcb" => state.return_confirm_begin(input)?,
        "usageLimitGate.rcr" => state.return_confirm_result(input)?,
        "usageLimitGate.aht" => state.announce_held_target(input)?,
        "usageLimitGate.ap" => state.announce_prepare(input)?,
        "usageLimitGate.ac" => state.announce_commit(input)?,
        "usageLimitGate.swr" => {
            let empty = Value::Null;
            let limits = input.get("limits").unwrap_or(&empty);
            let now = number(input, "nowMs")?;
            usage_spent_window_reset(limits, now).map_or(Value::Null, Value::from)
        }
        "usageLimitGate.triesSet" => {
            state.tries.insert(
                text_field(input, "agentId")?.to_string(),
                text_field(input, "key")?.to_string(),
            );
            Value::Null
        }
        "usageLimitGate.triesGet" => state
            .tries
            .get(text_field(input, "agentId")?)
            .map_or(Value::Null, |key| Value::String(key.clone())),
        "usageLimitGate.triesDelete" => {
            state.tries.shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "usageLimitGate.triesDeleteIfEquals" => {
            let agent_id = text_field(input, "agentId")?;
            let key = text_field(input, "key")?;
            state.consume_try(agent_id, key);
            Value::Null
        }
        "usageLimitGate.triesDeleteMatchingValue" => {
            let key = text_field(input, "key")?;
            state.tries.retain(|_, try_key| try_key != key);
            Value::Null
        }
        "usageLimitGate.triesEntries" => Value::Array(
            state
                .tries
                .iter()
                .map(|(agent_id, key)| json!([agent_id, key]))
                .collect(),
        ),
        "usageLimitGate.triesClear" => {
            state.tries.clear();
            Value::Null
        }
        "usageLimitGate.readReleasedGet" => state
            .read_released
            .get(text_field(input, "key")?)
            .cloned()
            .unwrap_or(Value::Null),
        "usageLimitGate.readReleasedSet" => {
            let value = input.get("value").ok_or_else(invalid)?;
            if !value.is_number() {
                return Err(invalid());
            }
            state
                .read_released
                .insert(text_field(input, "key")?.to_string(), value.clone());
            Value::Null
        }
        "usageLimitGate.readReleasedDelete" => {
            state.read_released.shift_remove(text_field(input, "key")?);
            Value::Null
        }
        "usageLimitGate.readReleasedDeleteStarting" => {
            let prefix = text_field(input, "prefix")?;
            state
                .read_released
                .retain(|key, _| !key.starts_with(prefix));
            Value::Null
        }
        "usageLimitGate.readReleasedClear" => {
            state.read_released.clear();
            Value::Null
        }
        "usageLimitGate.seenHas" => {
            Value::Bool(state.seen.contains_key(text_field(input, "key")?))
        }
        "usageLimitGate.seenAdd" => {
            state.seen.insert(text_field(input, "key")?.to_string(), true);
            Value::Null
        }
        "usageLimitGate.seenClear" => {
            state.seen.clear();
            Value::Null
        }
        "usageLimitGate.announcedHas" => Value::Bool(
            state.announced.contains_key(text_field(input, "provider")?),
        ),
        "usageLimitGate.announcedAdd" => {
            state
                .announced
                .insert(text_field(input, "provider")?.to_string(), true);
            Value::Null
        }
        "usageLimitGate.announcedDelete" => {
            state
                .announced
                .shift_remove(text_field(input, "provider")?);
            Value::Null
        }
        "usageLimitGate.announcedClear" => {
            state.announced.clear();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
