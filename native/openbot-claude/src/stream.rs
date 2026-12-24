use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

type Units = Vec<u16>;

fn units(text: &str) -> Units {
    text.encode_utf16().collect()
}

fn wire(units: &[u16]) -> Value {
    Value::String(String::from_utf16_lossy(units))
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Update {
    Message,
    Stop {
        reason: String,
    },
    Blocked,
    Boundary,
    Flush,
    Text {
        text: String,
    },
    Thinking {
        key: String,
        text: String,
    },
    Snapshot {
        uuid: String,
        message_id: String,
        before: String,
        blocks: Vec<String>,
        text: String,
    },
    Result {
        structured: bool,
        text: String,
    },
    Finish,
}

#[derive(Default)]
pub struct Stream {
    turn_id: String,
    answer: Units,
    published: usize,
    last_narration: Option<(String, usize)>,
    narration_count: usize,
    boundary: bool,
    cut: bool,
    blocked: bool,
    thinking: Units,
    blocks: Vec<Units>,
    indices: HashMap<String, usize>,
    counts: HashMap<String, usize>,
    snapshots: HashSet<String>,
    messages: Vec<(String, Units)>,
    events: Vec<Value>,
}

impl Stream {
    fn completed(id: &str, text: &[u16], commentary: bool) -> Value {
        let mut item = json!({"id":id,"type":"agentMessage","text":wire(text)});
        if commentary {
            item["phase"] = json!("commentary");
        }
        json!({"method":"item/completed","params":{"item":item}})
    }

    fn flush(&mut self, suffix: &str) {
        if self.answer.len() == self.published {
            return;
        }
        let id = format!(
            "{}:narration:{}{}",
            self.turn_id, self.narration_count, suffix
        );
        self.events
            .push(Self::completed(&id, &self.answer[self.published..], true));
        self.last_narration = Some((id, self.published));
        self.narration_count += 1;
        self.published = self.answer.len();
    }

    fn reconcile(&mut self) {
        let complete: Units = self
            .messages
            .iter()
            .flat_map(|(_, text)| text.iter().copied())
            .collect();
        if complete.is_empty() || complete == self.answer {
            return;
        }
        if complete.starts_with(&self.answer[..self.published]) {
            self.answer = complete;
            return;
        }
        let Some((id, start)) = &self.last_narration else {
            return;
        };
        if !complete.starts_with(&self.answer[..*start]) {
            return;
        }
        let held = &self.answer[self.published..];
        let end = if complete.ends_with(held) {
            complete.len() - held.len()
        } else {
            complete.len()
        };
        if end <= *start || complete[*start..end] == self.answer[*start..self.published] {
            return;
        }
        self.events
            .push(Self::completed(id, &complete[*start..end], true));
        self.published = end;
        self.answer = complete;
    }

    fn message(&mut self, uuid: &str, text: Units) {
        if text.is_empty() {
            return;
        }
        if let Some((_, old)) = self.messages.iter_mut().find(|(id, _)| id == uuid) {
            *old = text;
        } else {
            self.messages.push((uuid.to_owned(), text));
        }
        self.reconcile();
    }

    fn close_blocked(&mut self) {
        if self.blocked {
            self.blocked = false;
            self.reconcile();
            self.flush("");
        }
    }

    fn emit_thinking(&mut self, delta: &[u16]) {
        if delta.is_empty() {
            return;
        }
        let id = format!("{}:reasoning", self.turn_id);
        if self.thinking.is_empty() {
            self.events
                .push(json!({"method":"item/started","params":{"item":{
                    "id":id,"type":"agentMessage","phase":"commentary"
                }}}));
        }
        self.thinking.extend_from_slice(delta);
        self.events.push(
            json!({"method":"item/agentMessage/delta","params":{"itemId":id,"delta":wire(delta)}}),
        );
    }

    fn thinking_block(&mut self, key: String, text: Units, append: bool) {
        if text.is_empty() {
            return;
        }
        if let Some(&index) = self.indices.get(&key) {
            if append {
                self.blocks[index].extend_from_slice(&text);
                if index + 1 == self.blocks.len() {
                    self.emit_thinking(&text);
                    return;
                }
            } else if self.blocks[index] == text {
                return;
            } else {
                self.blocks[index] = text;
            }
        } else {
            if append && !self.cut {
                self.flush("");
            }
            self.indices.insert(key, self.blocks.len());
            self.blocks.push(text);
        }
        let combined = self.blocks.join(&10u16);
        if let Some(delta) = combined.strip_prefix(self.thinking.as_slice()) {
            self.emit_thinking(delta);
        } else {
            self.thinking = combined;
        }
    }

    pub fn new(turn_id: &str) -> Self {
        Self {
            turn_id: turn_id.to_owned(),
            ..Self::default()
        }
    }

    pub fn has_text(&self) -> bool {
        !self.answer.is_empty()
    }

    pub fn update(&mut self, update: Value) -> Vec<Value> {
        if let Ok(update) = serde_json::from_value(update) {
            self.apply(update);
        }
        std::mem::take(&mut self.events)
    }

    fn apply(&mut self, update: Update) {
        match update {
            Update::Message => self.close_blocked(),
            Update::Stop { reason } => self.cut = reason == "max_tokens",
            Update::Blocked => self.blocked = true,
            Update::Boundary => self.boundary |= !self.cut,
            Update::Flush => self.flush(""),
            Update::Text { text } => {
                self.cut = false;
                if self.boundary {
                    self.boundary = false;
                    self.flush(":aside");
                }
                self.answer.extend(units(&text));
            }
            Update::Thinking { key, text } => self.thinking_block(key, units(&text), true),
            Update::Snapshot {
                uuid,
                message_id,
                before,
                blocks,
                text,
            } => {
                self.close_blocked();
                let prefix = units(&before);
                if !prefix.is_empty() {
                    self.message(&uuid, prefix);
                    self.flush("");
                }
                if self.snapshots.insert(uuid.clone()) {
                    let first = self.counts.entry(message_id.clone()).or_default();
                    let offset = *first;
                    *first += blocks.len();
                    for (i, content) in blocks.into_iter().enumerate() {
                        let key = format!("{message_id}:thinking:{}", offset + i);
                        self.thinking_block(key, units(&content), false);
                    }
                }
                self.message(&uuid, units(&text));
            }
            Update::Result { structured, text } => {
                self.reconcile();
                if structured || self.answer.is_empty() {
                    self.answer.extend(units(&text));
                }
            }
            Update::Finish => {
                if !self.thinking.is_empty() {
                    self.events.push(Self::completed(
                        &format!("{}:reasoning", self.turn_id),
                        &self.thinking,
                        true,
                    ));
                }
                self.events.push(Self::completed(
                    &format!("{}:assistant", self.turn_id),
                    &self.answer[self.published..],
                    false,
                ));
            }
        }
    }
}
