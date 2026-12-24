use crate::base::*;
use crate::client::{Client, FireOnDrop, failure_text};
use crate::session::{Thread, Turn, TurnStart, Wake, WorkHold};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;

const POLL_MS: f64 = 2000.0;
const BACKGROUND_MS: f64 = 1_800_000.0;
const MAX_WORK_MS: f64 = 14_400_000.0;
const QUIET_AFTER_CHANGE_MS: f64 = 30_000.0;
const OWN_REPLY_ENDED_MS: f64 = 3000.0;
const OWN_REPLY_OPEN_MS: f64 = 120_000.0;
const HELD_WORK_POLL_MS: f64 = 60_000.0;
const UNPROMPTED_QUIET_MS: f64 = 15_000.0;

struct BackgroundLoad {
    client: Rc<Client>,
    thread: Rc<Thread>,
    token: String,
    _done: FireOnDrop,
}

impl Drop for BackgroundLoad {
    fn drop(&mut self) {
        let mut loads = self.client.background_loads.borrow_mut();
        if loads
            .get(&self.thread.id)
            .is_some_and(|(token, _)| *token == self.token)
        {
            loads.remove(&self.thread.id);
        }
        let mut replay = self.thread.background_replay.borrow_mut();
        if replay.as_ref().is_some_and(|held| held.same(&self._done.0)) {
            replay.take();
        }
    }
}

fn own_quiet(turn: &Turn) -> bool {
    let limit = if turn.data.get("ownReply") == "ended" {
        OWN_REPLY_ENDED_MS
    } else {
        OWN_REPLY_OPEN_MS
    };
    !turn.waits_on_user()
        && now_ms() - turn.last_activity.get() >= limit
        && turn
            .items()
            .iter()
            .all(|item| item["toolKind"] == "execute")
}

