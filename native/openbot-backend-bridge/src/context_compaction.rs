use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const MAX_FAILURES: u32 = 2;
const MAX_INEFFECTIVE: u32 = 2;
const MAX_REPEATS: u32 = 2;
const RETRY_SHARE: f64 = 0.5;
const CHARACTERS_PER_TOKEN: f64 = 4.0;
const COMPACTION_THRESHOLD: f64 = 0.8;
const AGENT_LIST_LIMIT_WITHOUT_LARGE_LISTS: f64 = 100.0;
const AGENT_TASKS_LIMIT: f64 = 50.0;

static INSTANCES: LazyLock<Mutex<HashMap<u64, CompactionState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, CompactionState>>, String> {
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

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn f64_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn optional_f64(input: &Map<String, Value>, key: &str) -> Option<f64> {
    input.get(key).and_then(Value::as_f64)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn number_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    f64_field(input, key)
}

fn finite_value(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn simple_action(kind: &str) -> Value {
    Value::Array(vec![Value::String(kind.to_string())])
}

fn error_action(code: &str, key: &str, percent: Option<f64>) -> Value {
    Value::Array(vec![
        Value::String("e".to_string()),
        Value::String(code.to_string()),
        Value::String(key.to_string()),
        percent.map_or(Value::Null, finite_value),
    ])
}

fn log_action(kind: &str, message: &str, fields: Value) -> Value {
    Value::Array(vec![
        Value::String(kind.to_string()),
        Value::String(message.to_string()),
        fields,
        Value::Null,
    ])
}

fn warn_action(message: &str, fields: Value) -> Value {
    log_action("w", message, fields)
}

fn info_action(message: &str, fields: Value) -> Value {
    log_action("i", message, fields)
}

fn report_action(report: Report) -> Value {
    Value::Array(vec![
        Value::String("r".to_string()),
        report.to_value(),
    ])
}

fn mode_compacts_on_request(mode: Option<&str>) -> bool {
    matches!(mode, Some("events" | "request" | "handoff"))
}

fn mode_compacts_in_session(mode: Option<&str>, compacts_on_demand: bool) -> bool {
    matches!(mode, Some("events" | "request")) || (mode == Some("native") && compacts_on_demand)
}

fn mode_compacts_when_asked(mode: Option<&str>, compacts_on_demand: bool, has_reason: bool) -> bool {
    matches!(mode, Some("events" | "request" | "handoff")) || (has_reason && compacts_on_demand)
}

#[derive(Clone, PartialEq)]
struct Usage {
    used_tokens: f64,
    window_tokens: f64,
    native_managed: bool,
    auto_compact_at: Option<f64>,
    estimated: bool,
    categories: Option<Vec<Value>>,
}

impl Usage {
    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("usedTokens".to_string(), finite_value(self.used_tokens));
        map.insert("windowTokens".to_string(), finite_value(self.window_tokens));
        map.insert("nativeManaged".to_string(), Value::Bool(self.native_managed));
        map.insert(
            "autoCompactAt".to_string(),
            self.auto_compact_at.map_or(Value::Null, finite_value),
        );
        map.insert("estimated".to_string(), Value::Bool(self.estimated));
        if let Some(categories) = &self.categories {
            map.insert("categories".to_string(), Value::Array(categories.clone()));
        }
        Value::Object(map)
    }
}

#[derive(Clone)]
struct Compaction {
    id: String,
    started_at: f64,
    status: String,
    before_tokens: Option<f64>,
    after_tokens: Option<f64>,
    expected_ms: Option<f64>,
    reason: Option<String>,
}

impl Compaction {
    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".to_string(), Value::String(self.id.clone()));
        map.insert("startedAt".to_string(), finite_value(self.started_at));
        map.insert("status".to_string(), Value::String(self.status.clone()));
        if let Some(before) = self.before_tokens {
            map.insert("beforeTokens".to_string(), finite_value(before));
        }
        if let Some(after) = self.after_tokens {
            map.insert("afterTokens".to_string(), finite_value(after));
        }
        if let Some(expected) = self.expected_ms {
            map.insert("expectedMs".to_string(), finite_value(expected));
        }
        if let Some(reason) = &self.reason {
            map.insert("reason".to_string(), Value::String(reason.clone()));
        }
        Value::Object(map)
    }
}

fn parse_compaction(value: &Value) -> Option<Compaction> {
    let record = value.as_object()?;
    Some(Compaction {
        id: record.get("id")?.as_str()?.to_string(),
        started_at: record.get("startedAt")?.as_f64()?,
        status: record.get("status")?.as_str()?.to_string(),
        before_tokens: record.get("beforeTokens").and_then(Value::as_f64),
        after_tokens: record.get("afterTokens").and_then(Value::as_f64),
        expected_ms: record.get("expectedMs").and_then(Value::as_f64),
        reason: record.get("reason").and_then(Value::as_str).map(str::to_string),
    })
}

#[derive(Clone, Default)]
struct Display {
    usage: Option<Usage>,
    compaction: Option<Compaction>,
}

impl Display {
    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "usage".to_string(),
            self.usage.as_ref().map_or(Value::Null, Usage::to_value),
        );
        map.insert(
            "compaction".to_string(),
            self.compaction.as_ref().map_or(Value::Null, Compaction::to_value),
        );
        Value::Object(map)
    }
}

#[derive(Clone)]
struct Trigger {
    trigger: String,
    started_at: Option<f64>,
}

#[derive(Clone)]
struct Report {
    trigger: String,
    status: String,
    before_tokens: Option<f64>,
    after_tokens: Option<f64>,
    window_tokens: Option<f64>,
    duration_ms: Option<f64>,
}

impl Report {
    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("trigger".to_string(), Value::String(self.trigger.clone()));
        map.insert("status".to_string(), Value::String(self.status.clone()));
        map.insert(
            "beforeTokens".to_string(),
            self.before_tokens.map_or(Value::Null, finite_value),
        );
        map.insert(
            "afterTokens".to_string(),
            self.after_tokens.map_or(Value::Null, finite_value),
        );
        map.insert(
            "windowTokens".to_string(),
            self.window_tokens.map_or(Value::Null, finite_value),
        );
        map.insert(
            "durationMs".to_string(),
            self.duration_ms.map_or(Value::Null, finite_value),
        );
        Value::Object(map)
    }
}

#[derive(Clone)]
struct Hold {
    agent_id: String,
    client: Option<u64>,
    turn_id: Option<String>,
    token: u64,
}

#[derive(Clone)]
struct Refusal {
    agent_id: String,
    client: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Requested,
    Running,
    Stopping,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Requested => "requested",
            Phase::Running => "running",
            Phase::Stopping => "stopping",
        }
    }
}

#[derive(Clone)]
struct Budget {
    used_tokens: f64,
    context_window: f64,
    compaction_window: f64,
    pending: bool,
    phase: Phase,
    compaction_turn_id: Option<String>,
    last_compacted_tokens: Option<f64>,
    ineffective_compactions: u32,
    failed_compactions: u32,
    awaiting_usage: bool,
    compaction_result_tokens: Option<f64>,
    repeated_compactions: u32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            used_tokens: 0.0,
            context_window: 1.0,
            compaction_window: 1.0,
            pending: false,
            phase: Phase::Idle,
            compaction_turn_id: None,
            last_compacted_tokens: None,
            ineffective_compactions: 0,
            failed_compactions: 0,
            awaiting_usage: false,
            compaction_result_tokens: None,
            repeated_compactions: 0,
        }
    }
}

#[derive(Default)]
struct Decision {
    allowed: bool,
    notify: bool,
    percent: Option<f64>,
    estimated_percent: Option<f64>,
}

impl Budget {
    fn stopped(&self) -> bool {
        self.failed_compactions >= MAX_FAILURES || self.ineffective_compactions >= MAX_INEFFECTIVE
    }

    fn growth(&self) -> f64 {
        (self.compaction_window * 0.05).floor().max(1024.0)
    }

    fn share(&self) -> f64 {
        self.used_tokens / self.compaction_window
    }

