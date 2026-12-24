use crate::protocol::{Failure, refusal};
use crate::values::{parse_json, text};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

const FIRST_READ_BYTES: u64 = 65_536;

pub fn check(path: &str) -> Result<(), Failure> {
    let rooted = cfg!(windows) && path.starts_with(['/', '\\']);
    if !rooted && !Path::new(path).is_absolute() {
        return Err(refusal("missingSession"));
    }
    match std::fs::metadata(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Err(refusal("missingSession")),
        Err(_) => Err(refusal("unreadableSession")),
    }
}

pub fn is_gone(path: &str) -> bool {
    std::fs::metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

pub fn opens_at_start(path: &str) -> bool {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path)
        .and_then(|file| file.take(FIRST_READ_BYTES).read_to_end(&mut bytes));
    if read.is_err() {
        return false;
    }
    if bytes.is_empty() {
        return true;
    }
    let content = String::from_utf8_lossy(&bytes);
    let Some((line, _)) = content.split_once('\n') else {
        return false;
    };
    let Some(header) = parse_json(line).filter(|header| text(header, "type") == Some("session"))
    else {
        return false;
    };
    match header.get("cwd") {
        None => true,
        Some(cwd) => cwd
            .as_str()
            .is_some_and(|cwd| cwd.is_empty() || std::fs::metadata(cwd).is_ok()),
    }
}

pub fn keep_empty(path: &str) {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let _ = options.open(path).and_then(|mut file| file.flush());
}
