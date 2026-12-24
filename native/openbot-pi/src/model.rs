use crate::protocol::{Failure, refusal};
use crate::values::{list, text};
use serde_json::{Value, json};

#[derive(Clone, Default, serde::Deserialize)]
pub struct Choice {
    pub provider: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

pub struct Selection {
    pub provider: String,
    pub model_id: String,
}

fn decoded(model: &str) -> String {
    let Some(payload) = model.strip_prefix("b64:") else {
        return model.to_string();
    };
    let mut bytes = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for byte in payload.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => continue,
        };
        buffer = (buffer << 6) | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Choice {
    pub fn selection(&self) -> Result<Option<Selection>, Failure> {
        let Some(model) = self.model.as_deref().filter(|model| !model.is_empty()) else {
            return Ok(None);
        };
        if self.provider != "pi" {
            return Ok(Some(Selection {
                provider: self.provider.clone(),
                model_id: decoded(model),
            }));
        }
        match model.split_once('/') {
            Some((provider, model_id)) if !provider.is_empty() => Ok(Some(Selection {
                provider: provider.to_string(),
                model_id: decoded(model_id),
            })),
            _ => Err(refusal("invalidModel")),
        }
    }

    pub fn commands(&self) -> Result<Vec<Value>, Failure> {
        let mut commands: Vec<Value> = self
            .selection()?
            .map(|chosen| {
                json!({ "type": "set_model", "provider": chosen.provider, "modelId": chosen.model_id })
            })
            .into_iter()
            .collect();
        if let Some(effort) = self.effort.as_deref().filter(|effort| !effort.is_empty()) {
            let level = if effort == "none" { "off" } else { effort };
            commands.push(json!({ "type": "set_thinking_level", "level": level }));
        }
        Ok(commands)
    }
}

impl Selection {
    pub fn is_listed(&self, listed: &Value) -> bool {
        list(listed, "models").iter().any(|model| {
            text(model, "provider") == Some(&self.provider)
                && text(model, "id") == Some(&self.model_id)
        })
    }
}