    fn usage(&mut self, threshold: f64, after: bool, decision: &mut Decision) {
        let share = self.share();
        let ineffective_share = threshold - 0.1;
        self.awaiting_usage = false;
        if after {
            self.compaction_result_tokens = Some(self.used_tokens);
            if share >= ineffective_share {
                self.ineffective_compactions = self.ineffective_compactions.saturating_add(1);
                decision.percent = Some((share * 100.0).round());
                decision.notify = self.ineffective_compactions == MAX_INEFFECTIVE;
            }
        }
        if share < ineffective_share {
            self.ineffective_compactions = 0;
        }
        if share < threshold {
            self.pending = false;
            self.last_compacted_tokens = None;
            self.failed_compactions = 0;
        } else if self.stopped() {
            self.pending = false;
        } else if self.phase == Phase::Idle
            && self
                .last_compacted_tokens
                .is_none_or(|last| self.used_tokens >= last + self.growth())
        {
            self.pending = true;
        }
    }

    fn apply_usage(
        &mut self,
        used_tokens: f64,
        context_window: f64,
        size: Option<f64>,
        awaiting_post: bool,
        threshold: f64,
        decision: &mut Decision,
    ) -> bool {
        if !used_tokens.is_finite() || !context_window.is_finite() || used_tokens < 0.0 || context_window <= 0.0 {
            return false;
        }
        let compaction_window = match size {
            Some(size) => (size / threshold).ceil().min(context_window),
            None => context_window,
        };
        if !compaction_window.is_finite() || compaction_window <= 0.0 {
            return false;
        }
        self.used_tokens = used_tokens;
        self.context_window = context_window;
        self.compaction_window = compaction_window;
        self.usage(threshold, self.awaiting_usage || awaiting_post, decision);
        true
    }

    fn retry(&mut self, decision: &mut Decision) {
        decision.allowed = self.compaction_window > 1.0
            && self.share() >= RETRY_SHARE
            && !self.stopped()
            && !self.awaiting_usage;
        if decision.allowed && self.phase == Phase::Idle {
            self.pending = true;
        }
    }

    fn input(&mut self, characters: f64, threshold: f64, decision: &mut Decision) {
        let estimated = self.used_tokens + (characters / CHARACTERS_PER_TOKEN).ceil();
        if !self.pending
            && self.phase == Phase::Idle
            && self.compaction_window > 1.0
            && !self.stopped()
            && self.last_compacted_tokens.is_none_or(|last| self.used_tokens > last)
            && estimated / self.compaction_window >= threshold
        {
            self.pending = true;
            decision.percent = Some((self.share() * 100.0).round());
            decision.estimated_percent = Some((estimated / self.compaction_window * 100.0).round());
        }
    }

    fn repeat(&mut self, decision: &mut Decision) {
        if self.compaction_window > 1.0 {
            if let Some(previous) = self.compaction_result_tokens.take() {
                if self.used_tokens - previous >= self.growth() {
                    self.repeated_compactions = 0;
                } else {
                    self.repeated_compactions = self.repeated_compactions.saturating_add(1);
                    decision.percent = Some((self.used_tokens / self.context_window * 100.0).round());
                    decision.allowed = self.repeated_compactions >= MAX_REPEATS;
                }
            }
        }
    }

    fn failure(&mut self, decision: &mut Decision) {
        self.failed_compactions = self.failed_compactions.saturating_add(1);
        decision.notify = self.failed_compactions == MAX_FAILURES;
        if self.stopped() {
            self.pending = false;
        }
    }

    fn reserve(&mut self, manual: bool, decision: &mut Decision) {
        decision.allowed = self.phase == Phase::Idle && (manual || (self.pending && !self.stopped()));
        if decision.allowed {
            self.phase = Phase::Requested;
        }
    }

    fn claim(&mut self, turn_id: &str, decision: &mut Decision) {
        decision.allowed = self.phase == Phase::Requested;
        if decision.allowed {
            self.phase = Phase::Running;
            self.compaction_turn_id = Some(turn_id.to_string());
        }
    }

    fn mark_compacted(&mut self) {
        self.pending = false;
        self.last_compacted_tokens = Some(self.used_tokens);
        self.awaiting_usage = true;
    }

    fn remember_usage(&mut self) {
        self.last_compacted_tokens = Some(self.used_tokens);
    }

    fn timeout(&mut self, decision: &mut Decision) {
        self.last_compacted_tokens = Some(self.used_tokens);
        decision.allowed = self.phase == Phase::Running
            && matches!(self.compaction_turn_id.as_deref(), Some(id) if !id.is_empty());
        if decision.allowed {
            self.phase = Phase::Stopping;
        }
    }

    fn finish(&mut self, completed: bool, decision: &mut Decision) {
        if completed {
            self.failed_compactions = 0;
        } else {
            self.last_compacted_tokens = Some(self.used_tokens);
            decision.notify = self.phase != Phase::Stopping;
        }
    }

    fn release(&mut self) {
        self.pending = false;
        self.phase = Phase::Idle;
        self.compaction_turn_id = None;
    }

    fn handoff(&mut self, compacted_tokens: Option<f64>) {
        let ineffective_compactions = self.ineffective_compactions;
        *self = Self {
            last_compacted_tokens: compacted_tokens,
            ineffective_compactions,
            awaiting_usage: true,
            ..Self::default()
        };
    }
}

#[derive(Clone)]
struct BudgetEntry {
    token: u64,
    budget: Budget,
}

struct ObservePlan {
    reports: Vec<Report>,
    changed: bool,
    compacted: bool,
}

impl ObservePlan {
    fn empty() -> Self {
        Self {
            reports: Vec::new(),
            changed: false,
            compacted: false,
        }
    }

    fn into_actions(self) -> Vec<Value> {
        let mut actions = Vec::new();
        for report in self.reports {
            actions.push(report_action(report));
        }
        if self.changed {
            actions.push(simple_action("c"));
        }
        if self.compacted {
            actions.push(simple_action("p"));
        }
        actions
    }
}

struct CompactionState {
    awaiting_post_compaction: IndexMap<String, bool>,
    estimating: IndexMap<String, bool>,
    durations: IndexMap<String, f64>,
    deadlines: IndexMap<String, f64>,
    retried_threads: IndexMap<String, bool>,
    budgets: IndexMap<String, BudgetEntry>,
    display: IndexMap<String, Display>,
    usage_while_compacting: IndexMap<String, Usage>,
    compacting: IndexMap<String, Hold>,
    refusals: IndexMap<String, Refusal>,
    triggers: IndexMap<String, Trigger>,
    pending_reports: IndexMap<String, Report>,
    reasons: IndexMap<String, String>,
    next_token: u64,
}

impl CompactionState {
    fn new() -> Self {
        Self {
            awaiting_post_compaction: IndexMap::new(),
            estimating: IndexMap::new(),
            durations: IndexMap::new(),
            deadlines: IndexMap::new(),
            retried_threads: IndexMap::new(),
            budgets: IndexMap::new(),
            display: IndexMap::new(),
            usage_while_compacting: IndexMap::new(),
            compacting: IndexMap::new(),
            refusals: IndexMap::new(),
            triggers: IndexMap::new(),
            pending_reports: IndexMap::new(),
            reasons: IndexMap::new(),
            next_token: 1,
        }
    }

    fn fresh_token(&mut self) -> u64 {
        let token = self.next_token;
        self.next_token = self.next_token.saturating_add(1);
        token
    }

    fn send_pending_report(&mut self, thread_id: &str, after_tokens: Option<f64>, out: &mut Vec<Report>) {
        let Some(report) = self.pending_reports.shift_remove(thread_id) else {
            return;
        };
        let report = match after_tokens {
            Some(tokens) => Report {
                after_tokens: Some(tokens),
                ..report
            },
            None => report,
        };
        out.push(report);
    }

    fn finish_report(
        &mut self,
        thread_id: &str,
        compaction: &Compaction,
        window_tokens: Option<f64>,
        now_ms: f64,
        out: &mut Vec<Report>,
    ) {
        let Some(started) = self.triggers.shift_remove(thread_id) else {
            return;
        };
        if compaction.status == "running" {
            return;
        }
        self.send_pending_report(thread_id, None, out);
        let report = Report {
            trigger: started.trigger,
            status: compaction.status.clone(),
            before_tokens: compaction.before_tokens,
            after_tokens: compaction.after_tokens,
            window_tokens,
            duration_ms: started.started_at.map(|started_at| (now_ms - started_at).max(0.0)),
        };
        if self.awaiting_post_compaction.contains_key(thread_id) {
            self.pending_reports.insert(thread_id.to_string(), report);
        } else {
            out.push(report);
        }
    }

