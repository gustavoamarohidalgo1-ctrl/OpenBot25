use crate::failure::{Failure, Outcome};
use crate::output::Output;
use crate::questions::{Question, approval_prefix, user_input_key};
use crate::schema::{Item, Terminal, text, usage};
use crate::{ids, schema};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

pub struct Prepared {
    pub call: u64,
    pub compact: bool,
    pub prompt: Option<crate::input::Prompt>,
    pub instructions: Option<String>,
    pub params: Value,
}

struct KnownItem {
    kind: String,
    revision: i64,
}

struct Turn {
    id: String,
    call: u64,
    compact: bool,
    answered: bool,
    items: HashMap<String, KnownItem>,
}

struct OpenQuestion {
    request_id: u64,
    question: Question,
}

pub struct Thread {
    pub id: String,
    pub roots: Vec<String>,
    pub instructions: String,
    instructions_sent: Option<String>,
    prepared: Option<Prepared>,
    turn: Option<Turn>,
    questions: Vec<OpenQuestion>,
    replayed: HashSet<String>,
}

impl Thread {
    pub fn new(id: String, roots: Vec<String>, instructions: String) -> Self {
        Thread {
            id,
            roots,
            instructions,
            instructions_sent: None,
            prepared: None,
            turn: None,
            questions: Vec::new(),
            replayed: HashSet::new(),
        }
    }
}

pub enum Read {
    Gap { after: String, next: String },
    TurnEnd(Terminal),
}

pub struct Session {
    output: Output,
    running: bool,
    reading: bool,
    next_number: u64,
    backlog: VecDeque<(String, Value)>,
    abandoned: HashSet<String>,
    pub thread: Option<Thread>,
}

impl Session {
    pub fn new(output: Output) -> Self {
        Session {
            output,
            running: false,
            reading: false,
            next_number: 0,
            backlog: VecDeque::new(),
            abandoned: HashSet::new(),
            thread: None,
        }
    }

    pub fn run(&mut self) {
        self.running = true;
    }

    pub fn stop(&mut self) {
        self.running = false;
    }

    pub fn fail(&mut self) {
        if std::mem::take(&mut self.running) {
            self.output.event("exit", json!({}));
        }
    }

    pub fn thread_id(&self) -> Result<&str, Failure> {
        self.open_thread().map(|thread| thread.id.as_str())
    }

    fn open_thread(&self) -> Result<&Thread, Failure> {
        self.thread
            .as_ref()
            .ok_or_else(|| Failure::known("museUnknownSession"))
    }

    pub fn idle_thread(&self) -> Result<&Thread, Failure> {
        let thread = self.open_thread()?;
        match thread.turn {
            Some(_) => Err(Failure::known("museBusy")),
            None => Ok(thread),
        }
    }

    pub fn active_turn(&self) -> Result<(String, Option<String>), Failure> {
        let thread = self.open_thread()?;
        let turn = thread.turn.as_ref().map(|turn| turn.id.clone());
        Ok((thread.id.clone(), turn))
    }

    fn number(&mut self) -> u64 {
        self.next_number += 1;
        self.next_number
    }

    pub fn prepare(
        &mut self,
        compact: bool,
        prompt: Option<crate::input::Prompt>,
        params: Value,
    ) -> Outcome {
        self.idle_thread()?;
        let call = self.number();
        let slash_command = prompt
            .as_ref()
            .is_some_and(crate::input::Prompt::is_slash_command);
        let Some(thread) = self.thread.as_mut() else {
            return Err(Failure::known("museUnknownSession"));
        };
        let instructions = Some(&thread.instructions)
            .filter(|text| !compact && !text.is_empty())
            .filter(|text| thread.instructions_sent.as_ref() != Some(text))
            .cloned();
        let resend = instructions.is_some();
        thread.prepared = Some(Prepared {
            call,
            compact,
            prompt,
            instructions,
            params,
        });
        Ok(json!({ "call": call, "slashCommand": slash_command, "resend": resend }))
    }

    pub fn begin_turn(&mut self, call: u64) -> Result<(String, Prepared), Failure> {
        self.idle_thread()?;
        let prepared = self
            .thread
            .as_mut()
            .and_then(|thread| thread.prepared.take())
            .filter(|prepared| prepared.call == call)
            .ok_or_else(|| Failure::known("museBusy"))?;
        let id = ids::mint();
        if let Some(thread) = self.thread.as_mut() {
            if prepared.instructions.is_some() {
                thread.instructions_sent = prepared.instructions.clone();
            }
            thread.turn = Some(Turn {
                id: id.clone(),
                call,
                compact: prepared.compact,
                answered: false,
                items: HashMap::new(),
            });
        }
        self.output.event(
            "turn",
            json!({ "method": "turn/started", "turnId": id, "status": "inProgress" }),
        );
        Ok((id, prepared))
    }

