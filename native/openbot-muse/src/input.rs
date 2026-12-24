use crate::failure::Failure;
use crate::schema::text;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

pub struct Prompt {
    pub parts: Vec<Value>,
}

impl Prompt {
    pub async fn read(params: &Value) -> Result<Self, Failure> {
        let mut parts = Vec::new();
        let entries = params.get("input").and_then(Value::as_array);
        for entry in entries.into_iter().flatten() {
            if let Some(part) = prompt_part(entry).await? {
                parts.push(part);
            }
        }
        if parts.is_empty() {
            return Err(Failure::known("museEmptyInput"));
        }
        Ok(Prompt { parts })
    }

    pub fn is_slash_command(&self) -> bool {
        self.parts
            .first()
            .and_then(|part| text(part, "text"))
            .is_some_and(|text| text.starts_with('/'))
    }

    pub fn with_context(self, instructions: Option<String>, blocks: &Value) -> Vec<Value> {
        let blocks = blocks.as_array().into_iter().flatten();
        instructions
            .into_iter()
            .chain(blocks.filter_map(Value::as_str).map(str::to_owned))
            .map(|text| text_part(&text))
            .chain(self.parts)
            .collect()
    }
}

fn text_part(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

async fn prompt_part(entry: &Value) -> Result<Option<Value>, Failure> {
    let path = text(entry, "path");
    Ok(match (text(entry, "type"), path) {
        (Some("text"), _) => text(entry, "text").map(text_part),
        (Some("mention"), Some(path)) => Some(text_part(&format!("Attached local file: {path}"))),
        (Some("localImage"), Some(path)) => {
            let bytes = tokio::fs::read(path)
                .await
                .map_err(|error| Failure::file(path, &error))?;
            Some(json!({
                "type": "image",
                "base64Data": STANDARD.encode(bytes),
                "mediaType": text(entry, "mediaType"),
            }))
        }
        _ => None,
    })
}
