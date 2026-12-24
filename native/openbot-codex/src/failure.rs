use serde_json::{Map, Value, json};
use std::io::{Error, ErrorKind};

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub kind: &'static str,
    message: String,
    code: Option<Value>,
    data: Option<Value>,
    detail: Option<String>,
    errno: Option<&'static str>,
}

pub type Outcome = Result<Option<Value>, Failure>;

impl Failure {
    fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Failure {
            kind,
            message: message.into(),
            code: None,
            data: None,
            detail: None,
            errno: None,
        }
    }

    pub fn plain(message: impl Into<String>) -> Self {
        Failure::new("plain", message)
    }

    pub fn known(kind: &'static str) -> Self {
        Failure::new(kind, "")
    }

    pub fn not_running() -> Self {
        Failure::new("stopped", "Codex App Server is not running.")
    }

    pub fn timeout(method: &str) -> Self {
        Failure::new("timeout", method)
    }

    pub fn exit(message: String, detail: Option<String>) -> Self {
        Failure {
            detail,
            ..Failure::new("exitCode", message)
        }
    }

    pub fn spawn(program: &str, error: &Error) -> Self {
        let errno = match error.kind() {
            ErrorKind::NotFound => "ENOENT",
            ErrorKind::PermissionDenied => "EACCES",
            _ => return Failure::plain(error.to_string()),
        };
        Failure {
            errno: Some(errno),
            ..Failure::plain(format!("spawn {program} {errno}"))
        }
    }

    pub fn provider(error: &Map<String, Value>) -> Self {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Unknown error");
        let code = error.get("code").filter(|code| code.is_number()).cloned();
        Failure {
            code: Some(code.unwrap_or(Value::from(-1))),
            data: error.get("data").cloned(),
            ..Failure::new("appServer", message)
        }
    }

    pub fn is_closing(&self, thread_id: &str) -> bool {
        self.code.as_ref().and_then(Value::as_f64) == Some(-32_600.0)
            && self
                .message
                .starts_with(&format!("thread {thread_id} is closing;"))
    }

    pub fn to_value(&self) -> Value {
        json!({
            "kind": self.kind,
            "message": self.message,
            "code": self.code,
            "data": self.data,
            "detail": self.detail,
            "errno": self.errno,
        })
    }
}
