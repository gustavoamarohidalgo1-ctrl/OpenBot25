use super::invalid;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_FAILURES: u32 = 2;
const MAX_INEFFECTIVE: u32 = 2;
const MAX_REPEATS: u32 = 2;
const RETRY_SHARE: f64 = 0.5;
const CHARACTERS_PER_TOKEN: f64 = 4.0;

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Idle,
    Requested,
    Running,
    Stopping,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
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

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Change {
    Usage {
        used_tokens: f64,
        context_window: f64,
        size: Option<f64>,
        awaiting_post: bool,
    },
    Retry,
    Input {
        characters: f64,
    },
    Repeat,
    Failure,
    Reserve {
        manual: bool,
    },
    Claim {
        turn_id: String,
    },
    MarkCompacted,
    RememberUsage,
    Timeout,
    Finish {
        completed: bool,
    },
    Release,
    Handoff {
        compacted_tokens: Option<f64>,
    },
}

#[derive(Deserialize)]
struct Input {
    budget: Budget,
    change: Change,
    threshold: f64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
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

    fn advance(&mut self, change: Change, threshold: f64) -> Result<Decision, String> {
        let mut decision = Decision::default();
        match change {
            Change::Usage {
                used_tokens,
                context_window,
                size,
                awaiting_post,
            } => {
                if used_tokens < 0.0 || context_window <= 0.0 {
                    return Err(invalid());
                }
                self.used_tokens = used_tokens;
                self.context_window = context_window;
                self.compaction_window = size.map_or(context_window, |size| {
                    (size / threshold).ceil().min(context_window)
                });
                if self.compaction_window <= 0.0 {
                    return Err(invalid());
                }
                self.usage(
                    threshold,
                    self.awaiting_usage || awaiting_post,
                    &mut decision,
                );
            }
            Change::Retry => {
                decision.allowed = self.compaction_window > 1.0
                    && self.share() >= RETRY_SHARE
                    && !self.stopped()
                    && !self.awaiting_usage;
                if decision.allowed && self.phase == Phase::Idle {
                    self.pending = true;
                }
            }
            Change::Input { characters } => {
                let estimated = self.used_tokens + (characters / CHARACTERS_PER_TOKEN).ceil();
                if !self.pending
                    && self.phase == Phase::Idle
                    && self.compaction_window > 1.0
                    && !self.stopped()
                    && self
                        .last_compacted_tokens
                        .is_none_or(|last| self.used_tokens > last)
                    && estimated / self.compaction_window >= threshold
                {
                    self.pending = true;
                    decision.percent = Some((self.share() * 100.0).round());
                    decision.estimated_percent =
                        Some((estimated / self.compaction_window * 100.0).round());
                }
            }
            Change::Repeat => {
                if self.compaction_window > 1.0
                    && let Some(previous) = self.compaction_result_tokens.take()
                {
                    if self.used_tokens - previous >= self.growth() {
                        self.repeated_compactions = 0;
                    } else {
                        self.repeated_compactions = self.repeated_compactions.saturating_add(1);
                        decision.percent =
                            Some((self.used_tokens / self.context_window * 100.0).round());
                        decision.allowed = self.repeated_compactions >= MAX_REPEATS;
                    }
                }
            }
            Change::Failure => {
                self.failed_compactions = self.failed_compactions.saturating_add(1);
                decision.notify = self.failed_compactions == MAX_FAILURES;
                if self.stopped() {
                    self.pending = false;
                }
            }
            Change::Reserve { manual } => {
                decision.allowed =
                    self.phase == Phase::Idle && (manual || (self.pending && !self.stopped()));
                if decision.allowed {
                    self.phase = Phase::Requested;
                }
            }
            Change::Claim { turn_id } => {
                decision.allowed = self.phase == Phase::Requested;
                if decision.allowed {
                    self.phase = Phase::Running;
                    self.compaction_turn_id = Some(turn_id);
                }
            }
            Change::MarkCompacted => {
                self.pending = false;
                self.last_compacted_tokens = Some(self.used_tokens);
                self.awaiting_usage = true;
            }
            Change::RememberUsage => self.last_compacted_tokens = Some(self.used_tokens),
            Change::Timeout => {
                self.last_compacted_tokens = Some(self.used_tokens);
                decision.allowed = self.phase == Phase::Running
                    && matches!(self.compaction_turn_id.as_deref(), Some(id) if !id.is_empty());
                if decision.allowed {
                    self.phase = Phase::Stopping;
                }
            }
            Change::Finish { completed } => {
                if completed {
                    self.failed_compactions = 0;
                } else {
                    self.last_compacted_tokens = Some(self.used_tokens);
                    decision.notify = self.phase != Phase::Stopping;
                }
            }
            Change::Release => {
                self.pending = false;
                self.phase = Phase::Idle;
                self.compaction_turn_id = None;
            }
            Change::Handoff { compacted_tokens } => {
                *self = Self {
                    last_compacted_tokens: compacted_tokens,
                    ineffective_compactions: self.ineffective_compactions,
                    awaiting_usage: true,
                    ..Self::default()
                };
            }
        }
        Ok(decision)
    }
}

pub(super) fn initial() -> Value {
    serde_json::json!({ "budget": Budget::default() })
}

pub(super) fn run(request: Value) -> Result<Value, String> {
    let Input {
        mut budget,
        change,
        threshold,
    } = serde_json::from_value(request).map_err(|_| invalid())?;
    if !(0.0..=1.0).contains(&threshold) || threshold == 0.0 {
        return Err(invalid());
    }
    let decision = budget.advance(change, threshold)?;
    Ok(serde_json::json!({"budget":budget,"decision":decision}))
}
