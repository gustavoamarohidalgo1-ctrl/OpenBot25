use crate::base::*;
use crate::client::{Client, helper, turn_logic};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use tokio::sync::Notify;
use tokio::task::spawn_local;

const QUEUE_LIMIT: usize = 256;

#[derive(Default)]
struct Cursor {
    turn: Option<String>,
    user_message: Option<String>,
    user_item: Option<String>,
    agent_item: Option<String>,
    has_output: bool,
    sequence: f64,
}

pub struct Replay {
    thread: String,
    items: String,
    token: String,
    durable: bool,
    cursor: RefCell<Cursor>,
    held: RefCell<indexmap::IndexMap<String, Value>>,
    queue: RefCell<VecDeque<Value>>,
    waiting: Cell<usize>,
    room: Notify,
    draining: Cell<bool>,
    source_done: Cell<bool>,
    stopped: Cell<bool>,
    has_updates: Cell<bool>,
    error: RefCell<Option<Fault>>,
    cancel: Signal,
    done: Signal,
    pub ended: Signal,
}

impl Replay {
    pub fn fail(&self, fault: Option<Fault>) {
        self.error.borrow_mut().get_or_insert_with(|| {
            fault.unwrap_or_else(|| Fault::text("ACP history replay was cancelled."))
        });
        self.stopped.set(true);
        self.empty();
        self.cancel.fire();
        self.settle();
    }
    fn empty(&self) {
        self.queue.borrow_mut().clear();
        self.waiting.set(0);
        self.room.notify_one();
    }
    fn halted(&self) -> bool {
        self.stopped.get() || self.error.borrow().is_some()
    }
    fn settle(&self) {
        if (self.source_done.get() || self.halted())
            && !self.draining.get()
            && self.queue.borrow().is_empty()
        {
            self.done.fire();
        }
    }
}

