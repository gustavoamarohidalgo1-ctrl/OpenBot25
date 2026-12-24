use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Limits {
    identifier: usize,
    files: usize,
    conversations: usize,
    agents: usize,
}

impl Limits {
    fn permits(&self, id: &str) -> bool {
        !id.is_empty() && id.encode_utf16().count() <= self.identifier
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread<'a> {
    thread_id: &'a str,
    agent_id: &'a str,
    bytes: f64,
    message_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File<'a> {
    path: &'a str,
    source: &'a str,
    agent_id: Option<&'a str>,
    #[serde(borrow)]
    thread_ids: Vec<&'a str>,
    bytes: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Host<'a> {
    #[serde(borrow)]
    by_workspace: Vec<(&'a str, f64)>,
    #[serde(borrow)]
    agents: Vec<(&'a str, &'a str)>,
    database: f64,
    downloads: f64,
    caches: f64,
    runtimes: f64,
    logs: f64,
    complete: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Workspace<'a> {
    agent_id: &'a str,
    bytes: f64,
    complete: bool,
}

#[derive(Deserialize)]
struct Scan<'a> {
    #[serde(borrow)]
    threads: Vec<Thread<'a>>,
    #[serde(borrow)]
    files: Vec<File<'a>>,
    #[serde(borrow)]
    host: Option<Host<'a>>,
    #[serde(borrow)]
    workspace: Option<Workspace<'a>>,
    #[serde(borrow)]
    clearable: Vec<&'a str>,
    limits: Limits,
}

#[derive(Default)]
struct Files<'a> {
    count: usize,
    positions: HashMap<&'a str, usize>,
    sizes: Vec<f64>,
}

impl<'a> Files<'a> {
    fn add(&mut self, file: &File<'a>) {
        self.count += 1;
        let index = *self.positions.entry(file.path).or_insert(self.sizes.len());
        if index == self.sizes.len() {
            self.sizes.push(file.bytes);
        } else {
            self.sizes[index] = file.bytes;
        }
    }

    fn bytes(&self) -> f64 {
        self.sizes.iter().sum()
    }
}

#[derive(Default)]
struct Agent<'a> {
    conversations: usize,
    chat_bytes: f64,
    files: Files<'a>,
}

impl Agent<'_> {
    fn row(&self, id: &str, workspace: f64) -> (f64, Value) {
        let bytes = workspace + self.files.bytes() + self.chat_bytes;
        (
            bytes,
            json!({
                "agentId": id,
                "bytes": bytes,
                "fileCount": self.files.count,
                "conversationCount": self.conversations,
            }),
        )
    }
}

fn ranked(mut rows: Vec<(f64, Value)>, limit: usize, truncated: &mut bool) -> Vec<Value> {
    *truncated |= rows.len() > limit;
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    rows.into_iter().take(limit).map(|(_, row)| row).collect()
}

