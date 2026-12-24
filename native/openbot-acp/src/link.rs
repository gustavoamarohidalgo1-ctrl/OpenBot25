use crate::base::{Fault, Outcome, Settled, Signal, flag_of, number_of, owned_text, text_of};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use tokio::sync::mpsc;

pub struct Link {
    out: mpsc::UnboundedSender<Value>,
    next: Cell<u64>,
    calls: RefCell<HashMap<String, Settled<Outcome<Value>>>>,
    closed: Cell<bool>,
}

struct OpenCall<'a> {
    link: &'a Link,
    id: String,
    answered: bool,
}

impl Drop for OpenCall<'_> {
    fn drop(&mut self) {
        self.link.calls.borrow_mut().remove(&self.id);
        if !self.answered {
            self.link.event(
                "callback",
                json!({ "callbackId": "", "method": "abort", "params": { "call": self.id } }),
            );
        }
    }
}

fn fault_kind(name: &str) -> &'static str {
    match name {
        "rpc" => "rpc",
        "timeout" => "timeout",
        "missingSession" => "missingSession",
        "signIn" => "signIn",
        _ => "error",
    }
}

pub fn read_fault(error: &Value) -> Fault {
    Fault {
        kind: fault_kind(text_of(error, "kind").unwrap_or("")),
        message: owned_text(error, "message").unwrap_or_default(),
        code: number_of(error, "code").map(|code| code as i64),
        data: if flag_of(error, "hasData") {
            Some(error.get("data").cloned().unwrap_or(Value::Null))
        } else {
            None
        },
        held: number_of(error, "held").map(|held| held as u64),
        extra: Value::Null,
    }
}

impl Link {
    pub fn new(out: mpsc::UnboundedSender<Value>) -> Rc<Self> {
        Rc::new(Link {
            out,
            next: Cell::new(1),
            calls: RefCell::default(),
            closed: Cell::new(false),
        })
    }
    pub fn send(&self, value: Value) {
        let _ = self.out.send(value);
    }
    pub fn event(&self, event: &str, params: Value) {
        self.send(json!({ "event": event, "params": params }));
    }
    pub fn notify(&self, method: &str, params: Value) {
        self.event(
            "notification",
            json!({ "method": method, "params": params }),
        );
    }
    pub fn tell(&self, method: &str, params: Value) {
        self.event(
            "callback",
            json!({ "callbackId": "", "method": method, "params": params }),
        );
    }
    pub fn settle(&self, id: &str, answer: Outcome<Value>) {
        let call = self.calls.borrow().get(id).cloned();
        if let Some(call) = call {
            call.done(answer);
        }
    }
    pub fn close(&self) {
        self.closed.set(true);
        let calls: Vec<_> = self.calls.borrow().values().cloned().collect();
        for call in calls {
            call.done(Err(Fault::text("ACP connection closed")));
        }
    }
    pub async fn call(&self, method: &str, params: Value) -> Outcome<Value> {
        self.ask(method, params, &[]).await
    }
    pub async fn ask(&self, method: &str, params: Value, signals: &[&Signal]) -> Outcome<Value> {
        if self.closed.get() {
            return Err(Fault::text("ACP connection closed"));
        }
        if signals.iter().any(|signal| signal.fired()) {
            return Err(Fault::text("The provider cancelled the request."));
        }
        let id = self.next.replace(self.next.get() + 1).to_string();
        let answer = Settled::new();
        self.calls.borrow_mut().insert(id.clone(), answer.clone());
        let mut open = OpenCall {
            link: self,
            id: id.clone(),
            answered: false,
        };
        self.event(
            "callback",
            json!({ "callbackId": id, "method": method, "params": params }),
        );
        let first = async {
            match signals {
                [] => std::future::pending::<Option<String>>().await,
                [only] => {
                    only.wait().await;
                    only.reason()
                }
                [left, right, ..] => tokio::select! {
                    biased;
                    _ = left.wait() => left.reason(),
                    _ = right.wait() => right.reason(),
                },
            }
        };
        tokio::select! {
            biased;
            result = answer.wait() => {
                open.answered = true;
                result
            }
            reason = first => {
                open.answered = true;
                self.event("callback", json!({ "callbackId": "", "method": "abort", "params": { "call": id, "reason": reason } }));
                Err(Fault::text("The provider cancelled the request."))
            }
        }
    }
    pub fn log(&self, level: &str, message: &str, fields: Value) {
        self.tell(
            "log",
            json!({ "level": level, "message": message, "fields": fields }),
        );
    }
}