    fn observe_compaction(
        &mut self,
        thread_id: &str,
        status: &str,
        token_comparison: &str,
        now_ms: f64,
        compaction_id: &str,
    ) -> Option<ObservePlan> {
        let mut display = self.display.get(thread_id).cloned().unwrap_or_default();
        if status == "running"
            && display
                .compaction
                .as_ref()
                .is_some_and(|compaction| compaction.status == "running")
        {
            return None;
        }
        if status != "completed" {
            self.usage_while_compacting.shift_remove(thread_id);
        }
        let previous = if status == "running" {
            display
                .compaction
                .as_ref()
                .filter(|compaction| compaction.status == "running")
                .cloned()
        } else {
            display.compaction.clone()
        };
        let started_at = previous.as_ref().map_or(now_ms, |compaction| compaction.started_at);
        let previous_running = previous.as_ref().is_some_and(|compaction| compaction.status == "running");
        if (status == "running" || !previous_running) && !self.triggers.contains_key(thread_id) {
            self.triggers.insert(
                thread_id.to_string(),
                Trigger {
                    trigger: "provider".to_string(),
                    started_at: if status == "running" { Some(now_ms) } else { None },
                },
            );
        }
        let duration = self.durations.get(thread_id).copied();
        let expected_ms = match &previous {
            Some(compaction) => compaction.expected_ms.or(duration),
            None => duration,
        };
        let reason = match &previous {
            Some(compaction) => compaction.reason.clone(),
            None => self.reasons.get(thread_id).cloned(),
        };
        let before = match &previous {
            Some(compaction) => compaction.before_tokens,
            None => display.usage.as_ref().map(|usage| usage.used_tokens),
        };
        let mut before_tokens = previous.as_ref().and_then(|compaction| compaction.before_tokens);
        let mut after_tokens = previous.as_ref().and_then(|compaction| compaction.after_tokens);
        if token_comparison == "none" {
            before_tokens = None;
            after_tokens = None;
        } else if let Some(before) = before {
            before_tokens = Some(before);
        }
        let compaction = Compaction {
            id: previous
                .as_ref()
                .map_or_else(|| compaction_id.to_string(), |compaction| compaction.id.clone()),
            started_at,
            status: status.to_string(),
            before_tokens,
            after_tokens,
            expected_ms,
            reason,
        };
        display.compaction = Some(compaction.clone());
        self.awaiting_post_compaction.shift_remove(thread_id);
        if token_comparison == "context" && status == "running" {
            self.estimating.insert(thread_id.to_string(), true);
        } else {
            self.estimating.shift_remove(thread_id);
        }
        if token_comparison == "context" && status == "completed" && compaction.after_tokens.is_none() {
            self.awaiting_post_compaction.insert(thread_id.to_string(), true);
        }
        if status == "completed" && previous_running {
            let elapsed = (now_ms - started_at).max(1.0);
            self.durations.insert(thread_id.to_string(), elapsed);
        }
        let mut reports = Vec::new();
        if status != "running" {
            let window_tokens = display.usage.as_ref().map(|usage| usage.window_tokens);
            self.finish_report(thread_id, &compaction, window_tokens, now_ms, &mut reports);
        }
        self.display.insert(thread_id.to_string(), display);
        Some(ObservePlan {
            reports,
            changed: true,
            compacted: status == "completed",
        })
    }

    fn apply_usage_observation(&mut self, thread_id: &str, usage: &Usage) -> Vec<Value> {
        let mut display = self.display.get(thread_id).cloned().unwrap_or_default();
        let previous = display.usage.clone();
        display.usage = Some(usage.clone());
        if display
            .compaction
            .as_ref()
            .is_some_and(|compaction| compaction.status == "running")
        {
            self.usage_while_compacting.insert(thread_id.to_string(), usage.clone());
        }
        let after = if display
            .compaction
            .as_ref()
            .is_some_and(|compaction| compaction.status == "completed")
        {
            self.awaiting_post_compaction.shift_remove(thread_id).is_some()
        } else {
            false
        };
        if after {
            if let Some(compaction) = display.compaction.as_mut() {
                compaction.after_tokens = Some(usage.used_tokens);
            }
        }
        let mut reports = Vec::new();
        if after {
            self.send_pending_report(thread_id, Some(usage.used_tokens), &mut reports);
        }
        let changed = after || previous.as_ref() != Some(usage);
        self.display.insert(thread_id.to_string(), display);
        let mut actions = Vec::new();
        for report in reports {
            actions.push(report_action(report));
        }
        if changed {
            actions.push(simple_action("s"));
        }
        actions
    }

    fn observe_usage_state(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let (Some(used_tokens), Some(window_tokens)) = (
            input.get("usedTokens").and_then(Value::as_f64),
            input.get("windowTokens").and_then(Value::as_f64),
        ) else {
            return Ok(Value::Array(Vec::new()));
        };
        if !used_tokens.is_finite()
            || used_tokens < 0.0
            || !window_tokens.is_finite()
            || window_tokens <= 0.0
        {
            return Ok(Value::Array(Vec::new()));
        }
        let native_managed = input.get("nativeManaged").and_then(Value::as_bool).unwrap_or(false);
        let auto_compact_at = optional_f64(input, "autoCompactAt");
        let estimated = input.get("estimated").and_then(Value::as_bool).unwrap_or(false);
        let categories = match input.get("categories") {
            Some(Value::Array(items)) => Some(items.clone()),
            _ => None,
        };
        let usage = Usage {
            used_tokens,
            window_tokens,
            native_managed,
            auto_compact_at,
            estimated,
            categories,
        };
        Ok(Value::Array(self.apply_usage_observation(thread_id, &usage)))
    }

    fn replay_usage(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let Some(usage) = self.usage_while_compacting.shift_remove(thread_id) else {
            return Ok(Value::Array(Vec::new()));
        };
        Ok(Value::Array(self.apply_usage_observation(thread_id, &usage)))
    }

    fn release(&mut self, agent_id: &str, thread_id: &str) {
        self.deadlines.shift_remove(thread_id);
        self.retried_threads.shift_remove(thread_id);
        self.reasons.shift_remove(thread_id);
        if let Some(entry) = self.budgets.get_mut(thread_id) {
            entry.budget.release();
        }
        if self
            .compacting
            .get(thread_id)
            .is_some_and(|hold| hold.agent_id == agent_id)
        {
            self.compacting.shift_remove(thread_id);
        }
    }

    fn observe_plan_or_empty(
        &mut self,
        thread_id: &str,
        status: &str,
        now_ms: f64,
        compaction_id: &str,
    ) -> ObservePlan {
        self.observe_compaction(thread_id, status, "context", now_ms, compaction_id)
            .unwrap_or_else(ObservePlan::empty)
    }

    fn abandon_actions(
        &mut self,
        agent_id: &str,
        thread_id: &str,
        now_ms: f64,
        compaction_id: &str,
    ) -> Vec<Value> {
        let mut actions = self
            .observe_plan_or_empty(thread_id, "failed", now_ms, compaction_id)
            .into_actions();
        self.release(agent_id, thread_id);
        actions.push(simple_action("t"));
        actions.push(simple_action("d"));
        actions
    }

    fn finish_state(
        &mut self,
        agent_id: &str,
        thread_id: &str,
        status: &str,
        now_ms: f64,
        compaction_id: &str,
    ) -> Vec<Value> {
        let completed = status == "completed";
        let mut notified_failure: Option<(u32, bool)> = None;
        if let Some(entry) = self.budgets.get_mut(thread_id) {
            let mut decision = Decision::default();
            entry.budget.finish(completed, &mut decision);
            if decision.notify {
                let mut failure = Decision::default();
                entry.budget.failure(&mut failure);
                notified_failure = Some((entry.budget.failed_compactions, failure.notify));
            }
        }
        let mut actions = Vec::new();
        if let Some((failed, notify_stopped)) = notified_failure {
            let mut fields = Map::new();
            fields.insert("status".to_string(), Value::String(status.to_string()));
            actions.push(warn_action(
                "A compaction turn did not complete.",
                Value::Object(fields),
            ));
            actions.push(error_action(
                "context_compaction_failed",
                "error.backend.contextCompactionFailed",
                None,
            ));
            let mut failed_fields = Map::new();
            failed_fields.insert("failedCompactions".to_string(), Value::from(failed));
            actions.push(warn_action("A compaction failed.", Value::Object(failed_fields)));
            if notify_stopped {
                actions.push(error_action(
                    "context_compaction_stopped",
                    "error.backend.contextCompactionStopped",
                    None,
                ));
            }
        }
        let observe_status = if completed { "completed" } else { "failed" };
        let observe = self.observe_plan_or_empty(thread_id, observe_status, now_ms, compaction_id);
        actions.extend(observe.into_actions());
        self.release(agent_id, thread_id);
        actions.push(simple_action("t"));
        actions.push(simple_action("d"));
        actions
    }