    pub fn turn_answered(&mut self, turn_id: &str, compact: bool, outcome: Outcome) -> Outcome {
        if self.abandoned.remove(turn_id) {
            return outcome;
        }
        if let Some(turn) = self.current_turn(turn_id) {
            turn.answered = true;
        }
        let refused = match &outcome {
            Err(failure) => failure.clone(),
            Ok(answer) if compact && text(answer, "status") != Some("accepted") => {
                Failure::known("museCompactRejected")
            }
            Ok(answer) if !compact && text(answer, "turnId") != Some(turn_id) => {
                if let Some(thread) = self.thread.as_mut() {
                    thread.turn = None;
                }
                self.fail();
                return Err(Failure::known("museTurnMismatch"));
            }
            Ok(_) => return outcome,
        };
        self.end_turn(turn_id, "failed");
        Err(refused)
    }

    pub fn abandon(&mut self, call: u64) {
        let turn = self.thread.as_ref().and_then(|thread| thread.turn.as_ref());
        if let Some(turn) = turn.filter(|turn| turn.call == call && !turn.answered) {
            let id = turn.id.clone();
            self.end_turn(&id, "failed");
            self.abandoned.insert(id);
        }
    }

    fn current_turn(&mut self, turn_id: &str) -> Option<&mut Turn> {
        let turn = self.thread.as_mut()?.turn.as_mut()?;
        (turn.id == turn_id).then_some(turn)
    }

    pub fn end_turn(&mut self, turn_id: &str, status: &str) {
        if self.current_turn(turn_id).is_none() {
            return;
        }
        let Some(thread) = self.thread.as_mut() else {
            return;
        };
        let compact = thread.turn.take().is_some_and(|turn| turn.compact);
        let resend = status == "failed" && !compact;
        if resend {
            thread.instructions_sent = None;
        }
        self.cancel_questions(|_| true);
        self.output.event(
            "turn",
            json!({
                "method": "turn/completed",
                "turnId": turn_id,
                "status": status,
                "resend": resend,
            }),
        );
    }

    fn cancel_questions(&mut self, cancelled: impl Fn(&str) -> bool) {
        let Some(thread) = self.thread.as_mut() else {
            return;
        };
        for closed in thread
            .questions
            .extract_if(.., |open| cancelled(&open.question.key()))
        {
            self.output
                .event("questionEnded", json!({ "requestId": closed.request_id }));
        }
    }

    pub fn question(&self, request_id: u64) -> Option<(&str, &Question)> {
        let thread = self.thread.as_ref()?;
        let open = thread
            .questions
            .iter()
            .find(|open| open.request_id == request_id)?;
        Some((&thread.id, &open.question))
    }

    fn ask(&mut self, question: Question) {
        let key = question.key();
        let known = |thread: &Thread| {
            thread
                .questions
                .iter()
                .any(|open| open.question.key() == key)
        };
        if self.thread.as_ref().is_none_or(known) {
            return;
        }
        if let Question::Approval { id, .. } = &question {
            let prefix = approval_prefix(id);
            self.cancel_questions(|key| key.starts_with(&prefix));
        }
        let request_id = self.number();
        let Some(thread) = self.thread.as_mut() else {
            return;
        };
        self.output.event(
            "question",
            json!({
                "requestId": request_id,
                "method": question.method(),
                "params": question.params(),
            }),
        );
        thread.questions.push(OpenQuestion {
            request_id,
            question,
        });
    }

    pub fn publish(&mut self, item: &Item) {
        let Some(turn) = self.thread.as_mut().and_then(|thread| thread.turn.as_mut()) else {
            return;
        };
        let other_turn = item.turn_id().is_some_and(|id| id != turn.id);
        let known = turn.items.get(item.id);
        if (other_turn && !turn.compact)
            || known.is_some_and(|known| known.revision >= item.revision)
        {
            return;
        }
        turn.items.insert(
            item.id.to_owned(),
            KnownItem {
                kind: item.kind.to_owned(),
                revision: item.revision,
            },
        );
        self.output.event(
            "item",
            json!({ "turnId": turn.id, "running": item.running(), "item": item.shown() }),
        );
    }

    fn receive_item(&mut self, item: &Item) {
        self.publish(item);
        if item.kind != "compaction" {
            return;
        }
        let completed = item.status == "completed";
        if completed {
            if let Some(thread) = self.thread.as_mut() {
                thread.instructions_sent = None;
            }
            self.output.event("compacted", json!({}));
        }
        let turn = self.thread.as_ref().and_then(|thread| thread.turn.as_ref());
        if let Some(turn) = turn.filter(|turn| turn.compact && !item.running()) {
            let done = completed && text(item.value, "outcome") != Some("noop");
            self.end_turn(&turn.id.clone(), if done { "completed" } else { "failed" });
        }
    }

