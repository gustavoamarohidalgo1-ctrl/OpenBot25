use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::raw::c_char;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

fn decode_hex(text: &str) -> Result<Vec<u8>, &'static str> {
    let raw = text.as_bytes();
    if !raw.len().is_multiple_of(2) {
        return Err("write");
    }
    let digit = |value: u8| -> Result<u8, &'static str> {
        match value {
            b'0'..=b'9' => Ok(value - b'0'),
            b'a'..=b'f' => Ok(value - b'a' + 10),
            b'A'..=b'F' => Ok(value - b'A' + 10),
            _ => Err("write"),
        }
    };
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks(2) {
        bytes.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Ok(bytes)
}

fn open_create(path: &str) -> Result<File, &'static str> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|_| "write")
}

fn write_and_sync(path: &str, content: &[u8]) -> Result<(), &'static str> {
    let mut file = open_create(path)?;
    file.write_all(content).map_err(|_| "write")?;
    file.sync_all().map_err(|_| "write")?;
    drop(file);
    Ok(())
}

fn create_parent(path: &str) -> Result<(), &'static str> {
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
            builder.create(parent).map_err(|_| "directory")
        }
        _ => Ok(()),
    }
}

fn remove_quiet(path: &str) {
    let _ = std::fs::remove_file(path);
}

fn write_atomic(path: &str, content: &[u8], create_directory: bool) -> Result<(), &'static str> {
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
            Err("rename")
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

fn read_held(path: &str) -> Value {
    let waits: [u64; 5] = [10, 50, 100, 250, 500];
    let mut attempt = 0usize;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => {
                let mut result = Map::new();
                result.insert("status".to_string(), Value::String("ok".to_string()));
                result.insert(
                    "contents".to_string(),
                    Value::String(String::from_utf8_lossy(&bytes).into_owned()),
                );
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

fn ok_response(result: Value) -> Value {
    let mut out = Map::new();
    out.insert("ok".to_string(), Value::Bool(true));
    out.insert("result".to_string(), result);
    Value::Object(out)
}

fn err_response(code: &str) -> Value {
    let mut out = Map::new();
    out.insert("ok".to_string(), Value::Bool(false));
    out.insert("code".to_string(), Value::String(code.to_string()));
    Value::Object(out)
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let path = record.get("path")?.as_str()?;
    match op {
        "readHeld" => Some(ok_response(read_held(path))),
        "setAsideDamaged" => {
            let stamp_ms = record.get("stampMs").and_then(Value::as_i64).unwrap_or(0);
            set_aside_damaged(path, stamp_ms);
            Some(ok_response(Value::Object(Map::new())))
        }
        "writeAtomic" | "writeInPlace" => {
            let content = if let Some(utf8) = record.get("contentUtf8").and_then(Value::as_str) {
                utf8.as_bytes().to_vec()
            } else if let Some(hex) = record.get("contentHex").and_then(Value::as_str) {
                match decode_hex(hex) {
                    Ok(bytes) => bytes,
                    Err(code) => return Some(err_response(code)),
                }
            } else {
                return Some(err_response("write"));
            };
            let outcome = if op == "writeAtomic" {
                let create_directory = record
                    .get("createDirectory")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                write_atomic(path, &content, create_directory)
            } else {
                write_and_sync(path, &content)
            };
            match outcome {
                Ok(()) => Some(ok_response(Value::Object(Map::new()))),
                Err(code) => Some(err_response(code)),
            }
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_atomic_file_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_reads_and_sets_aside_utf8_file() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("openbot-atomic-file-test-{stamp}"));
        let file = root.join("sub").join("estado-ñ.json");
        let file_str = file.to_string_lossy().into_owned();

        let write_resp = dispatch(&serde_json::json!({
            "op": "writeAtomic",
            "path": file_str,
            "contentUtf8": "{\"ok\":\"café\"}",
            "createDirectory": true
        }))
        .unwrap();
        assert_eq!(write_resp["ok"], true);

        let read_resp = dispatch(&serde_json::json!({
            "op": "readHeld",
            "path": file_str
        }))
        .unwrap();
        assert_eq!(read_resp["result"]["status"], "ok");
        assert_eq!(read_resp["result"]["contents"], "{\"ok\":\"café\"}");

        let aside_resp = dispatch(&serde_json::json!({
            "op": "setAsideDamaged",
            "path": file_str,
            "stampMs": 12345
        }))
        .unwrap();
        assert_eq!(aside_resp["ok"], true);

        let missing_resp = dispatch(&serde_json::json!({
            "op": "readHeld",
            "path": file_str
        }))
        .unwrap();
        assert_eq!(missing_resp["result"]["status"], "missing");

        let _ = std::fs::remove_dir_all(&root);
    }
}