    fn reserve_state(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let thread_id = text_field(input, "threadId")?;
        let manual = bool_field(input, "manual")?;
        let turn_id = optional_text(input, "turnId").map(str::to_string);
        let reason = optional_text(input, "reason").map(str::to_string);
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let has_budget = self.budgets.contains_key(thread_id);
        if !has_budget && !manual {
            return Ok(Value::Null);
        }
        if self.compacting.contains_key(thread_id) {
            return Ok(Value::Null);
        }
        if has_budget {
            let allowed = if let Some(entry) = self.budgets.get_mut(thread_id) {
                let mut decision = Decision::default();
                entry.budget.reserve(manual, &mut decision);
                decision.allowed
            } else {
                false
            };
            if !allowed {
                return Ok(Value::Null);
            }
        } else {
            let mut budget = Budget::default();
            let mut decision = Decision::default();
            budget.reserve(manual, &mut decision);
            if !decision.allowed {
                return Ok(Value::Null);
            }
            let token = self.fresh_token();
            self.budgets.insert(thread_id.to_string(), BudgetEntry { token, budget });
        }
        let trigger = if reason.as_deref() == Some("cacheExpiry") {
            "cache_expiry"
        } else if manual {
            "manual"
        } else {
            "size_limit"
        };
        let hold_token = self.fresh_token();
        self.compacting.insert(
            thread_id.to_string(),
            Hold {
                agent_id: agent_id.to_string(),
                client: None,
                turn_id,
                token: hold_token,
            },
        );
        if let Some(reason) = reason {
            self.reasons.insert(thread_id.to_string(), reason);
        }
        self.triggers.insert(
            thread_id.to_string(),
            Trigger {
                trigger: trigger.to_string(),
                started_at: Some(now_ms),
            },
        );
        let plan = self.observe_plan_or_empty(thread_id, "running", now_ms, compaction_id);
        Ok(Value::Array(plan.into_actions()))
    }

    fn request_prepare(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        if let Some(hold) = self.compacting.get_mut(thread_id) {
            hold.turn_id = None;
        }
        let phase = self
            .budgets
            .get(thread_id)
            .map_or(Value::Null, |entry| Value::String(entry.budget.phase.as_str().to_string()));
        let reason = self
            .reasons
            .get(thread_id)
            .map_or(Value::Null, |reason| Value::String(reason.clone()));
        let token = self
            .budgets
            .get(thread_id)
            .map_or(Value::Null, |entry| Value::from(entry.token));
        let mut map = Map::new();
        map.insert("p".to_string(), phase);
        map.insert("r".to_string(), reason);
        map.insert("b".to_string(), token);
        Ok(Value::Object(map))
    }

