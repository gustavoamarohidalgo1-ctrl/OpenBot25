use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

#[derive(Clone, Debug, Serialize)]
pub struct Failure {
    pub kind: &'static str,
    pub message: String,
}

impl Failure {
    pub fn describe(&self) -> String {
        match self.kind {
            "timeout" => format!("Pi request timed out: {}", self.message),
            _ => format!("Error: {}", self.message),
        }
    }
}

pub type Answer = Result<Value, Failure>;

pub fn failure(kind: &'static str, message: impl Into<String>) -> Failure {
    Failure {
        kind,
        message: message.into(),
    }
}

pub fn refusal(kind: &'static str) -> Failure {
    failure(kind, kind)
}

#[derive(Clone)]
pub struct Output(pub mpsc::UnboundedSender<Value>);

impl Output {
    pub fn event(&self, event: &str, params: Value) {
        let _ = self.0.send(json!({ "event": event, "params": params }));
    }

    pub fn reply(&self, id: u64, answer: Answer) {
        let _ = self.0.send(match answer {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(error) => json!({ "id": id, "error": error }),
        });
    }
}
