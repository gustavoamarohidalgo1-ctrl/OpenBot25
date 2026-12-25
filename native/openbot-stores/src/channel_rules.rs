use crate::failure::{Failure, Outcome};
use crate::js_text::{js_trim, utf16_len};
use crate::lone_surrogates::stored_json;
use openbot_conversation_queries::{converted_conversation_message, is_conversation_message};
use rusqlite::Connection;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value, json};
use std::collections::{HashMap, HashSet};

const IDENTIFIER: usize = 128;
const ACCOUNT_NAME: usize = 120;
const CHANNEL_NAME: usize = 80;
const CHANNEL_TITLE: usize = 120;
const STORED_INSTRUCTIONS: usize = 32_000;
const CREATED_AT: usize = 80;
const IMAGE_URL: usize = 2_048;
const MEMBERS: usize = 500;
const LINKED_IDS: usize = 100;
const MESSAGE_TEXT: usize = 100_000;
const PATH: usize = 4_096;
const RESOURCES: usize = 64;
const FOLDERS: usize = 8;
const ICON_NAME: usize = 40;
const HUES: f64 = 360.0;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const INVALID_CHANNEL: &str = "Invalid channel response.";
const UNAVAILABLE: &str = "Native operation is unavailable.";
const TASK_STATES: [&str; 7] = ["queued", "running", "waiting", "paused", "completed", "failed", "cancelled"];

pub struct Document {
    pub text: String,
    pub value: Value,
}

impl Document {
    pub fn parse(text: impl Into<String>) -> Outcome<Document> {
        let text = text.into();
        Ok(Document { value: stored_json(&text)?, text })
    }

    pub fn of(value: Value) -> Document {
        Document { text: value.to_string(), value }
    }

    pub fn field(&self, key: &str) -> Outcome<&str> {
        field(&self.value, key)
    }

    pub fn raw(&self) -> Outcome<Box<RawValue>> {
        Ok(RawValue::from_string(self.text.clone())?)
    }
}

pub fn field<'a>(value: &'a Value, key: &str) -> Outcome<&'a str> {
    value[key].as_str().ok_or_else(|| Failure::message(format!("The channel data has no {key}.")))
}

pub fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn is_bounded(value: &Value, limit: usize) -> bool {
    value.as_str().is_some_and(|text| utf16_len(text) <= limit)
}

fn is_identifier(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty()) && is_bounded(value, IDENTIFIER)
}

fn is_whole(value: &Value, below: f64) -> bool {
    value.as_f64().is_some_and(|number| number.fract() == 0.0 && (0.0..below).contains(&number))
}

fn is_sequence(value: &Value) -> bool {
    is_whole(value, MAX_SAFE_INTEGER + 1.0)
}

fn is_identifier_list(value: &Value) -> bool {
    value.as_array().is_some_and(|items| {
        items.len() <= LINKED_IDS
            && items.iter().all(is_identifier)
            && items.iter().filter_map(Value::as_str).collect::<HashSet<_>>().len() == items.len()
    })
}

fn is_absent_or(value: Option<&Value>, check: impl Fn(&Value) -> bool) -> bool {
    value.is_none_or(check)
}

fn is_null_or(value: Option<&Value>, check: impl Fn(&Value) -> bool) -> bool {
    value.is_some_and(|value| value.is_null() || check(value))
}

fn is_member(value: &Value) -> bool {
    is_identifier(&value["agentId"])
}

fn has_member(channel: &Value, agent: &Value) -> bool {
    list(channel, "members").iter().any(|member| is_member(member) && &member["agentId"] == agent)
}

fn is_browser(value: &Value) -> bool {
    let keys = value.as_object().map_or(0, Map::len);
    match value["kind"].as_str() {
        Some("members" | "none") => keys == 1,
        Some("member") => keys == 2 && is_identifier(&value["agentId"]),
        _ => false,
    }
}

fn is_icon(value: &Value) -> bool {
    let has_name = value["name"].as_str().is_some_and(|name| {
        name.len() <= ICON_NAME
            && name.starts_with(|first: char| first.is_ascii_lowercase())
            && name.chars().all(|mark| mark.is_ascii_lowercase() || mark.is_ascii_digit() || mark == '-')
    });
    has_name && is_whole(&value["hue"], HUES)
}

