use crate::values::{filled_text, list, text};
use serde_json::{Value, json};

#[derive(Clone, serde::Deserialize)]
pub struct ConfirmLabels {
    pub yes: String,
    pub no: String,
}

pub struct Question {
    pub id: String,
    pub method: String,
    pub text: String,
    pub options: Vec<String>,
}

pub fn question(record: &Value, labels: Option<&ConfirmLabels>) -> Option<Question> {
    let id = filled_text(record, "id")?;
    let method = text(record, "method")?;
    if !matches!(method, "confirm" | "select" | "input" | "editor") {
        return None;
    }
    let options = match labels {
        Some(labels) if method == "confirm" => vec![labels.yes.clone(), labels.no.clone()],
        _ => list(record, "options")
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    };
    Some(Question {
        id: id.to_string(),
        method: method.to_string(),
        text: text(record, "message")
            .or_else(|| text(record, "title"))
            .unwrap_or("Pi")
            .to_string(),
        options,
    })
}

pub fn cancelled(id: &str) -> Value {
    json!({ "type": "extension_ui_response", "id": id, "cancelled": true })
}

pub fn answer(id: &str, method: &str, result: &Value, labels: &ConfirmLabels) -> Value {
    let chosen = result
        .get("answers")
        .and_then(|answers| answers.get(id))
        .and_then(|entry| list(entry, "answers").iter().find_map(Value::as_str));
    match chosen {
        None => cancelled(id),
        Some(chosen) if method == "confirm" => {
            json!({ "type": "extension_ui_response", "id": id, "confirmed": chosen == labels.yes })
        }
        Some(chosen) => json!({ "type": "extension_ui_response", "id": id, "value": chosen }),
    }
}

pub fn server_failures(message: &str, name_of: impl Fn(&str) -> Option<String>) -> Vec<Value> {
    if !message.starts_with("MCP servers need attention:") {
        return Vec::new();
    }
    message
        .split('\n')
        .filter_map(|line| {
            let content = line.trim_start();
            if content.len() == line.len() {
                return None;
            }
            let (key, state) = content.split_once(": ")?;
            let name = name_of(key)?;
            if state == "needs sign-in" {
                return Some(json!({
                    "name": name, "status": "failed", "error": "", "failureReason": "reauthenticationRequired",
                }));
            }
            let error = match state.strip_prefix("failed: ") {
                Some(error) => error,
                None if state == "failed" => "",
                None => return None,
            };
            Some(json!({ "name": name, "status": "failed", "error": error }))
        })
        .collect()
}
