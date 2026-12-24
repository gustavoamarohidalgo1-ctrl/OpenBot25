use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
struct Request {
    op: String,
    path: String,
    #[serde(rename = "contentHex", default)]
    content_hex: String,
    #[serde(rename = "createDirectory", default)]
    create_directory: bool,
    #[serde(rename = "stampMs", default)]
    stamp_ms: i64,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn random_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut state = nanos ^ ((std::process::id() as u64) << 32) ^ count.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut out = String::new();
    for _ in 0..4 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push_str(&format!("{state:08x}"));
    }
    out
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    let raw = text.as_bytes();
    if !raw.len().is_multiple_of(2) {
        return Err("write".to_string());
    }
    let digit = |value: u8| -> Result<u8, String> {
        match value {
            b'0'..=b'9' => Ok(value - b'0'),
            b'a'..=b'f' => Ok(value - b'a' + 10),
            b'A'..=b'F' => Ok(value - b'A' + 10),
            _ => Err("write".to_string()),
        }
    };
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks(2) {
        bytes.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Ok(bytes)
}

fn open_create(path: &str) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|_| "write".to_string())
}

fn write_and_sync(path: &str, content: &[u8]) -> Result<(), String> {
    let mut file = open_create(path)?;
    file.write_all(content).map_err(|_| "write".to_string())?;
    file.sync_all().map_err(|_| "write".to_string())?;
    drop(file);
    Ok(())
}

fn create_parent(path: &str) -> Result<(), String> {
    let parent = Path::new(path).parent();
    match parent {
        Some(parent) if !parent.as_os_str().is_empty() => {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(parent).map_err(|_| "directory".to_string())
        }
        _ => Ok(()),
    }
}

fn remove_quiet(path: &str) {
    let _ = std::fs::remove_file(path);
}

fn write_atomic(path: &str, content: &[u8], create_directory: bool) -> Result<(), String> {
    if create_directory {
        create_parent(path)?;
    }
    let temporary = format!("{path}.{}.tmp", random_token());
    let written = write_and_sync(&temporary, content);
    if let Err(code) = written {
        remove_quiet(&temporary);
        return Err(code);
    }
    match std::fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            remove_quiet(&temporary);
            Err("rename".to_string())
        }
    }
}

#[cfg(windows)]
fn is_held(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 13 | 32))
}

#[cfg(not(windows))]
fn is_held(_error: &std::io::Error) -> bool {
    false
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read_held(path: &str) -> Value {
    let waits: [u64; 5] = [10, 50, 100, 250, 500];
    let mut attempt = 0usize;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => {
                let mut result = Map::new();
                result.insert("status".to_string(), Value::String("ok".to_string()));
                result.insert("contentsHex".to_string(), Value::String(to_hex(&bytes)));
                return Value::Object(result);
            }
            Err(error) => {
                if is_held(&error) && attempt < waits.len() {
                    std::thread::sleep(std::time::Duration::from_millis(waits[attempt]));
                    attempt += 1;
                    continue;
                }
                let mut result = Map::new();
                let status = if error.kind() == std::io::ErrorKind::NotFound {
                    "missing"
                } else {
                    "unreadable"
                };
                result.insert("status".to_string(), Value::String(status.to_string()));
                return Value::Object(result);
            }
        }
    }
}

fn set_aside_damaged(path: &str, stamp_ms: i64) {
    let _ = std::fs::rename(path, format!("{path}.corrupt-{stamp_ms}"));
}

fn run(request: Request) -> Result<Value, String> {
    match request.op.as_str() {
        "readHeld" => return Ok(read_held(&request.path)),
        "setAsideDamaged" => {
            set_aside_damaged(&request.path, request.stamp_ms);
            return Ok(Value::Object(Map::new()));
        }
        _ => {}
    }
    let content = decode_hex(&request.content_hex)?;
    match request.op.as_str() {
        "writeAtomic" => write_atomic(&request.path, &content, request.create_directory)?,
        "writeInPlace" => write_and_sync(&request.path, &content)?,
        _ => return Err("write".to_string()),
    }
    Ok(Value::Object(Map::new()))
}

fn main() {
    let stdin = io::stdin();
    let line = stdin.lock().lines().next();
    let Some(Ok(line)) = line else {
        return;
    };
    let answer = match serde_json::from_str::<Request>(&line) {
        Ok(request) => match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }),
            Err(code) => serde_json::json!({ "ok": false, "code": code }),
        },
        Err(error) => serde_json::json!({ "ok": false, "message": error.to_string() }),
    };
    let mut out = io::stdout();
    let _ = writeln!(out, "{answer}");
    let _ = out.flush();
}
