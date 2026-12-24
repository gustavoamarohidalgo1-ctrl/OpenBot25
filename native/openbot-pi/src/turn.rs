use crate::paths::tool_file_paths;
use crate::protocol::{Failure, failure};
use crate::values::{
    Record, filled_text, first_utf16_units, flag, is_blank, list, now_ms, number, number_text,
    number_value, text, uuid,
};
use serde_json::{Value, json};
use std::collections::HashSet;

const COMMAND_LIMIT: usize = 100_000;
const HOUR_MS: u64 = 3_600_000;

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    Completed,
    Interrupted,
    Failed,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Completed => "completed",
            Status::Interrupted => "interrupted",
            Status::Failed => "failed",
        }
    }
}

pub struct Ending {
    pub status: Status,
    pub failure: Option<Failure>,
    pub exited: bool,
    pub handled_command: bool,
}

impl Ending {
    pub fn new(status: Status, failure: Option<Failure>) -> Ending {
        Ending {
            status,
            failure,
            exited: false,
            handled_command: false,
        }
    }
}

pub struct Turn {
    pub id: String,
    pub started_at: f64,
    message_index: u64,
    items: Vec<(String, Record)>,
    pub open_tools: HashSet<String>,
    pub stopped: bool,
    pub stalled: bool,
    failure: Option<Failure>,
    pub finishing: bool,
    pub last_activity: u64,
    pub waiting_on_user: usize,
    pub compacting: bool,
    pub unprompted: bool,
}

