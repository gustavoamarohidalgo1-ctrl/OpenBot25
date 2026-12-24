use serde::Deserialize;

#[derive(Clone, Copy, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Timing {
    pub idle_release: i64,
    pub stall_check: i64,
    pub tool_stall: i64,
    pub turn_stall: i64,
    pub host_call_grace: i64,
    pub ignored_stop: i64,
}

pub const TOOL_STALL_MINUTES: i64 = 60;

impl Default for Timing {
    fn default() -> Self {
        Self {
            idle_release: 5 * 60_000,
            stall_check: 60_000,
            tool_stall: TOOL_STALL_MINUTES * 60_000,
            turn_stall: 15 * 60_000,
            host_call_grace: 2 * 60_000,
            ignored_stop: 10_000,
        }
    }
}

#[derive(PartialEq)]
pub enum StallAction {
    Wait,
    StopHostCalls,
    Close,
}

pub struct Watched {
    pub before: i64,
    pub now: i64,
    pub last_activity: i64,
    pub stopped_at: Option<i64>,
    pub waiting: bool,
    pub stopping: bool,
    pub compacting: bool,
    pub tools: usize,
    pub host_calls: usize,
}

pub struct StallCheck {
    pub action: StallAction,
    pub last_activity: i64,
    pub silent_for_minutes: i64,
}

pub fn watch(turn: &Watched, timing: &Timing) -> StallCheck {
    let asleep = turn
        .now
        .saturating_sub(turn.before)
        .saturating_sub(timing.stall_check);
    let last_activity = if turn.waiting {
        turn.now
    } else if asleep > timing.stall_check {
        turn.now.min(turn.last_activity.saturating_add(asleep))
    } else {
        turn.last_activity
    };
    let silence = turn.now.saturating_sub(last_activity);
    let limit = if turn.tools > 0 || turn.compacting {
        timing.tool_stall
    } else {
        timing.turn_stall
    };
    let action = if turn.waiting || turn.stopping {
        StallAction::Wait
    } else {
        match turn.stopped_at {
            Some(at) if turn.now.saturating_sub(at) < timing.host_call_grace => StallAction::Wait,
            Some(_) => StallAction::Close,
            None if silence < limit => StallAction::Wait,
            None if turn.host_calls > 0 => StallAction::StopHostCalls,
            None => StallAction::Close,
        }
    };
    StallCheck {
        action,
        last_activity,
        silent_for_minutes: silence.div_euclid(60_000),
    }
}