pub(super) fn account(request: &Value) -> Option<Value> {
    let scan = Scan::deserialize(request).ok()?;
    let limits = &scan.limits;
    let mut agents = HashMap::<&str, Agent>::new();
    let mut thread_agents = HashMap::new();
    let mut chat_bytes = 0.0;
    for thread in &scan.threads {
        thread_agents.insert(thread.thread_id, thread.agent_id);
        let agent = agents.entry(thread.agent_id).or_default();
        agent.conversations += 1;
        agent.chat_bytes += thread.bytes;
        chat_bytes += thread.bytes;
    }

    let mut by_thread = HashMap::<&str, Files>::new();
    let mut attachments = Files::default();
    let mut generated = Files::default();
    let mut owners = HashSet::new();
    for file in &scan.files {
        match file.source {
            "attachment" => attachments.add(file),
            "generated" => generated.add(file),
            _ => return None,
        }
        owners.clear();
        if file.thread_ids.is_empty() {
            owners.extend(file.agent_id);
        }
        for &thread in &file.thread_ids {
            by_thread.entry(thread).or_default().add(file);
            if let Some(&id) = thread_agents.get(thread) {
                owners.insert(id);
            }
        }
        for &id in &owners {
            agents.entry(id).or_default().files.add(file);
        }
    }

    let mut truncated = scan.files.len() > limits.files;
    let mut order: Vec<_> = (0..scan.files.len()).collect();
    order.sort_by(|&a, &b| scan.files[b].bytes.total_cmp(&scan.files[a].bytes));
    if scan.host.is_none() {
        order.truncate(limits.files);
    }
    let mut conversations = Vec::new();
    for thread in &scan.threads {
        if !limits.permits(thread.thread_id) || !limits.permits(thread.agent_id) {
            continue;
        }
        let files = by_thread.remove(thread.thread_id).unwrap_or_default();
        let bytes = thread.bytes + files.bytes();
        conversations.push((
            bytes,
            json!({
                "id": thread.thread_id,
                "agentId": thread.agent_id,
                "messageCount": thread.message_count,
                "bytes": bytes,
                "fileCount": files.count,
            }),
        ));
    }

    let category = |name: &str, bytes: f64| json!({"category": name, "bytes": bytes, "removable": scan.clearable.contains(&name)});
    let mut breakdown = Vec::new();
    let mut rows = Vec::new();
    if let Some(host) = &scan.host {
        truncated |= !host.complete;
        let workspace_bytes = host.by_workspace.iter().map(|(_, size)| size).sum();
        breakdown.push(category("workspaces", workspace_bytes));
        let workspaces: HashMap<_, _> = host.by_workspace.iter().copied().collect();
        for &(id, path) in &host.agents {
            if limits.permits(id) {
                let workspace = workspaces.get(path).copied().unwrap_or_default();
                rows.push(agents.entry(id).or_default().row(id, workspace));
            }
        }
        chat_bytes = host.database;
    } else if let Some(workspace) = &scan.workspace {
        truncated |= !workspace.complete;
        breakdown.push(category("workspaces", workspace.bytes));
        let id = workspace.agent_id;
        rows.push(agents.entry(id).or_default().row(id, workspace.bytes));
    }
    breakdown.push(category("attachments", attachments.bytes()));
    breakdown.push(category("generated", generated.bytes()));
    breakdown.push(category("chats", chat_bytes));
    if let Some(host) = &scan.host {
        breakdown.push(category("downloads", host.downloads));
        breakdown.push(category("caches", host.caches));
        breakdown.push(category("runtimes", host.runtimes));
        breakdown.push(category("logs", host.logs));
    }
    let agents = ranked(rows, limits.agents, &mut truncated);
    let conversations = ranked(conversations, limits.conversations, &mut truncated);
    Some(json!({
        "breakdown": breakdown,
        "agents": agents,
        "conversations": conversations,
        "order": order,
        "truncated": truncated,
    }))
}

pub(super) fn library(request: &Value) -> Option<Value> {
    let limit = usize::try_from(request.get("limit")?.as_u64()?).ok()?;
    let members = Vec::<bool>::deserialize(request.get("members")?).ok()?;
    let reserved = members.iter().filter(|&&member| member).take(limit).count();
    let mut remaining = [limit - reserved, reserved];
    let mut indices = Vec::new();
    for (index, member) in members.into_iter().enumerate() {
        let room = &mut remaining[usize::from(member)];
        if *room > 0 {
            *room -= 1;
            indices.push(index);
        }
    }
    Some(json!({"indices": indices}))
}

fn text_at<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

fn nullable_text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<Option<&'a str>> {
    match object.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text.as_str())),
        _ => None,
    }
}

fn wire_id(value: Option<&str>, identifier: usize) -> Option<String> {
    value
        .filter(|text| !text.is_empty() && text.encode_utf16().count() <= identifier)
        .map(str::to_string)
}

fn utf16_prefix(text: &str, limit: usize) -> String {
    let mut units = 0;
    let mut out = String::new();
    for character in text.chars() {
        let next = character.len_utf16();
        if units + next > limit {
            break;
        }
        out.push(character);
        units += next;
    }
    out
}