    fn receive_delta(&mut self, params: &Value) {
        let turn = self.thread.as_ref().and_then(|thread| thread.turn.as_ref());
        let (Some(turn), Some(item_id), Some(delta)) =
            (turn, text(params, "itemId"), text(params, "delta"))
        else {
            return;
        };
        let Some(item) = turn.items.get(item_id) else {
            return;
        };
        let field = text(params, "field").unwrap_or("text");
        let method = match (item.kind.as_str(), field) {
            ("agentMessage", "text") => "item/agentMessage/delta",
            ("reasoning", _) => "item/reasoning/summaryTextDelta",
            _ => "item/commandExecution/outputDelta",
        };
        self.output.event(
            "delta",
            json!({
                "method": method,
                "turnId": turn.id,
                "itemId": item_id,
                "field": if field == "visibleOutput" { "output" } else { field },
                "delta": delta,
            }),
        );
    }

    fn end_of_turn(&self, params: &Value) -> Result<Option<Read>, Failure> {
        let terminal = Terminal::decode(params)?;
        let turn = self.thread.as_ref().and_then(|thread| thread.turn.as_ref());
        let current = turn.is_some_and(|turn| !turn.compact && turn.id == terminal.turn_id);
        Ok(current.then_some(Read::TurnEnd(terminal)))
    }

    pub fn finish_turn(&mut self, terminal: &Terminal, items: &[Value]) -> Result<(), Failure> {
        if self.current_turn(&terminal.turn_id).is_none() {
            return Ok(());
        }
        for item in items {
            self.publish(&Item::decode(item)?);
        }
        if terminal.failed {
            self.output.event(
                "turnError",
                json!({
                    "turnId": terminal.turn_id,
                    "message": terminal.message,
                    "unexplained": terminal.unexplained,
                }),
            );
        }
        self.end_turn(&terminal.turn_id, terminal.status);
        Ok(())
    }

    fn already_replayed(&mut self, params: &Value) -> bool {
        text(params, "viewCursor").is_some_and(|cursor| {
            self.thread
                .as_mut()
                .is_some_and(|thread| thread.replayed.remove(cursor))
        })
    }

    fn receive(&mut self, method: &str, params: &Value) -> Result<Option<Read>, Failure> {
        let thread_id = self.thread.as_ref().map(|thread| thread.id.as_str());
        if !self.running || thread_id.is_none() || text(params, "sessionId") != thread_id {
            return Ok(None);
        }
        match method {
            "view/gap" => {
                let cursor = |key: &str| {
                    text(params, key)
                        .filter(|cursor| !cursor.is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| Failure::required(key))
                };
                return Ok(Some(Read::Gap {
                    after: cursor("after")?,
                    next: cursor("next")?,
                }));
            }
            "turn/completed" => return self.end_of_turn(params),
            "approval/requested" | "approval/updated" => self.ask(Question::approval(params)?),
            "userInput/requested" => self.ask(Question::user_input(params)?),
            "approval/resolved" => {
                let prefix = approval_prefix(text(params, "approvalId").unwrap_or("null"));
                self.cancel_questions(|key| key.starts_with(&prefix));
            }
            "userInput/settled" => {
                let settled = user_input_key(text(params, "userInputId").unwrap_or("null"));
                self.cancel_questions(|key| key == settled);
            }
            "item/started" | "item/updated" | "item/completed" => {
                self.receive_item(&Item::in_event(params)?);
            }
            "item/delta" => self.receive_delta(params),
            "session/tokenUsage" => self.output.event("usage", usage(params)?),
            _ => {}
        }
        Ok(None)
    }

    pub fn receive_live(&mut self, method: String, params: Value) -> Option<Read> {
        self.backlog.push_back((method, params));
        if self.reading { None } else { self.next_read() }
    }

    pub fn receive_replayed(&mut self, event: &schema::Event) -> Result<Option<Read>, Failure> {
        self.receive(event.method, event.params)
    }

    pub fn note_replayed(&mut self, params: &Value) {
        let cursor = text(params, "viewCursor").filter(|cursor| !cursor.is_empty());
        if let (Some(thread), Some(cursor)) = (self.thread.as_mut(), cursor) {
            thread.replayed.insert(cursor.to_owned());
        }
    }

    pub fn next_read(&mut self) -> Option<Read> {
        self.reading = false;
        while let Some((method, params)) = self.backlog.pop_front() {
            if self.already_replayed(&params) {
                continue;
            }
            match self.receive(&method, &params) {
                Ok(None) => {}
                Ok(read) => {
                    self.reading = true;
                    return read;
                }
                Err(_) => self.fail(),
            }
        }
        None
    }
}