impl Client {
    async fn updated_at(&self, thread: &Thread) -> Outcome<Value> {
        let connection = self.connection_of(thread)?;
        let answer = self
            .timed(
                "session/list",
                connection.request("session/list", json!({ "cwd": thread.cwd })),
            )
            .await?;
        let sessions = answer
            .get("sessions")
            .and_then(Value::as_array)
            .ok_or_else(|| Fault::text("The ACP agent returned no session list."))?;
        let session = sessions
            .iter()
            .find(|session| session["sessionId"] == thread.id.as_str());
        Ok(session
            .and_then(|session| session.get("updatedAt"))
            .cloned()
            .unwrap_or(Value::Null))
    }
    pub async fn await_session_change(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
    ) -> &'static str {
        let until = now_ms() + BACKGROUND_MS;
        let mut before: Option<Value> = None;
        let mut changed_at: Option<f64> = None;
        while now_ms() < until {
            sleep_ms(POLL_MS).await;
            if !thread.open(turn) || turn.stopped() {
                return "none";
            }
            if !turn.steer_replies.borrow().is_empty() {
                return "steered";
            }
            match turn.data.string("ownReply").as_str() {
                "none" | "" => {}
                reply => {
                    if !own_quiet(turn) {
                        continue;
                    }
                    return if reply == "reported" {
                        "changed"
                    } else {
                        "replied"
                    };
                }
            }
            if let Some(at) = changed_at {
                if now_ms() - at >= QUIET_AFTER_CHANGE_MS {
                    return "changed";
                }
                continue;
            }
            let Ok(read) = self.updated_at(thread).await else {
                continue;
            };
            if read.is_null() {
                return "none";
            }
            if before.as_ref().is_some_and(|before| *before != read) {
                changed_at = Some(now_ms());
            }
            before = Some(read);
        }
        "none"
    }
    pub fn begin_unprompted(self: &Rc<Self>, thread: &Rc<Thread>) -> Rc<Turn> {
        self.begin_turn(
            thread,
            &uuid(),
            &TurnStart {
                unprompted: true,
                answer_optional: true,
                wake: false,
            },
        )
    }
    pub fn watch_background(self: &Rc<Self>, thread: &Rc<Thread>) {
        if !self.loads() {
            return;
        }
        let watching = thread.background_until.get() > 0.0;
        thread.background_until.set(now_ms() + BACKGROUND_MS);
        thread.background_since.set(now_ms());
        self.publish();
        if watching {
            return;
        }
        thread.disarm();
        let (client, thread) = (self.clone(), thread.clone());
        self.fork(async move { client.follow_background(&thread).await });
    }
    async fn follow_background(self: &Rc<Self>, thread: &Rc<Thread>) {
        let unprompted = || {
            thread
                .turn()
                .is_some_and(|turn| turn.data.flag("unprompted"))
        };
        while self.holds(thread)
            && (now_ms() < thread.background_until.get()
                || unprompted()
                || self.subagents_until(thread) > now_ms())
        {
            sleep_ms(POLL_MS).await;
            if !self.holds(thread) {
                break;
            }
            if (thread.turn().is_some() && !unprompted()) || self.is_opening(&thread.id) {
                continue;
            }
            let updated = if self.runs_subagents(thread) {
                Value::Null
            } else {
                self.updated_at(thread).await.unwrap_or(Value::Null)
            };
            if !updated.is_null()
                && thread.background_updated_at.borrow().as_ref() != Some(&updated)
            {
                let replayed = self
                    .replay_background(thread)
                    .await
                    .unwrap_or_else(|fault| {
                        self.say(format!(
                            "ACP background replay failed: {}",
                            failure_text(&fault)
                        ));
                        false
                    });
                if replayed {
                    *thread.background_updated_at.borrow_mut() = Some(updated);
                    thread
                        .background_until
                        .set(thread.background_until.get().max(now_ms() + BACKGROUND_MS));
                    self.publish();
                }
            }
            let Some(turn) = thread.turn().filter(|turn| {
                turn.data.flag("unprompted") && !turn.completing.get() && !turn.waits_on_user()
            }) else {
                continue;
            };
            let limit = if turn.data.count("toolItems") > 0 {
                self.open_limit()
            } else {
                UNPROMPTED_QUIET_MS
            };
            if now_ms() - turn.last_activity.get() >= limit {
                self.complete_turn(thread, &turn, "completed", None).await;
            }
        }
        thread.background_until.set(0.0);
        thread.background_since.set(0.0);
        thread.background_updated_at.borrow_mut().take();
        if self.holds(thread) && thread.turn().is_none() {
            self.mark_idle(thread);
        }
        self.publish();
    }
    async fn replay_background(self: &Rc<Self>, thread: &Rc<Thread>) -> Outcome<bool> {
        let prompted = thread
            .turn()
            .is_some_and(|turn| !turn.data.flag("unprompted"));
        if thread.background_replay.borrow().is_some() || self.is_opening(&thread.id) || prompted {
            return Ok(false);
        }
        let done = Signal::default();
        let token = uuid();
        *thread.background_replay.borrow_mut() = Some(done.clone());
        self.background_loads
            .borrow_mut()
            .insert(thread.id.clone(), (token.clone(), Vec::new()));
        let load = BackgroundLoad {
            client: self.clone(),
            thread: thread.clone(),
            token: token.clone(),
            _done: FireOnDrop(done),
        };
        let answer = self
            .connection_of(thread)?
            .begin("session/load", thread.restore_params())?;
        let (waiting, settled) = (answer.clone(), Settled::new());
        let inside = settled.clone();
        let (client, held) = (self.clone(), thread.clone());
        tokio::task::spawn_local(async move {
            let answered = waiting.wait().await.map(|_| {
                let loads = client.background_loads.borrow();
                loads
                    .get(&held.id)
                    .filter(|(owner, _)| *owner == load.token)
                    .map(|(_, updates)| updates.clone())
            });
            drop(load);
            inside.done(answered);
        });
        let loaded = self.timed("session/load", settled.wait()).await?;
        if self.holds(thread) {
            self.fold_background(thread, loaded.unwrap_or_default())
                .await;
        }
        Ok(true)
    }
    pub async fn await_background_replay(self: &Rc<Self>, thread: &Rc<Thread>) -> Outcome<()> {
        let Some(replay) = thread.background_replay.borrow().clone() else {
            return Ok(());
        };
        let limit = self.open_limit();
        let ended = within(limit, replay.wait()).await.is_some();
        if ended
            || !thread
                .background_replay
                .borrow()
                .as_ref()
                .is_some_and(|held| held.same(&replay))
        {
            return Ok(());
        }
        self.background_loads.borrow_mut().remove(&thread.id);
        replay.fire();
        thread.needs_resume.set(true);
        Err(self.open_timed_out("session/load", limit))
    }
    pub fn hold_for_work(self: &Rc<Self>, thread: &Rc<Thread>) {
        let now = now_ms();
        let held = thread.work_hold.replace(Some(Rc::new(WorkHold {
            since: now,
            changed_at: Cell::new(now),
        })));
        if held.is_some() {
            return;
        }
        let (client, thread) = (self.clone(), thread.clone());
        self.fork(async move { client.watch_held_work(&thread).await });
    }
    async fn watch_held_work(self: &Rc<Self>, thread: &Rc<Thread>) {
        let mut before: Option<Value> = None;
        loop {
            sleep_ms(HELD_WORK_POLL_MS).await;
            let Some(hold) = thread
                .work_hold
                .borrow()
                .clone()
                .filter(|_| self.holds(thread))
            else {
                return;
            };
            if thread.turn().is_some() {
                before = None;
            } else if let Ok(read) = self.updated_at(thread).await {
                if before.as_ref().is_some_and(|before| *before != read) {
                    hold.changed_at.set(now_ms());
                }
                before = Some(read);
            }
            let now = now_ms();
            if now - hold.changed_at.get() < BACKGROUND_MS && now - hold.since < MAX_WORK_MS {
                continue;
            }
            thread.work_hold.borrow_mut().take();
            if thread.turn().is_none() {
                self.mark_idle(thread);
            }
            self.publish();
            return;
        }
    }
    pub async fn watch_self_wake(self: &Rc<Self>, thread: &Rc<Thread>, wake: &Rc<Wake>) {
        let current = || {
            thread
                .wake
                .borrow()
                .as_ref()
                .is_some_and(|held| Rc::ptr_eq(held, wake))
        };
        let mut before: Option<Value> = None;
        let mut changed_at: Option<f64> = None;
        while now_ms() < wake.until {
            sleep_ms(POLL_MS).await;
            if !current() {
                return;
            }
            if thread.turn().is_some() || self.is_opening(&thread.id) {
                before = None;
                changed_at = None;
                continue;
            }
            if !self.holds(thread) || thread.needs_resume.get() {
                break;
            }
            let at = match changed_at {
                Some(at) => at,
                None => {
                    let Ok(read) = self.updated_at(thread).await else {
                        continue;
                    };
                    if read.is_null() {
                        break;
                    }
                    if before.as_ref().is_none_or(|before| *before == read) {
                        before = Some(read);
                        continue;
                    }
                    let now = now_ms();
                    changed_at = Some(now);
                    now
                }
            };
            if !wake.commands.is_empty() && now_ms() - at < QUIET_AFTER_CHANGE_MS {
                continue;
            }
            if !current() {
                return;
            }
            if thread.turn().is_some() || self.is_opening(&thread.id) {
                before = None;
                changed_at = None;
                continue;
            }
            if !self.holds(thread) || thread.needs_resume.get() {
                break;
            }
            self.start_wake_turn(thread, wake);
            return;
        }
        if current() {
            thread.wake.borrow_mut().take();
            self.show_command_wait(thread, false);
        }
    }
}