pub fn is_folder_list(value: &Value) -> bool {
    value.as_array().is_some_and(|paths| {
        paths.len() <= FOLDERS && paths.iter().all(|path| path.as_str() != Some("") && is_bounded(path, PATH))
    })
}

fn with_current_draft(channel: Value) -> Value {
    let Some(purpose) = channel.get("purpose") else { return channel };
    let mut current = json!({ "title": "", "instructions": purpose.as_str().unwrap_or("") });
    for (key, value) in channel.as_object().into_iter().flatten().filter(|(key, _)| *key != "purpose") {
        current[key] = value.clone();
    }
    current
}

fn with_readable_fields(mut channel: Value) -> Value {
    let browser_is_readable = is_absent_or(channel.get("browser"), |browser| {
        is_browser(browser) && (browser["kind"] != "member" || has_member(&channel, &browser["agentId"]))
    });
    if !browser_is_readable {
        channel["browser"] = json!({ "kind": "none" });
    }
    let lead = &channel["leadAgentId"];
    if is_identifier(lead) && !has_member(&channel, lead) {
        let first = list(&channel, "members").iter().find(|member| is_member(member));
        channel["leadAgentId"] = first.map_or(Value::Null, |member| member["agentId"].clone());
    }
    let icon_is_readable = is_absent_or(channel.get("icon"), |icon| icon.is_null() || is_icon(icon));
    if let Some(fields) = channel.as_object_mut().filter(|_| !icon_is_readable) {
        fields.shift_remove("icon");
    }
    channel
}

fn is_channel(channel: &Value) -> bool {
    let members = list(channel, "members");
    let agents: HashSet<&str> = members.iter().filter_map(|member| member["agentId"].as_str()).collect();
    channel["members"].is_array()
        && members.len() <= MEMBERS
        && members.iter().all(is_member)
        && agents.len() == members.len()
        && is_bounded(&channel["name"], CHANNEL_NAME)
        && channel["name"].as_str().is_some_and(|name| !js_trim(name).is_empty())
        && is_bounded(&channel["title"], CHANNEL_TITLE)
        && is_bounded(&channel["instructions"], STORED_INSTRUCTIONS)
        && is_absent_or(channel.get("isolated"), Value::is_boolean)
        && is_null_or(channel.get("leadAgentId"), |lead| is_identifier(lead) && has_member(channel, lead))
        && is_identifier(&channel["id"])
        && channel["archived"].is_boolean()
        && is_sequence(&channel["revision"])
        && is_bounded(&channel["createdAt"], CREATED_AT)
        && is_absent_or(channel.get("imageUrl"), |url| url.is_null() || is_bounded(url, IMAGE_URL))
        && is_absent_or(channel.get("folders"), is_folder_list)
}

pub fn decode_channel(text: String) -> Outcome<Document> {
    let stored = Document::parse(text)?;
    if !stored.value.is_object() {
        return Err(Failure::message(INVALID_CHANNEL));
    }
    let current = Document::of(with_readable_fields(with_current_draft(stored.value.clone())));
    if !is_channel(&current.value) {
        return Err(Failure::message(INVALID_CHANNEL));
    }
    let stored_text = stored.value.to_string();
    Ok(if stored_text == current.text { stored } else { current })
}

pub fn browser_left_channel(channel: &Value) -> bool {
    let browser = &channel["browser"];
    browser["kind"] == "member"
        && !list(channel, "members").iter().any(|member| member["agentId"] == browser["agentId"])
}

pub fn is_channel_task(task: &Value) -> bool {
    let all = |keys: &[&str], check: fn(&Value) -> bool| keys.iter().all(|key| check(&task[*key]));
    all(&["id", "channelId", "rootTaskId", "requestMessageId"], is_identifier)
        && all(&["attachmentDraftIds", "sourceMessageIds", "dependencies"], is_identifier_list)
        && all(&["revision", "assignmentCount"], is_sequence)
        && is_null_or(task.get("parentTaskId"), is_identifier)
        && is_null_or(task.get("ownerAgentId"), is_identifier)
        && is_bounded(&task["instruction"], MESSAGE_TEXT)
        && is_bounded(&task["expectedResult"], MESSAGE_TEXT)
        && task["resources"].as_array().is_some_and(|resources| {
            resources.len() <= RESOURCES && resources.iter().all(|resource| is_bounded(resource, PATH))
        })
        && task["state"].as_str().is_some_and(|state| TASK_STATES.contains(&state))
        && is_null_or(task.get("error"), |error| is_bounded(error, MESSAGE_TEXT))
        && is_absent_or(task.get("seenDependencies"), is_identifier_list)
}