    fn request_abort(
        &mut self,
        input: &Map<String, Value>,
    ) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let requested = self
            .budgets
            .get(thread_id)
            .is_some_and(|entry| entry.budget.phase == Phase::Requested);
        let mut actions = if requested {
            self.observe_plan_or_empty(thread_id, "failed", now_ms, compaction_id)
                .into_actions()
        } else {
            Vec::new()
        };
        self.release(agent_id, thread_id);
        actions.push(simple_action("t"));
        Ok(Value::Array(actions))
    }

    fn request_hold(
        &mut self,
        input: &Map<String, Value>,
    ) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let client = u64_field(input, "client")?;
        let token = self.fresh_token();
        self.compacting.insert(
            thread_id.to_string(),
            Hold {
                agent_id: agent_id.to_string(),
                client: Some(client),
                turn_id: None,
                token,
            },
        );
        Ok(Value::from(token))
    }

    fn request_after_load(
        &mut self,
        input: &Map<String, Value>,
    ) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let hold_token = u64_field(input, "holdToken")?;
        let budget_token = u64_field(input, "budgetToken")?;
        let loaded = bool_field(input, "loaded")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let active = self
            .compacting
            .get(thread_id)
            .is_some_and(|hold| hold.token == hold_token)
            && self
                .budgets
                .get(thread_id)
                .is_some_and(|entry| entry.token == budget_token);
        if !active {
            return Ok(json!({ "a": false, "p": null }));
        }
        if loaded {
            return Ok(json!({ "a": true, "p": null }));
        }
        if let Some(entry) = self.budgets.get_mut(thread_id) {
            entry.budget.remember_usage();
        }
        let mut actions = self
            .observe_plan_or_empty(thread_id, "failed", now_ms, compaction_id)
            .into_actions();
        self.release(agent_id, thread_id);
        actions.push(simple_action("t"));
        actions.push(simple_action("d"));
        let mut map = Map::new();
        map.insert("a".to_string(), Value::Bool(true));
        map.insert("p".to_string(), Value::Array(actions));
        Ok(Value::Object(map))
    }

    fn request_started(
        &mut self,
        input: &Map<String, Value>,
    ) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let thread_id = text_field(input, "threadId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let requested = self
            .budgets
            .get(thread_id)
            .is_some_and(|entry| entry.budget.phase == Phase::Requested);
        if !requested {
            return Ok(Value::Null);
        }
        if let Some(entry) = self.budgets.get_mut(thread_id) {
            entry.budget.mark_compacted();
        }
        let mut actions = self.finish_state(agent_id, thread_id, "completed", now_ms, compaction_id);
        if let Some(usage) = self.usage_while_compacting.shift_remove(thread_id) {
            let replay = self.apply_usage_observation(thread_id, &usage);
            actions.extend(replay);
        }
        Ok(Value::Array(actions))
    }

    fn request_failed(
        &mut self,
        input: &Map<String, Value>,
    ) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let hold_token = u64_field(input, "holdToken")?;
        let budget_token = u64_field(input, "budgetToken")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let budget_phase = self
            .budgets
            .get(thread_id)
            .filter(|entry| entry.token == budget_token)
            .map(|entry| entry.budget.phase);
        if matches!(budget_phase, Some(Phase::Running) | Some(Phase::Stopping)) {
            return Ok(Value::Null);
        }
        if let Some(hold) = self.compacting.get(thread_id) {
            if hold.token != hold_token {
                return Ok(Value::Null);
            }
        }
        let phase_requested = budget_phase == Some(Phase::Requested);
        let remembers = self
            .budgets
            .get(thread_id)
            .is_some_and(|entry| entry.token == budget_token);
        if remembers {
            if let Some(entry) = self.budgets.get_mut(thread_id) {
                entry.budget.remember_usage();
            }
        }
        let mut failed_compactions = None;
        let mut notify_stopped = false;
        if phase_requested {
            if let Some(entry) = self.budgets.get_mut(thread_id) {
                let mut decision = Decision::default();
                entry.budget.failure(&mut decision);
                failed_compactions = Some(entry.budget.failed_compactions);
                notify_stopped = decision.notify;
            }
        }
        let mut actions = Vec::new();
        if let Some(failed) = failed_compactions {
            let mut fields = Map::new();
            fields.insert("failedCompactions".to_string(), Value::from(failed));
            actions.push(warn_action("A compaction failed.", Value::Object(fields)));
            if notify_stopped {
                actions.push(error_action(
                    "context_compaction_stopped",
                    "error.backend.contextCompactionStopped",
                    None,
                ));
            }
        }
        let observe = self.observe_plan_or_empty(thread_id, "failed", now_ms, compaction_id);
        actions.extend(observe.into_actions());
        self.release(agent_id, thread_id);
        actions.push(simple_action("t"));
        actions.push(simple_action("d"));
        Ok(Value::Array(actions))
    }

    fn request_interrupted(
        &mut self,
        input: &Map<String, Value>,
    ) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let actions = self.abandon_actions(agent_id, thread_id, now_ms, compaction_id);
        Ok(Value::Array(actions))
    }

    fn claim_turn(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let thread_id = text_field(input, "threadId")?;
        let turn_id = text_field(input, "turnId")?;
        let Some(hold) = self.compacting.get(thread_id) else {
            return Ok(Value::Null);
        };
        if hold.agent_id != agent_id {
            return Ok(Value::Null);
        }
        let client = hold.client;
        let allowed = if let Some(entry) = self.budgets.get_mut(thread_id) {
            let mut decision = Decision::default();
            entry.budget.claim(turn_id, &mut decision);
            decision.allowed
        } else {
            false
        };
        if !allowed {
            return Ok(Value::Null);
        }
        let mut map = Map::new();
        map.insert(
            "c".to_string(),
            client.map_or(Value::Null, Value::from),
        );
        Ok(Value::Object(map))
    }

    fn provider_retried(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let thread_id = text_field(input, "threadId")?;
        let turn_id = text_field(input, "turnId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let retry_timeout_ms = f64_field(input, "retryTimeoutMs")?;
        let is_compaction_turn = self
            .budgets
            .get(thread_id)
            .and_then(|entry| entry.budget.compaction_turn_id.as_deref())
            == Some(turn_id);
        if !is_compaction_turn {
            return Ok(json!({ "r": false, "c": null, "a": false }));
        }
        let hold = self.compacting.get(thread_id).cloned();
        let budget_phase = self.budgets.get(thread_id).map(|entry| entry.budget.phase);
        let hold_agent_matches = hold.as_ref().is_some_and(|hold| hold.agent_id == agent_id);
        let hold_client = hold.as_ref().and_then(|hold| hold.client);
        let already_retried = self.retried_threads.contains_key(thread_id);
        let already = budget_phase != Some(Phase::Running)
            || !hold_agent_matches
            || hold_client.is_none()
            || already_retried;
        if already || hold_client.is_none() {
            return Ok(json!({ "r": true, "c": null, "a": false }));
        }
        let client = hold_client.unwrap_or_default();
        self.retried_threads.insert(thread_id.to_string(), true);
        let deadline = self.deadlines.get(thread_id).copied();
        let arm = deadline.is_none_or(|deadline| deadline - now_ms > retry_timeout_ms);
        let mut map = Map::new();
        map.insert("r".to_string(), Value::Bool(true));
        map.insert("c".to_string(), Value::from(client));
        map.insert("a".to_string(), Value::Bool(arm));
        map.insert(
            "x".to_string(),
            Value::Array(vec![error_action(
                "context_compaction_retrying",
                "error.backend.contextCompactionRetrying",
                None,
            )]),
        );
        Ok(Value::Object(map))
    }

    fn mark_compacted_state(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        if let Some(entry) = self.budgets.get_mut(thread_id) {
            entry.budget.mark_compacted();
        }
        Ok(Value::Null)
    }

    fn finish_op(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let thread_id = text_field(input, "threadId")?;
        let status = text_field(input, "status")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let actions = self.finish_state(agent_id, thread_id, status, now_ms, compaction_id);
        Ok(Value::Array(actions))
    }

    fn forget_thread_state(&mut self, thread_id: &str) -> bool {
        self.budgets.shift_remove(thread_id);
        let displayed = self.display.shift_remove(thread_id).is_some();
        self.durations.shift_remove(thread_id);
        self.awaiting_post_compaction.shift_remove(thread_id);
        self.usage_while_compacting.shift_remove(thread_id);
        self.estimating.shift_remove(thread_id);
        self.retried_threads.shift_remove(thread_id);
        self.deadlines.shift_remove(thread_id);
        displayed
    }

    fn forget_thread(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let displayed = self.forget_thread_state(thread_id);
        Ok(json!({ "d": displayed }))
    }

    fn end_thread(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let compaction_agent = self
            .compacting
            .shift_remove(thread_id)
            .map(|hold| hold.agent_id);
        let displayed = self.forget_thread_state(thread_id);
        let refusal_agent = self
            .refusals
            .shift_remove(thread_id)
            .map(|refusal| refusal.agent_id);
        let mut map = Map::new();
        map.insert("d".to_string(), Value::Bool(displayed));
        map.insert(
            "r".to_string(),
            refusal_agent.map_or(Value::Null, Value::String),
        );
        map.insert(
            "c".to_string(),
            compaction_agent.map_or(Value::Null, Value::String),
        );
        Ok(Value::Object(map))
    }

    fn forget_agent(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let compacting_threads: Vec<String> = self
            .compacting
            .iter()
            .filter(|(_, hold)| hold.agent_id == agent_id)
            .map(|(thread_id, _)| thread_id.clone())
            .collect();
        for thread_id in compacting_threads {
            self.compacting.shift_remove(&thread_id);
        }
        let refusal_threads: Vec<String> = self
            .refusals
            .iter()
            .filter(|(_, refusal)| refusal.agent_id == agent_id)
            .map(|(thread_id, _)| thread_id.clone())
            .collect();
        for thread_id in &refusal_threads {
            self.refusals.shift_remove(thread_id);
        }
        Ok(Value::Array(refusal_threads.into_iter().map(Value::String).collect()))
    }

    fn refusal_set(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let client = u64_field(input, "client")?;
        self.refusals.insert(
            thread_id.to_string(),
            Refusal {
                agent_id: agent_id.to_string(),
                client,
            },
        );
        Ok(Value::Null)
    }

    fn refusal_delete(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        Ok(self
            .refusals
            .shift_remove(thread_id)
            .map_or(Value::Null, |refusal| Value::String(refusal.agent_id)))
    }

    fn client_ended_compactions(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let client = u64_field(input, "client")?;
        let items: Vec<Value> = self
            .compacting
            .iter()
            .filter(|(_, hold)| hold.client == Some(client))
            .map(|(thread_id, hold)| {
                json!({
                    "t": thread_id.as_str(),
                    "a": hold.agent_id.as_str(),
                })
            })
            .collect();
        Ok(Value::Array(items))
    }

    fn client_ended_refusals(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let client = u64_field(input, "client")?;
        let items: Vec<Value> = self
            .refusals
            .iter()
            .filter(|(_, refusal)| refusal.client == client)
            .map(|(thread_id, refusal)| {
                json!({
                    "t": thread_id.as_str(),
                    "a": refusal.agent_id.as_str(),
                })
            })
            .collect();
        Ok(Value::Array(items))
    }

    fn dispose(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let timer_present = input.get("timerPresent").and_then(Value::as_bool).unwrap_or(false);
        self.awaiting_post_compaction.clear();
        self.estimating.clear();
        self.durations.clear();
        self.deadlines.clear();
        self.retried_threads.clear();
        self.budgets.clear();
        self.display.clear();
        self.usage_while_compacting.clear();
        self.compacting.clear();
        self.refusals.clear();
        self.triggers.clear();
        self.pending_reports.clear();
        self.reasons.clear();
        Ok(json!({ "c": timer_present }))
    }

    fn rotate_begin(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let compaction = self
            .display
            .get(thread_id)
            .and_then(|display| display.compaction.as_ref())
            .map_or(Value::Null, Compaction::to_value);
        let compacted_tokens = self
            .budgets
            .get(thread_id)
            .map_or(Value::Null, |entry| finite_value(entry.budget.used_tokens));
        let mut map = Map::new();
        map.insert("c".to_string(), compaction);
        map.insert("t".to_string(), compacted_tokens);
        Ok(Value::Object(map))
    }

    fn rotate_commit(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let next = optional_text(input, "next").map(str::to_string);
        let captured = match input.get("compaction") {
            Some(value) if !value.is_null() => Some(parse_compaction(value).ok_or_else(invalid)?),
            _ => None,
        };
        let compacted_tokens = optional_f64(input, "compactedTokens");
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let mut reports = Vec::new();
        if let (Some(next_id), Some(compaction)) = (next.as_deref(), captured.as_ref()) {
            let before_tokens = compaction.before_tokens.or(compacted_tokens);
            let mut completed = compaction.clone();
            completed.status = "completed".to_string();
            if let Some(before) = before_tokens {
                completed.before_tokens = Some(before);
            }
            let window_tokens = self
                .display
                .get(thread_id)
                .and_then(|display| display.usage.as_ref())
                .map(|usage| usage.window_tokens);
            self.finish_report(thread_id, &completed, window_tokens, now_ms, &mut reports);
            self.display.insert(
                next_id.to_string(),
                Display {
                    usage: None,
                    compaction: Some(Compaction {
                        id: compaction.id.clone(),
                        started_at: compaction.started_at,
                        status: "completed".to_string(),
                        before_tokens: None,
                        after_tokens: None,
                        expected_ms: compaction.expected_ms,
                        reason: None,
                    }),
                },
            );
        }
        if let Some(next_id) = &next {
            let mut next_budget = self
                .budgets
                .get(thread_id)
                .map(|entry| entry.budget.clone())
                .unwrap_or_default();
            next_budget.handoff(compacted_tokens);
            let token = self.fresh_token();
            self.budgets.insert(
                next_id.clone(),
                BudgetEntry {
                    token,
                    budget: next_budget,
                },
            );
        }
        let has_budget = self.budgets.contains_key(thread_id);
        if has_budget {
            if let Some(entry) = self.budgets.get_mut(thread_id) {
                entry.budget.remember_usage();
            }
        }
        let observe = if has_budget {
            self.observe_compaction(thread_id, "failed", "context", now_ms, compaction_id)
        } else {
            None
        };
        let mut actions: Vec<Value> = reports.into_iter().map(report_action).collect();
        if let Some(plan) = observe {
            actions.extend(plan.into_actions());
        }
        self.release(agent_id, thread_id);
        actions.push(simple_action("t"));
        actions.push(simple_action("c"));
        actions.push(simple_action("d"));
        Ok(Value::Array(actions))
    }

    fn abandon_compaction(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let running = self
            .display
            .get(thread_id)
            .and_then(|display| display.compaction.as_ref())
            .is_some_and(|compaction| compaction.status == "running");
        if !running {
            return Ok(Value::Null);
        }
        let observe = self.observe_plan_or_empty(thread_id, "failed", now_ms, compaction_id);
        Ok(Value::Array(observe.into_actions()))
    }

    fn begin_turn(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let report = self.pending_reports.shift_remove(thread_id);
        self.awaiting_post_compaction.shift_remove(thread_id);
        let mut actions = Vec::new();
        if let Some(report) = report {
            actions.push(report_action(report));
        }
        Ok(Value::Array(actions))
    }

    fn observe_compaction_op(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let status = text_field(input, "status")?;
        let token_comparison = text_field(input, "tokenComparison")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        Ok(self
            .observe_compaction(thread_id, status, token_comparison, now_ms, compaction_id)
            .map_or(Value::Null, |plan| Value::Array(plan.into_actions())))
    }

    fn context_usage(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let usage = self.display.get(thread_id).and_then(|display| display.usage.as_ref());
        let Some(usage) = usage else {
            return Ok(Value::Null);
        };
        if usage.estimated {
            return Ok(Value::Null);
        }
        let mut map = Map::new();
        map.insert("contextTokens".to_string(), finite_value(usage.used_tokens));
        map.insert("contextWindowTokens".to_string(), finite_value(usage.window_tokens));
        Ok(Value::Object(map))
    }

    fn usage_tokens(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let tokens = self
            .display
            .get(thread_id)
            .and_then(|display| display.usage.as_ref())
            .map_or(Value::Null, |usage| finite_value(usage.used_tokens));
        Ok(tokens)
    }

    fn display_get(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        Ok(self
            .display
            .get(thread_id)
            .map_or(Value::Null, |display| display.to_value()))
    }

    fn take_usage_while_compacting(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        Ok(self
            .usage_while_compacting
            .shift_remove(thread_id)
            .map_or(Value::Null, |usage| usage.to_value()))
    }

    fn thread_snapshot(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let entries = input
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        let agents_count = input.get("agentsCount").and_then(Value::as_f64).unwrap_or(0.0);
        let limit = (agents_count.max(AGENT_LIST_LIMIT_WITHOUT_LARGE_LISTS) * AGENT_TASKS_LIMIT) as usize;
        let display_empty = self.display.is_empty();
        let mut output = Vec::new();
        for entry in entries {
            let row = object(entry)?;
            let agent_id = text_field(row, "agentId")?;
            let thread_id = text_field(row, "threadId")?;
            let external_session_id = optional_text(row, "externalSessionId");
            let agent_found = bool_field(row, "agentFound")?;
            let offers_compaction = bool_field(row, "offersCompaction")?;
            let handoff_context = bool_field(row, "handoffContext")?;
            let display = match external_session_id {
                Some(session_id) => match self.display.get(session_id) {
                    Some(display) => Some(display.clone()),
                    None if offers_compaction => Some(Display::default()),
                    None => None,
                },
                None => None,
            };
            let display_found = display.is_some();
            let included = agent_found && !(display_empty && !offers_compaction) && display_found;
            if !included {
                continue;
            }
            let Some(display) = display else {
                continue;
            };
            let handoff_usage = agent_found && display_found && handoff_context;
            let usage = match (&display.usage, handoff_usage) {
                (Some(usage), true) => {
                    let mut hidden = usage.clone();
                    hidden.auto_compact_at = None;
                    Some(hidden)
                }
                (Some(usage), false) => Some(usage.clone()),
                (None, _) => None,
            };
            let mut map = Map::new();
            map.insert("agentId".to_string(), Value::String(agent_id.to_string()));
            map.insert("threadId".to_string(), Value::String(thread_id.to_string()));
            map.insert("usage".to_string(), usage.map_or(Value::Null, |usage| usage.to_value()));
            map.insert(
                "compaction".to_string(),
                display
                    .compaction
                    .as_ref()
                    .map_or(Value::Null, Compaction::to_value),
            );
            output.push(Value::Object(map));
        }
        output.truncate(limit);
        Ok(Value::Array(output))
    }

    fn count_failure(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let Some(entry) = self.budgets.get_mut(thread_id) else {
            return Ok(Value::Null);
        };
        let mut decision = Decision::default();
        entry.budget.failure(&mut decision);
        let failed = entry.budget.failed_compactions;
        let mut actions = Vec::new();
        let mut fields = Map::new();
        fields.insert("failedCompactions".to_string(), Value::from(failed));
        actions.push(warn_action("A compaction failed.", Value::Object(fields)));
        if decision.notify {
            actions.push(error_action(
                "context_compaction_stopped",
                "error.backend.contextCompactionStopped",
                None,
            ));
        }
        Ok(Value::Array(actions))
    }

    fn deadline_timeout(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let mut failed_compactions = None;
        let mut notify_stopped = false;
        if let Some(entry) = self.budgets.get_mut(thread_id) {
            let mut failure = Decision::default();
            entry.budget.failure(&mut failure);
            failed_compactions = Some(entry.budget.failed_compactions);
            notify_stopped = failure.notify;
        }
        let mut stop: Option<(String, u64)> = None;
        if let Some(entry) = self.budgets.get_mut(thread_id) {
            let mut timeout = Decision::default();
            entry.budget.timeout(&mut timeout);
            if timeout.allowed {
                if let Some(turn_id) = entry.budget.compaction_turn_id.clone() {
                    if !turn_id.is_empty() {
                        stop = Some((turn_id, entry.token));
                    }
                }
            }
        }
        let mut actions = Vec::new();
        actions.push(error_action(
            "context_compaction_timeout",
            "error.backend.contextCompactionTimedOut",
            None,
        ));
        if let Some(failed) = failed_compactions {
            let mut fields = Map::new();
            fields.insert("failedCompactions".to_string(), Value::from(failed));
            actions.push(warn_action("A compaction failed.", Value::Object(fields)));
            if notify_stopped {
                actions.push(error_action(
                    "context_compaction_stopped",
                    "error.backend.contextCompactionStopped",
                    None,
                ));
            }
        }
        let mut map = Map::new();
        if let Some((turn_id, budget_token)) = stop {
            let mut stop_map = Map::new();
            stop_map.insert("t".to_string(), Value::String(turn_id));
            stop_map.insert("b".to_string(), Value::from(budget_token));
            map.insert("s".to_string(), Value::Object(stop_map));
        } else {
            actions.extend(self.abandon_actions(agent_id, thread_id, now_ms, compaction_id));
            map.insert("s".to_string(), Value::Null);
        }
        map.insert("a".to_string(), Value::Array(actions));
        Ok(Value::Object(map))
    }

    fn stop_settled(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let budget_token = u64_field(input, "budgetToken")?;
        let turn_id = text_field(input, "turnId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let matches = self.budgets.get(thread_id).is_some_and(|entry| {
            entry.token == budget_token
                && entry.budget.phase == Phase::Stopping
                && entry.budget.compaction_turn_id.as_deref() == Some(turn_id)
        });
        if !matches {
            return Ok(Value::Null);
        }
        let actions = self.abandon_actions(agent_id, thread_id, now_ms, compaction_id);
        Ok(Value::Array(actions))
    }

    fn abandon(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let actions = self.abandon_actions(agent_id, thread_id, now_ms, compaction_id);
        Ok(Value::Array(actions))
    }

    fn drop_reservation(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let agent_id = text_field(input, "agentId")?;
        let turn_id = text_field(input, "turnId")?;
        let now_ms = f64_field(input, "nowMs")?;
        let compaction_id = text_field(input, "compactionId")?;
        let matches = self.compacting.get(thread_id).is_some_and(|hold| {
            hold.agent_id == agent_id && hold.turn_id.as_deref() == Some(turn_id)
        });
        if !matches {
            return Ok(Value::Null);
        }
        let actions = self.abandon_actions(agent_id, thread_id, now_ms, compaction_id);
        Ok(Value::Array(actions))
    }

    fn update_budget(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let Some(params) = input.get("params").and_then(Value::as_object) else {
            return Ok(Value::Array(Vec::new()));
        };
        let token_usage = params.get("tokenUsage").and_then(Value::as_object);
        let last = token_usage
            .and_then(|usage| usage.get("last"))
            .and_then(Value::as_object);
        let used_tokens = last.and_then(|last| last.get("totalTokens")).and_then(Value::as_f64);
        let context_window = token_usage
            .and_then(|usage| usage.get("modelContextWindow"))
            .and_then(Value::as_f64);
        let (Some(used_tokens), Some(context_window)) = (used_tokens, context_window) else {
            return Ok(Value::Array(Vec::new()));
        };
        if !used_tokens.is_finite()
            || !context_window.is_finite()
            || used_tokens < 0.0
            || context_window <= 0.0
        {
            return Ok(Value::Array(Vec::new()));
        }
        if self.estimating.contains_key(thread_id) {
            return Ok(Value::Array(Vec::new()));
        }
        let size = optional_f64(input, "size");
        let compaction_window = match size {
            Some(size) => (size / COMPACTION_THRESHOLD).ceil().min(context_window),
            None => context_window,
        };
        if !compaction_window.is_finite() || compaction_window <= 0.0 {
            return Err(invalid());
        }
        if !self.budgets.contains_key(thread_id) {
            let token = self.fresh_token();
            self.budgets.insert(
                thread_id.to_string(),
                BudgetEntry {
                    token,
                    budget: Budget::default(),
                },
            );
        }
        let awaiting_post = self.awaiting_post_compaction.contains_key(thread_id);
        let Some(entry) = self.budgets.get_mut(thread_id) else {
            return Err(invalid());
        };
        let mut decision = Decision::default();
        if !entry.budget.apply_usage(
            used_tokens,
            context_window,
            size,
            awaiting_post,
            COMPACTION_THRESHOLD,
            &mut decision,
        ) {
            return Err(invalid());
        }
        let window = entry.budget.compaction_window;
        let ineffective = entry.budget.ineffective_compactions;
        let mut actions = Vec::new();
        if let Some(percent) = decision.percent {
            let mut fields = Map::new();
            fields.insert("usedPercent".to_string(), finite_value(percent));
            fields.insert("contextWindow".to_string(), finite_value(context_window));
            fields.insert("compactionWindow".to_string(), finite_value(window));
            fields.insert("ineffectiveCompactions".to_string(), Value::from(ineffective));
            actions.push(warn_action(
                "A compaction left the session almost full.",
                Value::Object(fields),
            ));
            if decision.notify {
                actions.push(error_action(
                    "context_compaction_ineffective",
                    "error.backend.contextCompactionIneffective",
                    Some(percent),
                ));
            }
        }
        Ok(Value::Array(actions))
    }

    fn retrying(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let allowed = if let Some(entry) = self.budgets.get_mut(thread_id) {
            let mut decision = Decision::default();
            entry.budget.retry(&mut decision);
            decision.allowed
        } else {
            false
        };
        Ok(Value::Bool(allowed))
    }

    fn expect_input(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let characters = input.get("characters").and_then(Value::as_f64).unwrap_or(0.0);
        let Some(entry) = self.budgets.get_mut(thread_id) else {
            return Ok(Value::Array(Vec::new()));
        };
        let mut decision = Decision::default();
        entry.budget.input(characters, COMPACTION_THRESHOLD, &mut decision);
        let Some(estimated) = decision.estimated_percent else {
            return Ok(Value::Array(Vec::new()));
        };
        let mut fields = Map::new();
        fields.insert(
            "usedPercent".to_string(),
            decision.percent.map_or(Value::Null, finite_value),
        );
        fields.insert("estimatedPercent".to_string(), finite_value(estimated));
        fields.insert(
            "compactionWindow".to_string(),
            finite_value(entry.budget.compaction_window),
        );
        Ok(Value::Array(vec![info_action(
            "The next input fills the session, so it compacts first.",
            Value::Object(fields),
        )]))
    }

    fn repeats_compaction(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let Some(entry) = self.budgets.get_mut(thread_id) else {
            return Ok(Value::Null);
        };
        let mut decision = Decision::default();
        entry.budget.repeat(&mut decision);
        let repeated = entry.budget.repeated_compactions;
        let mut actions = Vec::new();
        if let Some(percent) = decision.percent {
            let mut fields = Map::new();
            fields.insert("usedPercent".to_string(), finite_value(percent));
            fields.insert("repeatedCompactions".to_string(), Value::from(repeated));
            actions.push(warn_action(
                "The provider compacted again with no growth since the last compaction.",
                Value::Object(fields),
            ));
        }
        let mut map = Map::new();
        map.insert("a".to_string(), Value::Bool(decision.allowed));
        map.insert("n".to_string(), Value::Array(actions));
        Ok(Value::Object(map))
    }

    fn used_percent(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let percent = self
            .budgets
            .get(thread_id)
            .filter(|entry| entry.budget.context_window > 1.0)
            .map(|entry| js_round((entry.budget.used_tokens / entry.budget.context_window) * 100.0));
        Ok(percent.map_or(Value::Null, finite_value))
    }

    fn context_input_characters(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let characters = self
            .budgets
            .get(thread_id)
            .filter(|entry| entry.budget.context_window > 1.0)
            .map_or(120_000.0, |entry| {
                (entry.budget.context_window * 2.0).floor().min(120_000.0)
            });
        Ok(finite_value(characters))
    }

    fn is_compaction_turn(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let turn_id = text_field(input, "turnId")?;
        let matches = self
            .budgets
            .get(thread_id)
            .and_then(|entry| entry.budget.compaction_turn_id.as_deref())
            == Some(turn_id);
        Ok(Value::Bool(matches))
    }

    fn held_threads(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text_field(input, "agentId")?;
        let mut seen = HashSet::new();
        let mut threads = Vec::new();
        for (thread_id, hold) in &self.compacting {
            if hold.agent_id == agent_id && seen.insert(thread_id.clone()) {
                threads.push(thread_id.clone());
            }
        }
        for (thread_id, refusal) in &self.refusals {
            if refusal.agent_id == agent_id && seen.insert(thread_id.clone()) {
                threads.push(thread_id.clone());
            }
        }
        Ok(Value::Array(threads.into_iter().map(Value::String).collect()))
    }

    fn requested(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        Ok(Value::Bool(self.compacting.contains_key(thread_id)))
    }

    fn thread_idle_allowed(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let mode = optional_text(input, "mode");
        let compacts_on_demand = input
            .get("compactsOnDemand")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Value::Bool(
            mode_compacts_in_session(mode, compacts_on_demand)
                && !self.compacting.contains_key(thread_id),
        ))
    }
}

