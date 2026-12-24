use serde_json::{Value, json};
use std::io::{Error, ErrorKind};

#[derive(Clone, Debug)]
pub struct Failure {
    kind: &'static str,
    message: String,
    code: Option<i64>,
    data_kind: Option<String>,
}

pub type Outcome = Result<Value, Failure>;

impl Failure {
    fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Failure {
            kind,
            message: message.into(),
            code: None,
            data_kind: None,
        }
    }

    pub fn known(key: &'static str) -> Self {
        Failure::new("known", key)
    }

    pub fn invalid_protocol() -> Self {
        Failure::known("museInvalidProtocol")
    }

    pub fn protocol(message: impl Into<String>) -> Self {
        Failure::new("protocol", message)
    }

    pub fn required(field: &str) -> Self {
        Failure::new("plain", format!("{field} is required."))
    }

    pub fn unknown_method(method: &str) -> Self {
        Failure::new("plain", format!("Unknown daemon method: {method}"))
    }

    pub fn timeout(method: &str) -> Self {
        Failure::new("timeout", method)
    }

    pub fn provider(message: String, code: i64, data_kind: String) -> Self {
        Failure {
            code: Some(code),
            data_kind: Some(data_kind),
            ..Failure::new("msp", message)
        }
    }

    pub fn spawn(program: &str, error: &Error) -> Self {
        match file_error(error) {
            Some((code, _)) => Failure::protocol(format!("spawn {program} {code}")),
            None => Failure::protocol(error.to_string()),
        }
    }

    pub fn file(path: &str, error: &Error) -> Self {
        let Some((code, text)) = file_error(error) else {
            return Failure::new("plain", error.to_string());
        };
        let subject = if error.kind() == ErrorKind::IsADirectory {
            "read".to_string()
        } else {
            format!("open '{path}'")
        };
        Failure {
            data_kind: Some(code.to_string()),
            ..Failure::new("file", format!("{code}: {text}, {subject}"))
        }
    }

    pub fn to_value(&self) -> Value {
        json!({
            "kind": self.kind,
            "message": self.message,
            "code": self.code,
            "dataKind": self.data_kind,
        })
    }
}

fn file_error(error: &Error) -> Option<(&'static str, &'static str)> {
    #[cfg(unix)]
    match error.raw_os_error() {
        Some(libc::EPERM) => return Some(("EPERM", "operation not permitted")),
        Some(libc::ELOOP) => return Some(("ELOOP", "too many symbolic links encountered")),
        Some(libc::EMFILE) => return Some(("EMFILE", "too many open files")),
        Some(libc::ENFILE) => return Some(("ENFILE", "file table overflow")),
        _ => {}
    }
    match error.kind() {
        ErrorKind::NotFound => Some(("ENOENT", "no such file or directory")),
        ErrorKind::NotADirectory => Some(("ENOTDIR", "not a directory")),
        ErrorKind::InvalidFilename => Some(("ENAMETOOLONG", "name too long")),
        ErrorKind::PermissionDenied => Some(("EACCES", "permission denied")),
        ErrorKind::IsADirectory => Some(("EISDIR", "illegal operation on a directory")),
        _ => None,
    }
}