fn has_channel_message_fields(entry: &Value) -> bool {
    let author = &entry["author"];
    is_identifier(&entry["id"])
        && is_identifier(&entry["channelId"])
        && is_sequence(&entry["sequence"])
        && matches!(author["kind"].as_str(), Some("member" | "agent" | "coordinator"))
        && is_identifier(&author["id"])
        && is_bounded(&author["name"], ACCOUNT_NAME)
        && is_null_or(entry.get("taskId"), is_identifier)
        && entry["superseded"].is_boolean()
}

fn follows_contract(db: &Connection, rule: &str, value: &str) -> Outcome<bool> {
    let sql = format!("SELECT {rule}(?) = 1");
    Ok(db.prepare_cached(&sql)?.query_row([value], |row| row.get::<_, i64>(0))? == 1)
}

fn has_valid_reactions(db: &Connection, message: &Value) -> Outcome<bool> {
    let own = message["reaction"].as_str();
    let others = list(message, "reactions").iter().filter_map(|reaction| reaction["emoji"].as_str());
    for emoji in own.into_iter().chain(others) {
        if !follows_contract(db, "openbot_is_message_reaction", emoji)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn has_valid_ui_block(db: &Connection, message: &Value) -> Outcome<bool> {
    let check = |block: &Value| follows_contract(db, "openbot_is_ui_block", &block.to_string());
    message.get("uiBlock").map_or(Ok(true), check)
}

pub fn is_channel_message(db: &Connection, entry: &Value) -> Outcome<bool> {
    let message = &entry["message"];
    Ok(has_channel_message_fields(entry)
        && is_conversation_message(message)
        && has_valid_reactions(db, message)?
        && has_valid_ui_block(db, message)?)
}

pub fn readable_message(db: &Connection, text: &str) -> Outcome<Option<Value>> {
    let Ok(mut entry) = serde_json::from_str::<Value>(text) else { return Ok(None) };
    if is_channel_message(db, &entry)? {
        return Ok(Some(entry));
    }
    let Some(message) = converted_conversation_message(&entry["message"]) else { return Ok(None) };
    entry["message"] = message;
    Ok(is_channel_message(db, &entry)?.then_some(entry))
}

pub fn is_deleted(entry: &Value) -> bool {
    entry["deleted"] == true
}

pub fn has_same_model_content(before: &Value, after: &Value) -> bool {
    let content = |entry: &Value| {
        let shown = ["id", "author", "taskId"].map(|key| entry.get(key).map(Value::to_string));
        let message = &entry["message"];
        let said = ["replyToMessageId", "text", "attachments", "questionPrompt"];
        (shown, said.map(|key| message.get(key).map(Value::to_string)))
    };
    content(before) == content(after)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum AuthorKind {
    Member,
    Agent,
    Coordinator,
}

#[derive(Serialize, Deserialize)]
struct Author {
    kind: AuthorKind,
    id: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Speaker {
    User,
    Assistant,
    Agent,
    System,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EmptyMessage {
    id: String,
    author: Speaker,
    #[serde(skip_deserializing)]
    text: String,
    created_at: String,
    #[serde(skip_deserializing, default = "completed")]
    status: &'static str,
}

fn completed() -> &'static str {
    "completed"
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeletedMessage {
    id: String,
    channel_id: String,
    sequence: Number,
    author: Author,
    #[serde(deserialize_with = "Option::deserialize")]
    task_id: Option<String>,
    superseded: bool,
    #[serde(skip_deserializing, default = "deleted")]
    deleted: bool,
    message: EmptyMessage,
}

fn deleted() -> bool {
    true
}

pub fn deleted_message(entry: &Value) -> Outcome<Value> {
    let message = DeletedMessage::deserialize(entry).map_err(|_| Failure::message(UNAVAILABLE))?;
    Ok(serde_json::to_value(message)?)
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum AssignmentState {
    Queued,
    Starting,
    Running,
    Completed,
    Failed,
    Interrupted,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    pub id: String,
    channel_id: String,
    pub task_id: String,
    agent_id: String,
    task_revision: Number,
    #[serde(default, deserialize_with = "text_or_none")]
    request_message_id: Option<String>,
    #[serde(default = "host_resource", deserialize_with = "resources_or_host")]
    resources: Vec<String>,
    awaited_task_ids: Vec<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pending_revision: Option<Number>,
    #[serde(deserialize_with = "Option::deserialize")]
    pending_outcome: Option<String>,
    through_sequence: Number,
    summary_version: Number,
    #[serde(deserialize_with = "Option::deserialize")]
    pub delivery_id: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    turn_id: Option<String>,
    state: AssignmentState,
}

fn host_resource() -> Vec<String> {
    vec!["host".to_string()]
}

fn text_or_none<'de, D: Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    Value::deserialize(input).map(|value| value.as_str().map(str::to_string))
}

fn resources_or_host<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<String>, D::Error> {
    Value::deserialize(input).map(|value| Vec::deserialize(value).unwrap_or_else(|_| host_resource()))
}

pub fn decode_assignment(value: &Value) -> Outcome<Assignment> {
    Assignment::deserialize(value).map_err(|_| Failure::message(UNAVAILABLE))
}

pub fn stored_assignment(text: String) -> Outcome<Assignment> {
    decode_assignment(&stored_json(&text)?)
}

pub fn with_seen_dependencies(assignments: &[Assignment], tasks: &[Value]) -> Vec<Value> {
    let mut started = HashMap::new();
    let mut read = HashMap::new();
    for (order, assignment) in assignments.iter().enumerate() {
        started.insert(assignment.task_id.as_str(), order);
        for awaited in &assignment.awaited_task_ids {
            read.insert((assignment.task_id.as_str(), awaited.as_str()), order);
        }
    }
    let was_seen = |task: &str, dependency: &str| {
        read.get(&(task, dependency)).is_some_and(|at| started.get(dependency).is_none_or(|start| start < at))
    };
    let mut tasks = tasks.to_vec();
    for task in tasks.iter_mut().filter(|task| task["state"] == "waiting") {
        let id = task["id"].as_str().unwrap_or("");
        let dependencies = list(task, "dependencies").iter().filter_map(Value::as_str);
        let seen: Vec<&str> = dependencies.filter(|dependency| was_seen(id, dependency)).collect();
        if !seen.is_empty() {
            let seen = json!(seen);
            task["seenDependencies"] = seen;
        }
    }
    tasks
}

pub fn verbatim_part(text: &str) -> &str {
    let is_escaped = |mark: char| matches!(mark, '\0'..='\u{1f}' | '"' | '\\' | '\u{10000}'..);
    let mut longest = "";
    for part in text.split(is_escaped) {
        if utf16_len(part) > utf16_len(longest) {
            longest = part;
        }
    }
    longest
}

fn is_deletable(entry: &Value) -> bool {
    let has_text = |key: &str| entry[key].as_str().is_some_and(|text| !text.is_empty());
    has_text("id")
        && has_text("channelId")
        && entry["author"].is_object()
        && entry["message"].is_object()
        && entry["sequence"].is_number()
        && !is_deleted(entry)
}

pub fn without_message(mut event: Value, deleted: &Value) -> Option<Value> {
    let messages = event.get_mut("messages")?.as_array_mut()?;
    let mut is_changed = false;
    for entry in messages.iter_mut().filter(|entry| is_deletable(entry) && entry["id"] == deleted["id"]) {
        let mut replacement = deleted.clone();
        replacement["sequence"] = entry["sequence"].take();
        *entry = replacement;
        is_changed = true;
    }
    is_changed.then_some(event)
}

pub fn without_messages(mut event: Value) -> Outcome<Option<Value>> {
    let mut is_changed = false;
    let messages = event.get_mut("messages").and_then(Value::as_array_mut);
    for entry in messages.into_iter().flatten().filter(|entry| is_deletable(entry)) {
        *entry = deleted_message(entry)?;
        is_changed = true;
    }
    Ok(is_changed.then_some(event))
}

pub fn without_summary(mut event: Value) -> Option<Value> {
    let has_text = event["text"].as_str().is_some_and(|text| !text.is_empty());
    event["text"] = has_text.then(|| json!(""))?;
    Some(event)
}