fn compacts_on_request_op(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = optional_text(input, "mode");
    Ok(Value::Bool(mode_compacts_on_request(mode)))
}

fn compacts_when_asked_op(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = optional_text(input, "mode");
    let compacts_on_demand = input
        .get("compactsOnDemand")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let has_reason = input.get("hasReason").and_then(Value::as_bool).unwrap_or(false);
    Ok(Value::Bool(mode_compacts_when_asked(
        mode,
        compacts_on_demand,
        has_reason,
    )))
}

fn auto_compact_share_op(input: &Map<String, Value>) -> Result<Value, String> {
    let context_window = input
        .get("contextWindow")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let threshold = input.get("threshold").and_then(Value::as_f64).ok_or_else(invalid)?;
    if !context_window.is_finite() || !threshold.is_finite() {
        return Err(invalid());
    }
    let size = match input.get("size") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().ok_or_else(invalid)?),
    };
    if let Some(size) = size {
        if !size.is_finite() {
            return Err(invalid());
        }
    }
    let value = match size {
        None if context_window <= 0.0 => threshold,
        Some(size) if context_window > 0.0 => (size / context_window).min(threshold),
        _ => threshold,
    };
    Ok(finite_value(value))
}

fn normalize_object(input: &Map<String, Value>) -> Map<String, Value> {
    const KEYS: [(&str, &str); 38] = [
        ("t", "threadId"),
        ("a", "agentId"),
        ("r", "reason"),
        ("m", "manual"),
        ("u", "turnId"),
        ("w", "usedTokens"),
        ("v", "windowTokens"),
        ("x", "contextWindow"),
        ("g", "nativeManaged"),
        ("b", "autoCompactAt"),
        ("e", "estimated"),
        ("c", "categories"),
        ("z", "size"),
        ("s", "status"),
        ("k", "tokenComparison"),
        ("j", "client"),
        ("H", "holdToken"),
        ("Q", "budgetToken"),
        ("L", "loaded"),
        ("N", "next"),
        ("P", "compaction"),
        ("Y", "compactedTokens"),
        ("O", "retryTimeoutMs"),
        ("I", "timerPresent"),
        ("E", "entries"),
        ("A", "agentsCount"),
        ("X", "externalSessionId"),
        ("F", "agentFound"),
        ("S", "offersCompaction"),
        ("G", "handoffContext"),
        ("M", "mode"),
        ("D", "compactsOnDemand"),
        ("R", "hasReason"),
        ("K", "characters"),
        ("n", "nowMs"),
        ("d", "compactionId"),
        ("h", "threshold"),
        ("J", "params"),
    ];
    let mut normalized = input.clone();
    for (short, long) in KEYS {
        if let Some(value) = input.get(short) {
            normalized.insert(long.to_string(), value.clone());
        }
    }
    normalized
}