impl Client {
    pub async fn read_history(self: &Rc<Self>, request: &Value) -> Outcome<Value> {
        let token = owned_text(request, "token").unwrap_or_default();
        let stage = |stage: &str| {
            self.link
                .call("history.stage", json!({ "token": token, "stage": stage }))
        };
        let id = owned_text(request, "threadId").unwrap_or_default();
        let plan = stage("begin").await?;
        if flag_of(&plan, "done") {
            return Ok(Value::Null);
        }
        let durable = flag_of(&plan, "durable");
        let reads = flag_of(&plan, "reads") && durable;
        let read_stored = async || {
            if reads {
                stage("stored").await.map(|_| Value::Null)
            } else {
                Ok(Value::Null)
            }
        };
        let cwd = text_of(request, "cwd").filter(|cwd| !cwd.is_empty());
        let Some(cwd) = cwd else {
            return read_stored().await;
        };
        self.ensure_initialized(None).await?;
        let busy = || self.is_opening(&id) || self.turn_of(&id).is_some();
        if self.resumes() || !self.loads() || busy() {
            return read_stored().await;
        }
        let tools = self.link.call("visibleTools", json!({})).await?;
        if busy() {
            return read_stored().await;
        }
        let replay = Rc::new(Replay {
            thread: id.clone(),
            items: owned_text(request, "items").unwrap_or_default(),
            token: token.clone(),
            durable,
            cursor: RefCell::default(),
            held: RefCell::default(),
            queue: RefCell::default(),
            waiting: Cell::default(),
            room: Notify::new(),
            draining: Cell::default(),
            source_done: Cell::default(),
            stopped: Cell::default(),
            has_updates: Cell::default(),
            error: RefCell::default(),
            cancel: Signal::default(),
            done: Signal::default(),
            ended: Signal::default(),
        });
        self.replays.borrow_mut().insert(id.clone(), replay.clone());
        let params = json!({ "threadId": id, "cwd": cwd, "includeTurns": replay.items == "full", "dynamicTools": tools });
        let answer = async {
            if let Err(fault) = self.start_thread(params, true).await {
                return if fault.is("missingSession") {
                    read_stored().await
                } else {
                    Err(fault)
                };
            }
            self.finish_replay_turn(&replay).await;
            replay.source_done.set(true);
            replay.settle();
            replay.done.wait().await;
            if let Some(fault) = replay.error.borrow().clone() {
                return Err(fault);
            }
            if durable && (!flag_of(request, "providerOnly") || replay.has_updates.get()) {
                stage("replayed").await?;
            }
            Ok(Value::Null)
        }
        .await;
        replay.cancel.fire();
        if !replay.source_done.get() {
            replay.fail(None);
        }
        self.replays.borrow_mut().remove(&id);
        replay.ended.fire();
        if let Some(thread) = self.thread(&id).filter(|thread| thread.turn().is_none()) {
            self.mark_idle(&thread);
        }
        answer
    }
    async fn push_fragment(
        self: &Rc<Self>,
        replay: &Rc<Replay>,
        items: Vec<Value>,
        complete: bool,
    ) {
        while !replay.halted() && replay.waiting.get() >= QUEUE_LIMIT {
            if within(self.request_timeout(), replay.room.notified())
                .await
                .is_none()
            {
                replay.fail(Some(Fault::text("ACP history consumer is too slow.")));
            }
        }
        if replay.halted() {
            return;
        }
        let turn = replay.cursor.borrow().turn.clone();
        replay.waiting.set(replay.waiting.get() + 1);
        replay.queue.borrow_mut().push_back(
            json!({ "turnId": turn, "recordsOnly": true, "items": items, "complete": complete }),
        );
        if replay.draining.replace(true) {
            return;
        }
        let (client, replay) = (self.clone(), replay.clone());
        spawn_local(async move {
            while !replay.halted() {
                let fragment = replay.queue.borrow_mut().pop_front();
                let Some(fragment) = fragment else { break };
                let input = json!({ "token": replay.token, "threadId": replay.thread, "durable": replay.durable, "fragment": fragment });
                match client
                    .link
                    .ask("history.fragment", input, &[&replay.cancel])
                    .await
                {
                    Ok(more) => {
                        replay.waiting.set(replay.waiting.get().saturating_sub(1));
                        replay.room.notify_one();
                        if more != Value::Bool(true) {
                            replay.stopped.set(true);
                            replay.empty();
                        }
                    }
                    Err(fault) => replay.fail(Some(fault)),
                }
            }
            replay.draining.set(false);
            replay.settle();
        });
    }
    pub async fn replay_update(
        self: &Rc<Self>,
        replay: &Rc<Replay>,
        session: &str,
        update: &Value,
    ) {
        replay.has_updates.set(true);
        let message = text_of(update, "messageId").map(str::to_owned);
        let boundary = {
            let cursor = replay.cursor.borrow();
            turn_logic(
                "historyReplayBoundary",
                json!({
                    "sessionId": session,
                    "update": update,
                    "messageId": message,
                    "currentTurnId": cursor.turn,
                    "currentUserMessageId": cursor.user_message,
                    "turnHasOutput": cursor.has_output,
                    "turnSequence": cursor.sequence,
                }),
            )
        };
        let starts = flag_of(&boundary, "startsTurn");
        let action = text_of(&boundary, "action").unwrap_or("").to_owned();
        if starts || action == "newTurn" {
            if starts {
                self.finish_replay_turn(replay).await;
            }
            let mut cursor = replay.cursor.borrow_mut();
            cursor.sequence = number_of(&boundary, "turnSequence").unwrap_or(cursor.sequence);
            if let Some(turn) = owned_text(&boundary, "currentTurnId") {
                cursor.turn = Some(turn);
            }
            cursor.user_message = owned_text(&boundary, "messageId")
                .filter(|_| starts || flag_of(&boundary, "isUser"));
            cursor.user_item = None;
            cursor.agent_item = None;
        } else if action == "assignUser" {
            replay.cursor.borrow_mut().user_message = owned_text(&boundary, "messageId");
        }
        replay.cursor.borrow_mut().has_output = flag_of(&boundary, "turnHasOutput");
        if replay.items != "none" {
            self.replay_item(replay, update).await;
        }
    }
    async fn replay_item(self: &Rc<Self>, replay: &Rc<Replay>, update: &Value) {
        let content = update
            .get("content")
            .filter(|content| content["type"] == "text");
        let text = content.and_then(|content| text_of(content, "text"));
        let mut effective = json!(text);
        let mut context = false;
        if let Some(text) = text.filter(|_| update["sessionUpdate"] == "user_message_chunk") {
            let read = self
                .link
                .call("rule", json!({ "name": "turnContextText", "args": [text] }))
                .await
                .unwrap_or(Value::Null);
            if let Some(shown) = text_of(&read, "text") {
                context = true;
                effective = json!(shown);
            }
        }
        let plan = {
            let cursor = replay.cursor.borrow();
            turn_logic(
                "historyReplayUpdate",
                json!({
                    "update": update,
                    "hasTurnContextBlock": context,
                    "effectiveText": effective,
                    "currentTurnId": cursor.turn,
                    "currentUserItemId": cursor.user_item,
                    "currentAgentItemId": cursor.agent_item,
                    "items": replay.held.borrow().iter().map(|(id, item)| json!([id, item])).collect::<Vec<_>>(),
                    "stopped": replay.stopped.get(),
                    "error": replay.error.borrow().is_some(),
                    "queueLimit": QUEUE_LIMIT,
                }),
            )
        };
        if flag_of(&plan, "flushFirst") {
            self.flush_replay(replay).await;
        }
        match text_of(&plan, "action") {
            Some("abort") => {
                replay.fail(Some(Fault::text(
                    "ACP history replay has too many active items.",
                )));
                return;
            }
            Some("ignore") | None => return,
            Some(_) => {}
        }
        let Some(id) = owned_text(&plan["item"], "id") else {
            return;
        };
        replay.held.borrow_mut().insert(id, plan["item"].clone());
        {
            let mut cursor = replay.cursor.borrow_mut();
            if let Some(user) = plan.get("setUserItemId") {
                cursor.user_item = user.as_str().map(str::to_owned);
            }
            if let Some(agent) = plan.get("setAgentItemId") {
                cursor.agent_item = agent.as_str().map(str::to_owned);
            }
        }
        if let Some(id) = text_of(&plan, "flushItemId").filter(|id| !id.is_empty()) {
            self.flush_replay_item(replay, id).await;
        }
    }
    async fn flush_replay(self: &Rc<Self>, replay: &Rc<Replay>) {
        let ids: Vec<String> = replay.held.borrow().keys().cloned().collect();
        for id in ids {
            if replay.halted() {
                return;
            }
            self.flush_replay_item(replay, &id).await;
        }
    }
    async fn flush_replay_item(self: &Rc<Self>, replay: &Rc<Replay>, id: &str) {
        if replay.cursor.borrow().turn.is_none() {
            return;
        }
        let Some(item) = replay.held.borrow_mut().shift_remove(id) else {
            return;
        };
        let items = if self.has("leadingTaggedThoughts") {
            thought_items(item)
        } else {
            vec![item]
        };
        self.push_fragment(replay, items, false).await;
    }
    async fn finish_replay_turn(self: &Rc<Self>, replay: &Rc<Replay>) {
        if replay.cursor.borrow().turn.is_none() {
            return;
        }
        self.flush_replay(replay).await;
        self.push_fragment(replay, Vec::new(), true).await;
        replay.held.borrow_mut().clear();
        let sequence = replay.cursor.borrow().sequence;
        *replay.cursor.borrow_mut() = Cursor {
            sequence,
            ..Cursor::default()
        };
    }
}

fn thought_items(item: Value) -> Vec<Value> {
    let parts = text_of(&item, "text")
        .filter(|text| !text.is_empty())
        .and_then(crate::thoughts::split_leading_thought);
    let input = json!({
        "item": item,
        "thought": parts.as_ref().map(|(thought, _)| thought),
        "answer": parts.as_ref().map(|(_, answer)| answer),
    });
    match helper("leadingThoughtItems", input) {
        Value::Array(items) => items,
        _ => vec![item],
    }
}
