use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug)]
pub enum Failure {
    Sqlite { errcode: i32, message: String },
    Message(String),
    Text { key: String, params: Value, reason: Option<&'static str> },
    Refusal { reason: &'static str, data: Value },
    AfterMoving { times: Value, cause: Box<Failure> },
    File { code: String, syscall: &'static str, path: String, message: String },
}

pub type Outcome<T = Value> = Result<T, Failure>;

impl Failure {
    pub fn text(key: &str) -> Failure {
        Failure::Text { key: key.to_string(), params: Value::Null, reason: None }
    }

    pub fn text_with(key: &str, params: Value) -> Failure {
        Failure::Text { key: key.to_string(), params, reason: None }
    }

    pub fn because(self, reason: &'static str) -> Failure {
        match self {
            Failure::Text { key, params, .. } => Failure::Text { key, params, reason: Some(reason) },
            other => other,
        }
    }

    pub fn refusal(reason: &'static str, data: Value) -> Failure {
        Failure::Refusal { reason, data }
    }

    pub fn message(text: impl Into<String>) -> Failure {
        Failure::Message(text.into())
    }

    pub fn unknown(name: &str) -> Failure {
        Failure::Message(format!("Unknown store operation {name}"))
    }

    pub fn file(error: &std::io::Error, syscall: &'static str, path: &Path) -> Failure {
        let code = file_error_code(error);
        let path = path.to_string_lossy().into_owned();
        let message = format!("{code}: {}, {syscall} '{path}'", file_error_text(&code, error));
        Failure::File { code, syscall, path, message }
    }

    pub fn has_code(&self, codes: &[&str]) -> bool {
        matches!(self, Failure::File { code, .. } if codes.contains(&code.as_str()))
    }

    pub fn is_missing_file(&self) -> bool {
        self.has_code(&["ENOENT"])
    }

    pub fn to_value(&self) -> Value {
        match self {
            Failure::Sqlite { errcode, message } => json!({ "kind": "sqlite", "errcode": errcode, "message": message }),
            Failure::Message(message) => json!({ "kind": "message", "message": message }),
            Failure::Text { key, params, reason } => {
                json!({ "kind": "text", "key": key, "params": params, "reason": reason })
            }
            Failure::Refusal { reason, data } => json!({ "kind": "refusal", "reason": reason, "data": data }),
            Failure::AfterMoving { times, cause } => {
                let mut value = cause.to_value();
                value["data"] = json!({ "times": times });
                value
            }
            Failure::File { code, syscall, path, message } => {
                json!({ "kind": "file", "code": code, "syscall": syscall, "path": path, "message": message })
            }
        }
    }
}

fn file_error_code(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::PermissionDenied if cfg!(windows) || error.raw_os_error() == Some(1) => "EPERM",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::NotADirectory => "ENOTDIR",
        ErrorKind::IsADirectory => "EISDIR",
        ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        ErrorKind::StorageFull => "ENOSPC",
        ErrorKind::ReadOnlyFilesystem => "EROFS",
        ErrorKind::CrossesDevices => "EXDEV",
        ErrorKind::InvalidFilename => "ENAMETOOLONG",
        ErrorKind::ResourceBusy => "EBUSY",
        ErrorKind::QuotaExceeded => "EDQUOT",
        ErrorKind::InvalidInput => "EINVAL",
        _ if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) => "EBUSY",
        _ if cfg!(unix) && error.raw_os_error() == Some(23) => "ENFILE",
        _ if cfg!(unix) && error.raw_os_error() == Some(24) => "EMFILE",
        _ if matches!(error.raw_os_error(), Some(40 | 62)) => "ELOOP",
        _ => "EIO",
    }
    .to_string()
}

fn file_error_text(code: &str, error: &std::io::Error) -> String {
    match code {
        "ENOENT" => "no such file or directory".to_string(),
        "EPERM" => "operation not permitted".to_string(),
        "EACCES" => "permission denied".to_string(),
        "EEXIST" => "file already exists".to_string(),
        "ENOTDIR" => "not a directory".to_string(),
        "EISDIR" => "illegal operation on a directory".to_string(),
        "ENOTEMPTY" => "directory not empty".to_string(),
        "ENOSPC" => "no space left on device".to_string(),
        _ => error.to_string(),
    }
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Failure {
        match error {
            rusqlite::Error::SqliteFailure(code, message) => Failure::Sqlite {
                errcode: code.extended_code,
                message: message.unwrap_or_else(|| code.to_string()),
            },
            other => Failure::Message(other.to_string()),
        }
    }
}

impl From<serde_json::Error> for Failure {
    fn from(error: serde_json::Error) -> Failure {
        Failure::Message(error.to_string())
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure::Message(message)
    }
}