fn normalize_request(input: &Map<String, Value>) -> Map<String, Value> {
    let mut normalized = normalize_object(input);
    if let Some(Value::Array(entries)) = normalized.get("entries").cloned() {
        let mapped: Vec<Value> = entries
            .into_iter()
            .map(|entry| match entry {
                Value::Object(row) => Value::Object(normalize_object(&row)),
                other => other,
            })
            .collect();
        normalized.insert("entries".to_string(), Value::Array(mapped));
    }
    normalized
}

pub fn run(request: Value) -> Result<Value, String> {
    let raw = object(&request)?;
    let normalized = normalize_request(raw);
    let input = &normalized;
    let op = text_field(input, "op")?;
    if op == "contextCompaction.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, CompactionState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "contextCompaction.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    if op == "contextCompaction.cor" {
        return value_result(compacts_on_request_op(input)?);
    }
    if op == "contextCompaction.cwa" {
        return value_result(compacts_when_asked_op(input)?);
    }
    if op == "contextCompaction.acs" {
        return value_result(auto_compact_share_op(input)?);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "contextCompaction.awaitingPostHas" => {
            Value::Bool(state.awaiting_post_compaction.contains_key(text_field(input, "threadId")?))
        }
        "contextCompaction.awaitingPostAdd" => {
            state
                .awaiting_post_compaction
                .insert(text_field(input, "threadId")?.to_string(), true);
            Value::Null
        }
        "contextCompaction.awaitingPostDelete" => Value::Bool(
            state
                .awaiting_post_compaction
                .shift_remove(text_field(input, "threadId")?)
                .is_some(),
        ),
        "contextCompaction.awaitingPostClear" => {
            state.awaiting_post_compaction.clear();
            Value::Null
        }
        "contextCompaction.estimatingHas" => {
            Value::Bool(state.estimating.contains_key(text_field(input, "threadId")?))
        }
        "contextCompaction.estimatingAdd" => {
            state
                .estimating
                .insert(text_field(input, "threadId")?.to_string(), true);
            Value::Null
        }
        "contextCompaction.estimatingDelete" => {
            state.estimating.shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "contextCompaction.estimatingClear" => {
            state.estimating.clear();
            Value::Null
        }
        "contextCompaction.durationGet" => state
            .durations
            .get(text_field(input, "threadId")?)
            .map_or(Value::Null, |value| finite_value(*value)),
        "contextCompaction.durationSet" => {
            state.durations.insert(
                text_field(input, "threadId")?.to_string(),
                number_field(input, "value")?,
            );
            Value::Null
        }
        "contextCompaction.durationDelete" => {
            state.durations.shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "contextCompaction.durationClear" => {
            state.durations.clear();
            Value::Null
        }
        "contextCompaction.deadlineGet" => state
            .deadlines
            .get(text_field(input, "threadId")?)
            .map_or(Value::Null, |value| finite_value(*value)),
        "contextCompaction.deadlineSet" => {
            state.deadlines.insert(
                text_field(input, "threadId")?.to_string(),
                number_field(input, "value")?,
            );
            Value::Null
        }
        "contextCompaction.deadlineDelete" => {
            state.deadlines.shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "contextCompaction.deadlineClear" => {
            state.deadlines.clear();
            Value::Null
        }
        "contextCompaction.retriedHas" => {
            Value::Bool(state.retried_threads.contains_key(text_field(input, "threadId")?))
        }
        "contextCompaction.retriedAdd" => {
            state
                .retried_threads
                .insert(text_field(input, "threadId")?.to_string(), true);
            Value::Null
        }
        "contextCompaction.retriedDelete" => {
            state.retried_threads.shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "contextCompaction.retriedClear" => {
            state.retried_threads.clear();
            Value::Null
        }
        "contextCompaction.ou" => state.observe_usage_state(input)?,
        "contextCompaction.ru" => state.replay_usage(input)?,
        "contextCompaction.oc" => state.observe_compaction_op(input)?,
        "contextCompaction.ac" => state.abandon_compaction(input)?,
        "contextCompaction.bt" => state.begin_turn(input)?,
        "contextCompaction.cu" => state.context_usage(input)?,
        "contextCompaction.ut" => state.usage_tokens(input)?,
        "contextCompaction.dg" => state.display_get(input)?,
        "contextCompaction.tu" => state.take_usage_while_compacting(input)?,
        "contextCompaction.ts" => state.thread_snapshot(input)?,
        "contextCompaction.ht" => state.held_threads(input)?,
        "contextCompaction.rq" => state.requested(input)?,
        "contextCompaction.ti" => state.thread_idle_allowed(input)?,
        "contextCompaction.rs" => state.reserve_state(input)?,
        "contextCompaction.p" => state.request_prepare(input)?,
        "contextCompaction.a" => state.request_abort(input)?,
        "contextCompaction.h" => state.request_hold(input)?,
        "contextCompaction.l" => state.request_after_load(input)?,
        "contextCompaction.s" => state.request_started(input)?,
        "contextCompaction.f" => state.request_failed(input)?,
        "contextCompaction.i" => state.request_interrupted(input)?,
        "contextCompaction.k" => state.claim_turn(input)?,
        "contextCompaction.r" => state.provider_retried(input)?,
        "contextCompaction.m" => state.mark_compacted_state(input)?,
        "contextCompaction.fn" => state.finish_op(input)?,
        "contextCompaction.ft" => state.forget_thread(input)?,
        "contextCompaction.et" => state.end_thread(input)?,
        "contextCompaction.fa" => state.forget_agent(input)?,
        "contextCompaction.rf" => state.refusal_set(input)?,
        "contextCompaction.rd" => state.refusal_delete(input)?,
        "contextCompaction.cc" => state.client_ended_compactions(input)?,
        "contextCompaction.cr" => state.client_ended_refusals(input)?,
        "contextCompaction.di" => state.dispose(input)?,
        "contextCompaction.rb" => state.rotate_begin(input)?,
        "contextCompaction.rc" => state.rotate_commit(input)?,
        "contextCompaction.it" => state.is_compaction_turn(input)?,
        "contextCompaction.cf" => state.count_failure(input)?,
        "contextCompaction.dt" => state.deadline_timeout(input)?,
        "contextCompaction.ss" => state.stop_settled(input)?,
        "contextCompaction.ab" => state.abandon(input)?,
        "contextCompaction.dr" => state.drop_reservation(input)?,
        "contextCompaction.ub" => state.update_budget(input)?,
        "contextCompaction.ry" => state.retrying(input)?,
        "contextCompaction.ei" => state.expect_input(input)?,
        "contextCompaction.rp" => state.repeats_compaction(input)?,
        "contextCompaction.up" => state.used_percent(input)?,
        "contextCompaction.ic" => state.context_input_characters(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
