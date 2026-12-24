use serde::Serialize;
use serde_json::{json, Map, Value};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(windows)]
use std::time::Duration;

#[derive(Debug)]
enum Fail {
    Refused(&'static str),
    Failed(&'static str, String),
}

impl Fail {
    fn refused(reason: &'static str) -> Self {
        Fail::Refused(reason)
    }
    fn failed(operation: &'static str, error: &io::Error) -> Self {
        Fail::Failed(operation, error.to_string())
    }
    fn to_error(&self) -> Value {
        match self {
            Fail::Refused(reason) => json!({"kind": "refused", "reason": reason}),
            Fail::Failed(operation, message) => json!({"kind": "failed", "operation": operation, "message": message}),
        }
    }
}

#[derive(Clone)]
struct FoundFile {
    file_name: String,
    path: PathBuf,
    size: u64,
    mode: u32,
}

fn is_path_inside(root: &Path, target: &Path) -> bool {
    target.strip_prefix(root).is_ok()
}

fn file_mode(metadata: &std::fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0o600
    }
}

fn find_file(workspace: &str, names: &[String]) -> Result<Option<FoundFile>, Fail> {
    let root = match std::fs::canonicalize(workspace) {
        Ok(root) => root,
        Err(_) => return Ok(None),
    };
    for file_name in names {
        let joined = root.join(file_name);
        let Ok(entry) = std::fs::symlink_metadata(&joined) else {
            continue;
        };
        let file_type = entry.file_type();
        if !(file_type.is_file() || file_type.is_symlink()) {
            continue;
        }
        let path = if file_type.is_file() {
            joined
        } else {
            match std::fs::canonicalize(&joined) {
                Ok(path) => path,
                Err(_) => continue,
            }
        };
        if !is_path_inside(&root, &path) {
            return Err(Fail::refused("outside"));
        }
        let Ok(target) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !target.file_type().is_file() {
            continue;
        }
        return Ok(Some(FoundFile {
            file_name: file_name.clone(),
            path,
            size: target.len(),
            mode: file_mode(&target),
        }));
    }
    Ok(None)
}

fn read_start(file: &FoundFile, limit: u64) -> Result<String, Fail> {
    let mut handle = std::fs::File::open(&file.path).map_err(|error| Fail::failed("read", &error))?;
    let size = handle
        .metadata()
        .map_err(|error| Fail::failed("read", &error))?
        .len();
    let length = std::cmp::min(size, limit) as usize;
    let mut buffer = vec![0u8; length];
    let mut read = 0usize;
    while read < length {
        match handle.read(&mut buffer[read..]) {
            Ok(0) => break,
            Ok(count) => read += count,
            Err(error) => return Err(Fail::failed("read", &error)),
        }
    }
    buffer.truncate(read);
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

fn editor_text(found: &Option<FoundFile>, read_limit: u64) -> Result<String, Fail> {
    let Some(file) = found else {
        return Ok(String::new());
    };
    if file.size > read_limit {
        return Err(Fail::refused("too-large"));
    }
    read_start(file, read_limit)
}

fn write_and_flush(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut handle = options.open(path)?;
    handle.write_all(content)?;
    handle.sync_all()?;
    Ok(())
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{}-{}", std::process::id(), nanos, counter)
}

fn write_file_atomically(path: &Path, content: &[u8]) -> Result<(), Fail> {
    let temporary = PathBuf::from(format!("{}.{}.tmp", path.display(), unique_suffix()));
    let result = (|| -> Result<(), Fail> {
        write_and_flush(&temporary, content).map_err(|error| Fail::failed("write", &error))?;
        #[cfg(windows)]
        {
            let waits = [10u64, 50, 100, 250, 500];
            let mut attempt = 0usize;
            loop {
                match std::fs::rename(&temporary, path) {
                    Ok(()) => break,
                    Err(error) => {
                        let held = matches!(
                            error.kind(),
                            io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock | io::ErrorKind::Uncategorized
                        );
                        if !held {
                            return Err(Fail::Failed("write", error.to_string()));
                        }
                        match waits.get(attempt) {
                            Some(wait) => {
                                std::thread::sleep(Duration::from_millis(*wait));
                                attempt += 1;
                            }
                            None => {
                                return write_and_flush(path, content)
                                    .map_err(|in_place| Fail::failed("write", &in_place));
                            }
                        }
                    }
                }
            }
            return Ok(());
        }
        #[cfg(not(windows))]
        {
            std::fs::rename(&temporary, path).map_err(|error| Fail::failed("write", &error))?;
            Ok(())
        }
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn set_permissions_mode(path: &Path, mode: u32) -> Result<(), Fail> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|error| Fail::failed("write", &error))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

fn str_field(params: &Map<String, Value>, key: &str) -> String {
    params.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string()
}

fn u64_field(params: &Map<String, Value>, key: &str) -> u64 {
    params.get(key).and_then(|v| v.as_u64()).unwrap_or(0)
}

fn str_array(params: &Map<String, Value>, key: &str) -> Vec<String> {
    params
        .get(key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn do_read(params: &Map<String, Value>) -> Result<Value, Fail> {
    let workspace = str_field(params, "workspace");
    let names = str_array(params, "names");
    let read_limit = u64_field(params, "readLimit");
    let found = find_file(&workspace, &names)?;
    let text = editor_text(&found, read_limit)?;
    Ok(json!({
        "fileName": found.as_ref().map(|file| file.file_name.clone()).unwrap_or_else(|| "AGENTS.md".to_string()),
        "exists": found.is_some(),
        "text": text,
    }))
}

fn do_reveal_path(params: &Map<String, Value>) -> Result<Value, Fail> {
    let workspace = str_field(params, "workspace");
    let names = str_array(params, "names");
    let found = find_file(&workspace, &names)?;
    Ok(json!({"path": found.map(|file| file.path.display().to_string()).unwrap_or(workspace)}))
}

fn do_save(params: &Map<String, Value>) -> Result<Value, Fail> {
    let workspace = str_field(params, "workspace");
    let text = str_field(params, "text");
    let expected = str_field(params, "expected");
    let names = str_array(params, "names");
    let read_limit = u64_field(params, "readLimit");
    let found = find_file(&workspace, &names)?;
    if editor_text(&found, read_limit)? != expected {
        return Err(Fail::refused("changed"));
    }
    let file_name = found
        .as_ref()
        .map(|file| file.file_name.clone())
        .unwrap_or_else(|| "AGENTS.md".to_string());
    let path = match &found {
        Some(file) => file.path.clone(),
        None => {
            let root = std::fs::canonicalize(&workspace).map_err(|error| Fail::failed("write", &error))?;
            root.join(&file_name)
        }
    };
    write_file_atomically(&path, text.as_bytes())?;
    if let Some(file) = &found
        && file.mode != 0o600
    {
        set_permissions_mode(&path, file.mode)?;
    }
    Ok(json!({"fileName": file_name, "exists": true, "text": text}))
}

fn do_missing(params: &Map<String, Value>) -> Result<Value, Fail> {
    let workspace = str_field(params, "workspace");
    let names = str_array(params, "names");
    let mut missing: Vec<String> = Vec::new();
    for name in &names {
        let joined = Path::new(&workspace).join(name);
        let is_missing = match std::fs::symlink_metadata(&joined) {
            Ok(_) => false,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        };
        if is_missing {
            missing.push(name.clone());
        }
    }
    Ok(json!({"missing": missing}))
}

fn cli_reads_file(workspace: &str, file: &FoundFile, cli_reads: &[String]) -> bool {
    if cli_reads.iter().any(|name| name == &file.file_name) {
        return true;
    }
    for name in cli_reads {
        if let Ok(path) = std::fs::canonicalize(Path::new(workspace).join(name))
            && path == file.path
        {
            return true;
        }
    }
    false
}

fn utf16_slice(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= limit {
        return text.to_string();
    }
    String::from_utf16_lossy(&units[..limit])
}

fn do_prompt(params: &Map<String, Value>) -> Result<Value, Fail> {
    let workspace = str_field(params, "workspace");
    let names = str_array(params, "names");
    let cli_reads = str_array(params, "cliReads");
    let limit = u64_field(params, "promptLimit") as usize;
    let bytes = u64_field(params, "promptBytes");
    let found = find_file(&workspace, &names).unwrap_or_default();
    let Some(file) = found else {
        return Ok(json!({"file": null}));
    };
    let raw = match read_start(&file, bytes) {
        Ok(text) => text,
        Err(_) => return Ok(json!({"file": null})),
    };
    let text = raw.trim();
    let truncated = text.encode_utf16().count() > limit || file.size > bytes;
    Ok(json!({
        "file": {
            "fileName": file.file_name,
            "text": utf16_slice(text, limit),
            "truncated": truncated,
            "readByCli": cli_reads_file(&workspace, &file, &cli_reads),
        }
    }))
}

fn dispatch(method: &str, params: &Map<String, Value>) -> Result<Value, Fail> {
    match method {
        "read" => do_read(params),
        "revealPath" => do_reveal_path(params),
        "save" => do_save(params),
        "missing" => do_missing(params),
        "prompt" => do_prompt(params),
        _ => Err(Fail::Failed("read", format!("unknown method {method}"))),
    }
}

#[derive(Serialize)]
struct ReplyOk {
    id: Value,
    result: Value,
}

#[derive(Serialize)]
struct ReplyErr {
    id: Value,
    error: Value,
}

fn main() {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let params = request
            .get("params")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let encoded = match dispatch(&method, &params) {
            Ok(result) => serde_json::to_string(&ReplyOk { id, result }).unwrap_or_default(),
            Err(fail) => serde_json::to_string(&ReplyErr {
                id,
                error: fail.to_error(),
            })
            .unwrap_or_default(),
        };
        if stdout.write_all(encoded.as_bytes()).is_err() || stdout.write_all(b"\n").is_err() {
            break;
        }
        if stdout.flush().is_err() {
            break;
        }
    }
}
