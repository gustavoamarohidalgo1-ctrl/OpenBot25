use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

const HISTORY_MESSAGE_CHARACTERS: usize = 2_000;
const HISTORY_CHARACTERS: usize = 24_000;

#[derive(Deserialize, Clone)]
struct HistoryFileInput {
    #[serde(default)]
    name: String,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Deserialize, Clone)]
struct HistoryEntryInput {
    #[serde(default)]
    id: String,
    #[serde(rename = "authorName", default)]
    author_name: String,
    #[serde(default)]
    text: String,
    #[serde(rename = "sentAt", default)]
    sent_at: String,
    #[serde(default)]
    files: Option<Vec<HistoryFileInput>>,
    #[serde(default)]
    direction: Option<String>,
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut take = units.len().min(limit);
    if take > 0 && take < units.len() && (0xd800..=0xdbff).contains(&units[take - 1]) {
        take -= 1;
    }
    String::from_utf16_lossy(&units[..take])
}

fn bounded_history(params: &Value) -> Result<Value, String> {
    let messages: Vec<HistoryEntryInput> =
        serde_json::from_value(params.get("messages").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
    let mut kept: Vec<Value> = Vec::new();
    let mut characters: usize = 0;
    for message in messages.iter().rev() {
        let text = if utf16_len(&message.text) > HISTORY_MESSAGE_CHARACTERS {
            let sliced = slice_utf16(&message.text, HISTORY_MESSAGE_CHARACTERS);
            format!("{sliced}…")
        } else {
            message.text.clone()
        };
        let files: Vec<Value> = message
            .files
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|file| {
                let mut item = json!({"name": file.name});
                if let Some(path) = file.path.as_deref().filter(|path| !path.is_empty()) {
                    item["path"] = json!(path);
                }
                item
            })
            .collect();
        let files_json = serde_json::to_string(&Value::Array(files.clone())).unwrap_or_default();
        characters += utf16_len(&message.id)
            + utf16_len(&text)
            + utf16_len(&message.author_name)
            + utf16_len(&files_json);
        if characters > HISTORY_CHARACTERS {
            break;
        }
        let mut entry = json!({
            "id": message.id,
            "author": message.author_name,
            "sentAt": message.sent_at,
            "text": text,
        });
        if !files.is_empty() {
            entry["files"] = json!(files);
        }
        if let Some(direction) = &message.direction {
            entry["direction"] = json!(direction);
        }
        kept.insert(0, entry);
    }
    Ok(json!({"messages": kept}))
}

fn dispatch(method: &str, params: Value) -> Result<Value, String> {
    match method {
        "boundedHistory" => bounded_history(&params),
        other => Err(format!("unknown method {other}")),
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    {
        let mut out = stdout.lock();
        let _ = writeln!(out, "{{\"kind\":\"ready\"}}");
        let _ = out.flush();
    }
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        let id = request.get("id").and_then(|value| value.as_u64()).unwrap_or(0);
        let method = request.get("method").and_then(|value| value.as_str()).unwrap_or_default().to_string();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let answer = match dispatch(&method, params) {
            Ok(result) => json!({"id": id, "result": result}),
            Err(message) => json!({"id": id, "error": {"message": message}}),
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{answer}");
        let _ = out.flush();
    }
}