pub enum Change {
    Notify(&'static str, Record),
    CacheTtl(Option<u64>),
    Settled(Ending),
}

fn record(value: Value) -> Record {
    match value {
        Value::Object(record) => record,
        _ => Record::new(),
    }
}

fn item_change(method: &'static str, item: &Record) -> Change {
    Change::Notify(method, record(json!({ "item": item })))
}

fn plain_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| text(block, "type") == Some("text"))
            .filter_map(|block| text(block, "text"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn set_tool(item: &mut Record, tool: Option<&str>, arguments: Option<Value>, status: &str) {
    item.insert("type".into(), json!("dynamicToolCall"));
    item.insert("tool".into(), json!(tool));
    let command = arguments
        .as_ref()
        .filter(|_| matches!(tool, Some("bash" | "powershell")))
        .and_then(|arguments| filled_text(arguments, "command"))
        .map(|command| json!(first_utf16_units(command, COMMAND_LIMIT)));
    if let Some(arguments) = arguments {
        item.insert("arguments".into(), arguments);
    }
    if let Some(command) = command {
        item.insert("command".into(), command);
    }
    item.insert("status".into(), json!(status));
}

fn message_items(message: &Value, id: &str) -> Vec<(String, Record)> {
    let content = list(message, "content");
    let step = text(message, "stopReason") == Some("toolUse")
        || content
            .iter()
            .any(|block| text(block, "type") == Some("toolCall"));
    let phase = if step { "commentary" } else { "final_answer" };
    let mut items = Vec::new();
    for (index, block) in content.iter().enumerate() {
        let item = match text(block, "type") {
            Some("text") => text(block, "text").map(|text| {
                record(json!({
                    "id": format!("{id}:text:{index}"), "type": "agentMessage", "text": text, "phase": phase,
                }))
            }),
            Some("thinking") => text(block, "thinking").map(|text| {
                record(json!({
                    "id": format!("{id}:thinking:{index}"), "type": "reasoning", "text": text, "summary": [text],
                }))
            }),
            Some("toolCall") => {
                let call_id = text(block, "id")
                    .map_or_else(|| format!("{id}:tool:{index}"), str::to_string);
                let mut item = record(json!({ "id": call_id }));
                set_tool(
                    &mut item,
                    text(block, "name"),
                    block.get("arguments").cloned(),
                    "inProgress",
                );
                Some(item)
            }
            _ => None,
        };
        if let Some(item) = item {
            let item_id = item["id"].as_str().unwrap_or("").to_string();
            items.push((item_id, item));
        }
    }
    items
}

impl Turn {
    pub fn new(id: String, unprompted: bool) -> Turn {
        let now = now_ms();
        Turn {
            id,
            started_at: now as f64 / 1000.0,
            message_index: 0,
            items: Vec::new(),
            open_tools: HashSet::new(),
            stopped: false,
            stalled: false,
            failure: None,
            finishing: false,
            last_activity: now,
            waiting_on_user: 0,
            compacting: false,
            unprompted,
        }
    }

    pub fn accepts_steer(&self, expected: Option<&str>) -> bool {
        expected == Some(self.id.as_str()) && !self.stopped && !self.finishing
    }

    pub fn is_busy(&self) -> bool {
        !self.open_tools.is_empty() || self.waiting_on_user > 0 || self.compacting
    }

    pub fn add_user_message(&mut self, content: &str) {
        let id = format!("{}:user:{}", self.id, uuid());
        let item = record(json!({
            "id": id, "type": "userMessage", "content": [{ "type": "text", "text": content }],
        }));
        self.set_item(&id, item);
    }

    pub fn items(&self) -> Vec<&Record> {
        self.items.iter().map(|(_, item)| item).collect()
    }

    fn item(&self, id: &str) -> Option<&Record> {
        self.items
            .iter()
            .find(|(known, _)| known == id)
            .map(|(_, item)| item)
    }

    fn set_item(&mut self, id: &str, item: Record) {
        match self.items.iter_mut().find(|(known, _)| known == id) {
            Some((_, current)) => *current = item,
            None => self.items.push((id.to_string(), item)),
        }
    }

    pub fn complete_open_answers(&mut self) -> Vec<Change> {
        let prefix = format!("{}:message:{}:", self.id, self.message_index);
        let mut changes = Vec::new();
        for (id, item) in &mut self.items {
            let answers = id.starts_with(&prefix)
                && item.get("type").and_then(Value::as_str) == Some("agentMessage")
                && item
                    .get("text")
                    .and_then(Value::as_str)
                    .is_some_and(|text| !is_blank(text));
            if answers {
                item.insert("phase".into(), json!("final_answer"));
                changes.push(item_change("item/completed", item));
            }
        }
        changes
    }

    pub fn apply(&mut self, kind: &str, record: &Value, cwd: &str, home: &str) -> Vec<Change> {
        self.last_activity = now_ms();
        match kind {
            "agent_settled" => vec![Change::Settled(self.settled())],
            "compaction_start" | "compaction_end" => {
                self.compacting = kind == "compaction_start";
                Vec::new()
            }
            "message_update" => self.stream(&record["assistantMessageEvent"]),
            "message_end" if text(&record["message"], "role") == Some("assistant") => {
                self.end_message(&record["message"])
            }
            "tool_execution_start" => self.run_tool(record, false, cwd, home),
            "tool_execution_end" => self.run_tool(record, true, cwd, home),
            _ => Vec::new(),
        }
    }

    fn settled(&mut self) -> Ending {
        let failed = self.failure.take();
        if self.stalled {
            return Ending::new(Status::Failed, Some(failure("stalled", "")));
        }
        let status = match (self.stopped, &failed) {
            (true, _) => Status::Interrupted,
            (false, Some(_)) => Status::Failed,
            (false, None) => Status::Completed,
        };
        Ending::new(status, failed)
    }

    fn stream(&mut self, update: &Value) -> Vec<Change> {
        let (suffix, method, kind) = match text(update, "type") {
            Some("text_delta") => ("text", "item/agentMessage/delta", "agentMessage"),
            Some("thinking_delta") => ("thinking", "item/reasoning/summaryTextDelta", "reasoning"),
            _ => return Vec::new(),
        };
        let delta = text(update, "delta").unwrap_or("");
        let index = number_text(number(update, "contentIndex").unwrap_or(0.0));
        let id = format!(
            "{}:message:{}:{suffix}:{index}",
            self.id, self.message_index
        );
        let mut changes = Vec::new();
        if self.item(&id).is_none() {
            let mut item = record(json!({ "id": id, "type": kind }));
            if kind == "agentMessage" {
                item.insert("phase".into(), json!("commentary"));
            }
            item.insert("text".into(), json!(""));
            changes.push(item_change("item/started", &item));
            self.set_item(&id, item);
        }
        if let Some((_, item)) = self.items.iter_mut().find(|(known, _)| *known == id)
            && let Some(Value::String(content)) = item.get_mut("text")
        {
            content.push_str(delta);
        }
        changes.push(Change::Notify(
            method,
            record(json!({ "itemId": id, "delta": delta, "summaryIndex": 0 })),
        ));
        changes
    }

    fn end_message(&mut self, message: &Value) -> Vec<Change> {
        let mut changes = Vec::new();
        let usage = &message["usage"];
        let written = number(usage, "cacheWrite").unwrap_or(0.0);
        if written > 0.0 {
            let for_an_hour = number(usage, "cacheWrite1h").unwrap_or(0.0) >= written;
            changes.push(Change::CacheTtl(for_an_hour.then_some(HOUR_MS)));
        }
        let id = format!("{}:message:{}", self.id, self.message_index);
        self.message_index += 1;
        let streamed = format!("{id}:");
        self.items
            .retain(|(known, _)| !known.starts_with(&streamed));
        let stop = text(message, "stopReason");
        let tools_will_run = !matches!(stop, Some("error" | "aborted"));
        for (item_id, item) in message_items(message, &id) {
            if !(tools_will_run && item["type"] == "dynamicToolCall") {
                changes.push(item_change("item/completed", &item));
            }
            if !item_id.is_empty() {
                self.set_item(&item_id, item);
            }
        }
        self.failure = (stop == Some("error"))
            .then(|| failure("model", text(message, "errorMessage").unwrap_or("")));
        self.stopped |= stop == Some("aborted");
        changes
    }

    fn run_tool(&mut self, event: &Value, done: bool, cwd: &str, home: &str) -> Vec<Change> {
        let Some(id) = filled_text(event, "toolCallId") else {
            return Vec::new();
        };
        if done {
            self.open_tools.remove(id);
        } else {
            self.open_tools.insert(id.to_string());
        }
        let mut item = self.item(id).cloned().unwrap_or_default();
        item.insert("id".into(), json!(id));
        let tool = text(event, "toolName");
        let arguments = event
            .get("args")
            .filter(|arguments| !arguments.is_null())
            .or_else(|| item.get("arguments"))
            .cloned();
        let paths = tool_file_paths(tool, arguments.as_ref(), cwd, home);
        let status = match (done, flag(event, "isError")) {
            (false, _) => "inProgress",
            (true, true) => "failed",
            (true, false) => "completed",
        };
        set_tool(&mut item, tool, arguments, status);
        if done {
            let output = plain_text(&event["result"]["content"]);
            item.insert(
                "contentItems".into(),
                json!([{ "type": "inputText", "text": output }]),
            );
        }
        let mut params = record(json!({ "item": item }));
        if let Some(path) = paths {
            params.insert("filePaths".into(), json!([path]));
        }
        self.set_item(id, item);
        vec![Change::Notify(
            if done {
                "item/completed"
            } else {
                "item/started"
            },
            params,
        )]
    }
}

pub fn context_share(stats: &Value) -> Option<f64> {
    let usage = &stats["contextUsage"];
    let tokens = number(usage, "tokens").filter(|tokens| *tokens >= 0.0)?;
    let window = number(usage, "contextWindow").filter(|window| *window > 0.0)?;
    Some(tokens / window)
}

pub fn usage_changes(stats: &Value) -> Vec<Change> {
    let mut changes = Vec::new();
    if context_share(stats).is_some() {
        let usage = &stats["contextUsage"];
        changes.push(Change::Notify(
            "thread/tokenUsage/updated",
            record(json!({ "tokenUsage": {
                "last": { "totalTokens": usage["tokens"] },
                "modelContextWindow": usage["contextWindow"],
                "estimated": true,
            } })),
        ));
    }
    let count = |key| number(&stats["tokens"], key);
    if let (Some(input), Some(output), Some(read), Some(written)) = (
        count("input"),
        count("output"),
        count("cacheRead"),
        count("cacheWrite"),
    ) {
        let mut params = record(json!({ "usage": {
            "inputTokens": number_value(input + read + written),
            "outputTokens": number_value(output),
            "cachedReadTokens": number_value(read),
            "cachedWriteTokens": number_value(written),
        } }));
        if let Some(cost) = number(stats, "cost").filter(|cost| *cost >= 0.0) {
            params.insert("cost".into(), number_value(cost));
        }
        changes.push(Change::Notify("openbot/usage", params));
    }
    changes
}
