use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

const MAX_HOME_SKILLS: usize = 200;
const MAX_SKILL_FILE_BYTES: u64 = 256 * 1024;

#[derive(Deserialize)]
struct Request {
    root: String,
    mode: String,
}

fn join(root: &str, parts: &[&str]) -> PathBuf {
    let mut path = PathBuf::from(root);
    for part in parts {
        path.push(part);
    }
    path
}

fn sorted_skill_names(root: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

fn has_skill_file(root: &str, name: &str) -> bool {
    fs::metadata(join(root, &[name, "SKILL.md"])).is_ok_and(|metadata| metadata.is_file())
}

fn scan_names(root: &str) -> Vec<String> {
    sorted_skill_names(root).into_iter().filter(|name| has_skill_file(root, name)).collect()
}

fn scan_user_names(root: &str) -> Vec<String> {
    scan_names(root)
        .into_iter()
        .filter(|name| !name.contains(".openbot-"))
        .filter(|name| fs::metadata(join(root, &[name, ".openbot-managed.json"])).is_err())
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn scan_list(root: &str) -> Vec<Value> {
    let mut candidates = Vec::new();
    for name in scan_names(root).into_iter().take(MAX_HOME_SKILLS) {
        let directory = join(root, &[&name]);
        let file = join(root, &[&name, "SKILL.md"]);
        let Ok(metadata) = fs::metadata(&file) else { continue };
        if metadata.len() > MAX_SKILL_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&file) else { continue };
        let mut entry = Map::new();
        entry.insert("slug".to_string(), Value::String(name));
        entry.insert("directory".to_string(), Value::String(directory.to_string_lossy().into_owned()));
        entry.insert("file".to_string(), Value::String(file.to_string_lossy().into_owned()));
        entry.insert("textHex".to_string(), Value::String(to_hex(&bytes)));
        candidates.push(Value::Object(entry));
    }
    candidates
}

fn run(request: Request) -> Result<Value, String> {
    let mut result = Map::new();
    match request.mode.as_str() {
        "names" => {
            result.insert("names".to_string(), Value::Array(scan_names(&request.root).into_iter().map(Value::String).collect()));
        }
        "userNames" => {
            result.insert("names".to_string(), Value::Array(scan_user_names(&request.root).into_iter().map(Value::String).collect()));
        }
        "list" => {
            result.insert("candidates".to_string(), Value::Array(scan_list(&request.root)));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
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
            Err(message) => serde_json::json!({ "ok": false, "message": message }),
        },
        Err(error) => serde_json::json!({ "ok": false, "message": error.to_string() }),
    };
    let mut out = io::stdout();
    let _ = writeln!(out, "{answer}");
    let _ = out.flush();
}