pub(super) fn file_selection(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let scope = text_at(record, "scope")?;
    let agent_id = nullable_text(record, "agentId")?;
    let files = record.get("files")?.as_array()?;
    let placements = record.get("placements")?.as_array()?;
    let threads = record.get("threads")?.as_array()?;
    let channel_messages = record.get("channelMessages")?.as_array()?;
    let mut thread_agents = HashMap::<&str, &str>::new();
    for thread in threads {
        let object = thread.as_object()?;
        thread_agents.insert(text_at(object, "threadId")?, text_at(object, "agentId")?);
    }
    let mut channel_message = HashMap::<&str, &str>::new();
    for entry in channel_messages {
        let object = entry.as_object()?;
        channel_message.insert(text_at(object, "attachmentId")?, text_at(object, "messageId")?);
    }
    let mut by_attachment = HashMap::<&str, Vec<(&str, Value)>>::new();
    for placement in placements {
        let object = placement.as_object()?;
        let attachment_id = text_at(object, "attachmentId")?;
        let created_at = text_at(object, "createdAt")?;
        by_attachment
            .entry(attachment_id)
            .or_default()
            .push((created_at, placement.clone()));
    }
    for list in by_attachment.values_mut() {
        list.sort_by(|left, right| left.0.cmp(right.0));
    }
    let mut seen = HashSet::<String>::new();
    let mut selected = Vec::new();
    for file in files {
        let stored = file.as_object()?;
        let attachment = stored.get("attachment")?.as_object()?;
        let attachment_id = text_at(attachment, "id")?;
        if seen.contains(attachment_id) {
            continue;
        }
        let stored_agent = nullable_text(stored, "agentId")?;
        let shown = by_attachment.get(attachment_id).map(Vec::as_slice).unwrap_or(&[]);
        let in_scope = scope == "host"
            || !shown.is_empty()
            || (scope == "agent" && agent_id.is_some() && stored_agent == agent_id)
            || channel_message.contains_key(attachment_id);
        if !in_scope {
            continue;
        }
        seen.insert(attachment_id.to_string());
        let placement = shown.first().map(|(_, value)| value);
        let placement_thread = match placement {
            Some(value) => Some(text_at(value.as_object()?, "threadId")?),
            None => None,
        };
        let thread_agent = placement_thread.and_then(|thread| thread_agents.get(thread).copied());
        let resolved_agent = if scope == "agent" {
            agent_id
        } else {
            thread_agent.or(stored_agent)
        };
        let mut thread_ids = Vec::new();
        let mut thread_seen = HashSet::new();
        for (_, placement_value) in shown {
            let object = placement_value.as_object()?;
            let thread_id = text_at(object, "threadId")?;
            if thread_seen.insert(thread_id) {
                thread_ids.push(Value::String(thread_id.to_string()));
            }
        }
        let channel_message_id = match channel_message.get(attachment_id) {
            Some(message_id) => Value::String((*message_id).to_string()),
            None => Value::Null,
        };
        let agent_value = match resolved_agent {
            Some(text) => Value::String(text.to_string()),
            None => Value::Null,
        };
        selected.push(json!({
            "stored": file.clone(),
            "placement": placement.cloned().unwrap_or(Value::Null),
            "threadIds": thread_ids,
            "channelMessageId": channel_message_id,
            "agentId": agent_value,
        }));
    }
    Some(json!({"selected": selected}))
}

pub(super) fn placement_groups(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let placements = record.get("placements")?.as_array()?;
    let thread_ids = record.get("threadIds")?.as_array()?;
    let known_threads: HashSet<&str> = thread_ids
        .iter()
        .map(|entry| entry.as_str())
        .collect::<Option<HashSet<&str>>>()?;
    let mut order: Vec<&str> = Vec::new();
    let mut groups = HashMap::<&str, Vec<Value>>::new();
    for placement in placements {
        let object = placement.as_object()?;
        let thread_id = text_at(object, "threadId")?;
        if !known_threads.contains(thread_id) {
            continue;
        }
        let attachment_id = text_at(object, "attachmentId")?;
        if !groups.contains_key(attachment_id) {
            order.push(attachment_id);
        }
        groups
            .entry(attachment_id)
            .or_default()
            .push(placement.clone());
    }
    let entries: Vec<Value> = order
        .into_iter()
        .map(|attachment_id| {
            json!([
                attachment_id,
                groups.remove(attachment_id).unwrap_or_default()
            ])
        })
        .collect();
    Some(json!({"groups": entries}))
}

