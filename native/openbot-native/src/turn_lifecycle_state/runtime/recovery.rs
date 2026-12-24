use super::remember;
use indexmap::{IndexMap, IndexSet};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const RESTART_WINDOW_MS: i64 = 60 * 60 * 1000;
const SESSION_FAILURE_LIMIT: u8 = 2;
const HISTORY: usize = 256;

#[derive(Default)]
pub(super) struct Recovery {
    failures: IndexMap<String, u8>,
    restarts: HashMap<String, IndexMap<String, i64>>,
    restart_turns: IndexSet<String>,
    quiet: IndexSet<String>,
    follow_up: IndexSet<String>,
    results: IndexMap<String, HashSet<String>>,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Event {
    Loop {
        turn_id: String,
        agent_id: String,
        chat: String,
        now: i64,
        provider_is_codex: bool,
        agent_is_codex: bool,
        is_routine_session: bool,
        loop_failure: bool,
    },
    Restart {
        agent_id: String,
        chat: String,
        now: i64,
    },
    Finish {
        agent_id: String,
        turn_id: String,
        thread_id: String,
        chat: String,
        status: String,
        provider: Option<String>,
        refused: bool,
        loop_failure: bool,
        count: bool,
        needs_fresh_session: bool,
    },
    Completed {
        turn_id: String,
        quiet: bool,
        follow_up: bool,
    },
    Continues {
        turns: Vec<String>,
    },
    KeepNote {
        turn_id: String,
        message_id: String,
    },
    HasNote {
        turn_id: String,
        message_id: String,
    },
}

fn insert_turn(turns: &mut IndexSet<String>, id: String) {
    turns.insert(id);
    if turns.len() > HISTORY {
        turns.shift_remove_index(0);
    }
}

impl Recovery {
    pub(super) fn forget(&mut self, agent: &str) {
        self.restarts.remove(agent);
    }

    fn failed(&mut self, thread: String, status: &str, count: bool, fresh: bool) -> bool {
        if status == "completed" {
            self.failures.shift_remove(&thread);
        }
        if status != "failed" || !count {
            return false;
        }
        let failures = self.failures.get(&thread).copied().unwrap_or_default() + 1;
        if fresh || failures >= SESSION_FAILURE_LIMIT {
            self.failures.shift_remove(&thread);
            return true;
        }
        self.failures.insert(thread, failures);
        if self.failures.len() > HISTORY {
            self.failures.shift_remove_index(0);
        }
        false
    }

    pub(super) fn apply(&mut self, event: Event) -> Result<Value, String> {
        match event {
            Event::Loop {
                turn_id,
                agent_id,
                chat,
                now,
                provider_is_codex,
                agent_is_codex,
                is_routine_session,
                loop_failure,
            } => {
                let recent = self
                    .restarts
                    .get(&agent_id)
                    .and_then(|map| map.get(&chat))
                    .is_some_and(|at| now.saturating_sub(*at) < RESTART_WINDOW_MS);
                let fresh = crate::turn_lifecycle::can_restart_loop(
                    provider_is_codex,
                    agent_is_codex,
                    is_routine_session,
                    recent,
                    loop_failure,
                );
                if fresh {
                    insert_turn(&mut self.restart_turns, turn_id);
                }
                Ok(json!({"value":fresh}))
            }
            Event::Restart {
                agent_id,
                chat,
                now,
            } => {
                remember(
                    self.restarts.entry(agent_id).or_default(),
                    chat,
                    now,
                    HISTORY,
                );
                Ok(json!({}))
            }
            Event::Finish {
                agent_id,
                turn_id,
                thread_id,
                chat,
                status,
                provider,
                refused,
                loop_failure,
                count,
                needs_fresh_session,
            } => {
                let fresh_after_loop = self.restart_turns.shift_remove(&turn_id) && loop_failure;
                let failing_session = provider.is_some()
                    && !refused
                    && (fresh_after_loop
                        || (provider.as_deref() == Some("antigravity")
                            && self.failed(thread_id, &status, count, needs_fresh_session)));
                if status == "completed"
                    && let Some(chats) = self.restarts.get_mut(&agent_id)
                {
                    chats.shift_remove(&chat);
                    if chats.is_empty() {
                        self.restarts.remove(&agent_id);
                    }
                }
                Ok(json!({"failingSession":failing_session,"freshAfterLoop":fresh_after_loop}))
            }
            Event::Completed {
                turn_id,
                quiet,
                follow_up,
            } => {
                if quiet {
                    insert_turn(&mut self.quiet, turn_id.clone());
                }
                if follow_up {
                    insert_turn(&mut self.follow_up, turn_id);
                }
                Ok(json!({}))
            }
            Event::Continues { turns } => {
                let quiet = !turns.is_empty()
                    && turns
                        .iter()
                        .all(|id| self.quiet.contains(id) || self.follow_up.contains(id));
                Ok(json!({"value":quiet}))
            }
            Event::KeepNote {
                turn_id,
                message_id,
            } => {
                self.results.entry(turn_id).or_default().insert(message_id);
                if self.results.len() > HISTORY {
                    self.results.shift_remove_index(0);
                }
                Ok(json!({}))
            }
            Event::HasNote {
                turn_id,
                message_id,
            } => {
                let found = self
                    .results
                    .get(&turn_id)
                    .is_some_and(|notes| notes.contains(&message_id));
                Ok(json!({"value":found}))
            }
        }
    }
}