pub(super) fn file_rows(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let scanned_at = text_at(record, "scannedAt")?;
    let limits = record.get("limits")?.as_object()?;
    let title_limit = usize::try_from(limits.get("title")?.as_u64()?).ok()?;
    let identifier_limit = usize::try_from(limits.get("identifier")?.as_u64()?).ok()?;
    let files = record.get("files")?.as_array()?;
    let threads = record.get("threads")?.as_array()?;
    let workflows = record.get("workflows")?.as_array()?;
    let mut thread_titles = HashMap::<&str, &str>::new();
    for thread in threads {
        let object = thread.as_object()?;
        thread_titles.insert(text_at(object, "threadId")?, text_at(object, "title")?);
    }
    let mut workflow_owners = HashMap::<&str, Value>::new();
    for entry in workflows {
        let object = entry.as_object()?;
        let attachment_id = text_at(object, "attachmentId")?;
        let mut owner = Map::new();
        owner.insert("workflow".to_string(), object.get("workflow")?.clone());
        let created = nullable_text(object, "createdAt")?;
        owner.insert(
            "createdAt".to_string(),
            match created {
                Some(text) => Value::String(text.to_string()),
                None => Value::Null,
            },
        );
        workflow_owners.insert(attachment_id, Value::Object(owner));
    }
    let mut rows = Vec::with_capacity(files.len());
    for file in files {
        let entry = file.as_object()?;
        let stored = entry.get("stored")?.as_object()?;
        let attachment = stored.get("attachment")?.as_object()?;
        let attachment_id = text_at(attachment, "id")?;
        let source = text_at(stored, "source")?;
        let placement = match entry.get("placement") {
            Some(Value::Null) | None => None,
            Some(Value::Object(object)) => Some(object),
            _ => return None,
        };
        let placement_thread = match placement {
            Some(object) => Some(text_at(object, "threadId")?),
            None => None,
        };
        let thread = placement_thread.and_then(|thread_id| {
            thread_titles
                .get(thread_id)
                .map(|title| (thread_id, *title))
        });
        let conversation_id = match thread {
            Some((thread_id, _)) => wire_id(Some(thread_id), identifier_limit),
            None => None,
        };
        let message_id = if conversation_id.is_some() {
            match placement {
                Some(object) => wire_id(text_at(object, "messageId"), identifier_limit),
                None => None,
            }
        } else {
            wire_id(
                entry.get("channelMessageId").and_then(Value::as_str),
                identifier_limit,
            )
        };
        let owner = if source == "generated" {
            workflow_owners.get(attachment_id)
        } else {
            None
        };
        let owner_created = owner
            .and_then(|value| value.as_object())
            .and_then(|object| text_at(object, "createdAt"));
        let created_at = text_at(stored, "createdAt")
            .or(placement.and_then(|object| text_at(object, "createdAt")))
            .or(owner_created)
            .or(entry.get("modifiedAt").and_then(Value::as_str))
            .unwrap_or(scanned_at);
        let conversation = match (thread, conversation_id.as_deref()) {
            (Some((_, title)), Some(id)) => {
                json!({"id": id, "title": utf16_prefix(title, title_limit)})
            }
            _ => Value::Null,
        };
        let mut row = attachment.clone();
        row.insert("source".to_string(), Value::String(source.to_string()));
        let agent = wire_id(entry.get("agentId").and_then(Value::as_str), identifier_limit);
        row.insert(
            "agentId".to_string(),
            agent.map(Value::String).unwrap_or(Value::Null),
        );
        row.insert("conversation".to_string(), conversation);
        row.insert(
            "messageId".to_string(),
            message_id.map(Value::String).unwrap_or(Value::Null),
        );
        row.insert(
            "createdAt".to_string(),
            Value::String(created_at.to_string()),
        );
        row.insert(
            "status".to_string(),
            Value::String(text_at(entry, "status")?.to_string()),
        );
        row.insert("deletable".to_string(), Value::Bool(true));
        if let Some(owner) = owner.and_then(Value::as_object) {
            row.insert("workflow".to_string(), owner.get("workflow")?.clone());
        }
        rows.push(Value::Object(row));
    }
    Some(json!({"rows": rows}))
}
