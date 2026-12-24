use crate::args::{Args, reply};
use crate::catalog::{mutation, placeholders, query};
use crate::clock;
use crate::conversation::writer::order::refresh_thread;
use crate::failure::{Failure, Outcome};
use crate::limits;
use crate::orchestration::{Event, command_value, delete_aggregate_history, dispatch};
use crate::sql_value;
use rusqlite::{Connection, OptionalExtension, Params, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const THREADS: &str = "SELECT *, COALESCE(legacy_task_id, thread_id) AS task_id FROM projection_agent_threads";
const SAME_TASK: &str = "(legacy_task_id = ? OR (legacy_task_id IS NULL AND thread_id = ?))";
const NEWEST_FIRST: &str = "group_start DESC, group_first DESC, group_id DESC, turn_rank DESC, \
     created_at DESC, ordinal DESC, message_id DESC";
const RUN_EVENT: &str = "routine-run-event:";
const RUN_STATUSES: [&str; 6] = ["running", "needs-attention", "succeeded", "failed", "interrupted", "cancelled"];
const SILENT_ITEMS: [&str; 2] = ["agent_welcome", "channel_resume"];
const IDENTIFIER_LENGTH: usize = 128;
const NOT_COPIED: [&str; 4] = ["delivery", "reaction", "reactions", "replyToMessageId"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Branch {
    source_thread_id: String,
    source_message_id: String,
    through_message_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    task_id: String,
    agent_id: String,
    thread_id: String,
    origin: String,
    title: String,
    title_source: String,
    outcome: Option<String>,
    error: Option<String>,
    created_at: String,
    updated_at: String,
    closed_at: Option<String>,
    branch: Option<Branch>,
    routine_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryThread {
    main: bool,
    title: String,
    title_source: String,
    origin: String,
    archived: bool,
    routine_id: Option<String>,
    messages: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecutionThread {
    id: String,
    thread_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Position {
    updated_at: String,
    thread_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewThread {
    agent_id: String,
    origin: String,
    title: String,
    title_source: String,
    routine_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewBranch {
    request_id: String,
    agent_id: String,
    thread_id: String,
    title: String,
    source_thread_id: String,
    source_message_id: String,
    messages: Vec<Map<String, Value>>,
}

fn thread(row: &Row<'_>) -> rusqlite::Result<Thread> {
    let source: Option<String> = row.get("branch_source_thread_id")?;
    let message: Option<String> = row.get("branch_source_message_id")?;
    let through: Option<String> = row.get("branch_through_message_id")?;
    let branch = source.zip(message).zip(through).map(|((source_thread_id, source_message_id), through_message_id)| {
        Branch { source_thread_id, source_message_id, through_message_id }
    });
    Ok(Thread {
        task_id: row.get("task_id")?,
        agent_id: row.get("agent_id")?,
        thread_id: row.get("thread_id")?,
        origin: row.get("origin")?,
        title: row.get("title")?,
        title_source: row.get("title_source")?,
        outcome: row.get("outcome")?,
        error: row.get("error")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        closed_at: row.get("archived_at")?,
        branch,
        routine_id: row.get("routine_id")?,
    })
}

fn find(db: &Connection, name: &str, params: impl Params) -> Outcome<Option<Thread>> {
    Ok(db.prepare_cached(&query(name, &[THREADS]))?.query_row(params, thread).optional()?)
}

fn threads(db: &Connection, name: &str, params: impl Params) -> Outcome<Vec<Thread>> {
    let mut statement = db.prepare_cached(&query(name, &[THREADS]))?;
    Ok(statement.query_map(params, thread)?.collect::<rusqlite::Result<_>>()?)
}

fn texts(db: &Connection, name: &str, column: &str, params: impl Params) -> Outcome<Vec<String>> {
    let mut statement = db.prepare_cached(&query(name, &[]))?;
    Ok(statement.query_map(params, |row| row.get(column))?.collect::<rusqlite::Result<_>>()?)
}

fn change(db: &Connection, name: &str, fragments: &[&str], params: impl Params) -> Outcome<usize> {
    Ok(db.prepare_cached(&mutation(name, fragments))?.execute(params)?)
}

fn change_task(db: &Connection, name: &str, params: impl Params) -> Outcome {
    change(db, name, &[SAME_TASK], params)?;
    Ok(Value::Null)
}

fn task(db: &Connection, task_id: &str) -> Outcome<Option<Thread>> {
    find(db, "agentThreadStore.task", [task_id, task_id])
}

fn by_thread(db: &Connection, thread_id: &str) -> Outcome<Option<Thread>> {
    find(db, "agentThreadStore.taskForThread", [thread_id])
}

fn list(db: &Connection, agent_id: &str) -> Outcome<Vec<Thread>> {
    threads(db, "agentThreadStore.list", params![agent_id, limits::AGENT_TASKS])
}

fn page(db: &Connection, args: &Args) -> Outcome<Vec<Thread>> {
    let before: Option<Position> = args.parse(1)?;
    let (updated_at, thread_id) = before.map(|before| (before.updated_at, before.thread_id)).unzip();
    let values = params![args.text(0)?, updated_at, updated_at, updated_at, thread_id, args.integer(2)?];
    threads(db, "agentThreadStore.archivedPage", values)
}

fn recent(db: &Connection, args: &Args) -> Outcome<Vec<Thread>> {
    let since = args.optional_text(1)?;
    let before: Option<Position> = args.parse(3)?;
    let (updated_at, thread_id) = before.map(|before| (before.updated_at, before.thread_id)).unzip();
    let agent_id = args.text(0)?;
    let limit = args.integer(2)?;
    let values = params![agent_id, since, since, updated_at, updated_at, updated_at, thread_id, limit];
    threads(db, "agentThreadStore.recent", values)
}

fn execution_threads(db: &Connection, name: &str) -> Outcome<Vec<ExecutionThread>> {
    let mut statement = db.prepare_cached(&query(name, &[]))?;
    let rows = statement.query_map([], |row| {
        Ok(ExecutionThread { id: row.get("agent_id")?, thread_id: row.get("thread_id")? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn with_user_messages(db: &Connection, thread_ids: &[&str]) -> Outcome<Vec<String>> {
    if thread_ids.is_empty() {
        return Ok(Vec::new());
    }
    let marks = placeholders(thread_ids.len());
    let sql = query("agentThreadStore.threadIdsWithUserMessages", &[&marks, SILENT_ITEMS[0], SILENT_ITEMS[1]]);
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(thread_ids), |row| row.get("thread_id"))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn branch_command(agent_id: &str, request_id: &str) -> String {
    format!("agent-thread-branch:{agent_id}:{request_id}")
}

fn branch_for(db: &Connection, agent_id: &str, request_id: &str) -> Outcome<Option<Thread>> {
    let receipt = command_value(db, &branch_command(agent_id, request_id))?;
    let Some(thread_id) = receipt.as_ref().and_then(|receipt| receipt.get("threadId")).and_then(Value::as_str) else {
        return Ok(None);
    };
    Ok(by_thread(db, thread_id)?.filter(|thread| thread.agent_id == agent_id))
}

fn branch_source(db: &Connection, thread_id: &str, message_id: &str) -> Outcome<Option<Vec<String>>> {
    let sql = query("agentThreadStore.branchSource", &[]);
    if !db.prepare_cached(&sql)?.exists([thread_id, message_id])? {
        return Ok(None);
    }
    let name = "agentThreadStore.branchSourceProjectionThreadMessages";
    texts(db, name, "message_json", [message_id, thread_id]).map(Some)
}

fn thread_event<'a>(thread_id: &'a str, event_type: &str, payload: Value) -> Event<'a> {
    let event_type = format!("agent-thread.{event_type}");
    Event { aggregate_type: "agent-thread", aggregate_id: thread_id, event_type, occurred_at: None, payload }
}

fn insert_conversation(db: &Connection, thread: [&str; 3], now: &str, sequence: i64) -> Outcome<usize> {
    let [thread_id, agent_id, title] = thread;
    change(db, "channelStore.insertThreads", &[], params![thread_id, agent_id, title, now, now, sequence])
}

fn insert_messages(db: &Connection, input: &NewBranch, sequence: i64) -> Outcome<()> {
    let thread_id = &input.thread_id;
    for (index, message) in input.messages.iter().enumerate() {
        let id = message.get("id").and_then(Value::as_str).unwrap_or("");
        let column = |key: &str| sql_value(message.get(key).unwrap_or(&Value::Null));
        let values = params![
            thread_id,
            id,
            column("turnId"),
            column("author"),
            column("status"),
            column("itemType"),
            column("createdAt"),
            index as i64,
            serde_json::to_string(message)?,
            sequence,
        ];
        change(db, "agentThreadStore.insertThreadMessages", &[], values)?;
    }
    for message in &input.messages {
        let id = message.get("id").and_then(Value::as_str).unwrap_or("");
        for file in message.get("attachments").and_then(Value::as_array).into_iter().flatten() {
            let file_id = file.get("id").and_then(Value::as_str).unwrap_or("");
            let values = params![
                format!("{thread_id}:{id}:{file_id}"),
                format!("{thread_id}:{id}"),
                sql_value(file.get("name").unwrap_or(&Value::Null)),
                serde_json::to_string(file)?,
                sql_value(message.get("createdAt").unwrap_or(&Value::Null)),
                sequence,
            ];
            change(db, "agentThreadStore.insertAttachments", &[], values)?;
        }
    }
    Ok(())
}

fn branch(db: &Connection, input: &NewBranch) -> Outcome<Thread> {
    let NewBranch { agent_id, thread_id, title, source_thread_id, source_message_id, messages, .. } = input;
    let source = json!({ "sourceThreadId": source_thread_id, "sourceMessageId": source_message_id });
    let branched = json!({
        "agentId": agent_id,
        "origin": "user",
        "sourceThreadId": source_thread_id,
        "sourceMessageId": source_message_id,
    });
    let snapshot = json!({
        "agentId": agent_id,
        "threadId": thread_id,
        "activeTurnId": null,
        "revision": 0,
        "messages": messages,
    });
    let recovery = json!({ "turnProviderSessionIds": {} });
    let events = [
        thread_event(thread_id, "branched", branched),
        Event {
            aggregate_type: "thread",
            aggregate_id: thread_id,
            event_type: "thread.branched".to_string(),
            occurred_at: None,
            payload: json!({ "detail": source, "snapshot": snapshot, "recovery": recovery }),
        },
    ];
    let stored: Value = dispatch(db, &branch_command(agent_id, &input.request_id), &events, |db, sequences| {
        let now = clock::now_iso();
        insert_conversation(db, [thread_id, agent_id, title], &now, sequences[1])?;
        insert_messages(db, input, sequences[1])?;
        refresh_thread(db, thread_id)?;
        let through: Option<String> = db
            .prepare_cached(&query("agentThreadStore.branch", &[NEWEST_FIRST]))?
            .query_row([thread_id], |row| row.get("message_id"))
            .optional()?;
        let through = through.ok_or_else(|| Failure::message("A branch needs at least one message."))?;
        let source = [source_thread_id, source_message_id];
        let values = params![thread_id, agent_id, title, now, now, sequences[0], source[0], source[1], through];
        change(db, "agentThreadStore.insertAgentThreads", &[], values)?;
        Ok(json!({ "threadId": thread_id }))
    })?;
    let stored_id = stored.get("threadId").and_then(Value::as_str).unwrap_or("");
    by_thread(db, stored_id)?.ok_or_else(|| Failure::message("The branch was not stored."))
}

fn create(db: &Connection, input: &NewThread) -> Outcome<Thread> {
    let thread_id = format!("openbot-thread-{}", clock::uuid());
    let NewThread { agent_id, origin, title, title_source, routine_id } = input;
    let events = [thread_event(&thread_id, "created", json!({ "agentId": agent_id, "origin": origin }))];
    dispatch(db, &format!("agent-thread:{thread_id}"), &events, |db, sequences| {
        let now = clock::now_iso();
        insert_conversation(db, [&thread_id, agent_id, title], &now, sequences[0])?;
        let values =
            params![thread_id, agent_id, origin, title, title_source, now, now, sequences[0], routine_id.as_deref()];
        change(db, "agentThreadStore.insertAgentThreadsForCreate", &[], values)?;
        Ok(Value::Null)
    })?;
    by_thread(db, &thread_id)?.ok_or_else(|| Failure::message("The thread was not stored."))
}

fn set_title(db: &Connection, action: &str, name: &str, thread_id: &str, title: &str) -> Outcome<Value> {
    let command = format!("agent-thread-{action}:{thread_id}:{}", clock::uuid());
    let events = [thread_event(thread_id, "renamed", json!({}))];
    dispatch(db, &command, &events, |db, sequences| {
        change(db, name, &[], params![title, sequences[0], thread_id])?;
        Ok(Value::Null)
    })
}

fn remove(db: &Connection, removed: &[Thread]) -> Outcome<()> {
    let tasks: Vec<&str> = removed
        .iter()
        .filter(|thread| thread.task_id != thread.thread_id)
        .map(|thread| thread.task_id.as_str())
        .collect();
    let thread_ids: Vec<&str> = removed.iter().map(|thread| thread.thread_id.as_str()).collect();
    delete_aggregate_history(db, "agent-task", &tasks)?;
    delete_aggregate_history(db, "agent-thread", &thread_ids)?;
    for thread_id in thread_ids {
        delete_aggregate_history(db, "thread", &[thread_id])?;
        let bounds = [format!("{thread_id}:"), format!("{thread_id};")];
        change(db, "databaseCore.deleteAttachments", &[], bounds)?;
        change(db, "channelStore.deleteThreads", &[], [thread_id])?;
    }
    Ok(())
}

fn delete(db: &Connection, command: &str, event: &str, agent_id: &str, removed: &[Thread]) -> Outcome<Value> {
    if removed.is_empty() {
        return Ok(Value::Null);
    }
    let thread_ids: Vec<&str> = removed.iter().map(|thread| thread.thread_id.as_str()).collect();
    let events = [Event {
        aggregate_type: "agent-threads",
        aggregate_id: agent_id,
        event_type: format!("agent-thread.{event}"),
        occurred_at: None,
        payload: json!({ "threadIds": thread_ids }),
    }];
    dispatch(db, &format!("{command}:{}", clock::uuid()), &events, |db, _| {
        remove(db, removed)?;
        Ok(Value::Null)
    })
}

fn delete_task(db: &Connection, task_id: &str) -> Outcome<Value> {
    let Some(thread) = task(db, task_id)? else {
        return Ok(Value::Null);
    };
    let command = format!("agent-thread-deleted:{}", thread.thread_id);
    let agent_id = thread.agent_id.clone();
    delete(db, &command, "deleted", &agent_id, &[thread])
}

fn delete_for_agent(db: &Connection, agent_id: &str) -> Outcome<Value> {
    let removed = threads(db, "agentThreadStore.deleteForAgent", [agent_id])?;
    delete(db, &format!("agent-threads-deleted:{agent_id}"), "agent-deleted", agent_id, &removed)
}

fn messages(db: &Connection, thread_id: &str) -> Outcome<Vec<String>> {
    texts(db, "agentHistoryTransfer.messages", "message_json", [thread_id])
}

fn history(db: &Connection, agent_id: &str, main_thread_id: Option<&str>) -> Outcome<Vec<HistoryThread>> {
    let mut found = Vec::new();
    if let Some(thread_id) = main_thread_id.filter(|id| !id.is_empty()) {
        found.push(HistoryThread {
            main: true,
            title: String::new(),
            title_source: "auto".to_string(),
            origin: "user".to_string(),
            archived: false,
            routine_id: None,
            messages: messages(db, thread_id)?,
        });
    }
    for thread in list(db, agent_id)? {
        found.push(HistoryThread {
            main: false,
            messages: messages(db, &thread.thread_id)?,
            title: thread.title,
            title_source: thread.title_source,
            origin: thread.origin,
            archived: thread.closed_at.is_some(),
            routine_id: thread.routine_id,
        });
    }
    found.retain(|thread| !thread.messages.is_empty());
    Ok(found)
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    let first = || args.text(0);
    match name {
        "task" => reply(task(db, first()?)?),
        "taskForThread" => reply(by_thread(db, first()?)?),
        "threadForRoutine" => {
            reply(find(db, "agentThreadStore.threadForRoutine", [first()?, args.text(1)?])?)
        }
        "list" => reply(list(db, first()?)?),
        "archivedPage" => reply(page(db, args)?),
        "recent" => reply(recent(db, args)?),
        "executionThreads" => reply(execution_threads(db, "agentThreadStore.executionThreads")?),
        "openExecutionThreads" => reply(execution_threads(db, "agentThreadStore.openExecutionThreads")?),
        "openTaskIds" => reply(texts(db, "agentThreadStore.openTaskIds", "task_id", [first()?])?),
        "taskIdsForAgent" => reply(texts(db, "agentThreadStore.taskIdsForAgent", "task_id", [first()?])?),
        "threadIdsForAgent" => reply(texts(db, "agentThreadStore.threadIdsForAgent", "thread_id", [first()?])?),
        "titles" => reply(texts(db, "agentThreadStore.titles", "title", [first()?])?),
        "threadIdsWithUserMessages" => reply(with_user_messages(db, &args.texts(0)?)?),
        "branchFor" => reply(branch_for(db, first()?, args.text(1)?)?),
        "branchSource" => reply(branch_source(db, first()?, args.text(1)?)?),
        "branch" => reply(branch(db, &args.parse(0)?)?),
        "create" => reply(create(db, &args.parse(0)?)?),
        "rename" => set_title(db, "renamed", "agentThreadStore.updateAgentThreads", first()?, args.text(1)?),
        "retitle" => {
            set_title(db, "retitled", "agentThreadStore.updateAgentThreadsForRetitle", first()?, args.text(1)?)
        }
        "setOutcome" => {
            let values = params![args.text(1)?, clock::now_iso(), first()?, first()?];
            change_task(db, "agentThreadStore.updateAgentThreadsForSetOutcome", values)
        }
        "setError" => {
            let values = params![args.optional_text(1)?, first()?, first()?];
            change_task(db, "agentThreadStore.updateAgentThreadsForSetError", values)
        }
        "touch" => {
            let values = params![clock::now_iso(), first()?, first()?];
            change_task(db, "agentThreadStore.updateAgentThreadsForTouch", values)
        }
        "close" => {
            let now = clock::now_iso();
            let values = params![now, now, first()?, first()?];
            change_task(db, "agentThreadStore.updateAgentThreadsForClose", values)
        }
        "reopen" => {
            let values = params![clock::now_iso(), first()?, first()?];
            change_task(db, "agentThreadStore.updateAgentThreadsForReopen", values)
        }
        "delete" => delete_task(db, first()?),
        "deleteForAgent" => delete_for_agent(db, first()?),
        "history" => reply(history(db, first()?, args.optional_text(1)?)?),
        _ => Err(Failure::unknown(name)),
    }
}

type Renamed = HashMap<String, String>;

fn unusable() -> Failure {
    Failure::message("Native operation is unavailable.")
}

fn file_id(file: &Value) -> Outcome<&str> {
    file.get("id").and_then(Value::as_str).ok_or_else(unusable)
}

fn copied_messages(messages: &[Map<String, Value>], files: &HashMap<String, Value>) -> Outcome<Vec<Map<String, Value>>> {
    let id_of = |message: &Map<String, Value>| {
        message.get("id").and_then(Value::as_str).map(str::to_string).ok_or_else(unusable)
    };
    let new_ids: Renamed =
        messages.iter().map(|message| Ok((id_of(message)?, clock::uuid()))).collect::<Outcome<_>>()?;
    let copied_file = |file: &Value| Ok(files.get(file_id(file)?).unwrap_or(file).clone());
    messages
        .iter()
        .map(|message| {
            let mut copy: Map<String, Value> = message
                .iter()
                .filter(|(key, _)| !NOT_COPIED.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            copy.insert("id".to_string(), json!(new_ids[&id_of(message)?]));
            if let Some(target) =
                message.get("replyToMessageId").and_then(Value::as_str).and_then(|target| new_ids.get(target))
            {
                copy.insert("replyToMessageId".to_string(), json!(target));
            }
            if let Some(Value::Array(attachments)) = message.get("attachments") {
                let attachments = attachments.iter().map(copied_file).collect::<Outcome<Vec<_>>>()?;
                copy.insert("attachments".to_string(), Value::Array(attachments));
            }
            if let Some(voice) = message.get("voiceRecording").filter(|voice| !voice.is_null()) {
                copy.insert("voiceRecording".to_string(), copied_file(voice)?);
            }
            Ok(copy)
        })
        .collect()
}

fn is_identifier(text: &str) -> bool {
    !text.is_empty() && text.encode_utf16().count() <= IDENTIFIER_LENGTH
}

fn run_event(item_type: &str) -> Option<[&str; 3]> {
    let parts: Vec<&str> = item_type.strip_prefix(RUN_EVENT)?.split(':').collect();
    let [status, routine_id, run_id] = parts[..] else {
        return None;
    };
    let valid = RUN_STATUSES.contains(&status) && is_identifier(routine_id) && is_identifier(run_id);
    valid.then_some([status, routine_id, run_id])
}

fn with_routine_copies(message: &Map<String, Value>, routines: &Renamed, runs: &Renamed) -> Outcome<Map<String, Value>> {
    let new_routine = |id: &str| routines.get(id).filter(|id| !id.is_empty());
    let new_run = |id: &str| runs.get(id).map_or(id, String::as_str).to_string();
    let mut copy: Map<String, Value> =
        message.iter().filter(|(key, _)| *key != "routine").map(|(key, value)| (key.clone(), value.clone())).collect();
    if let Some(routine) = message.get("routine").and_then(Value::as_object)
        && let Some(id) = routine.get("routineId").and_then(Value::as_str).and_then(new_routine)
    {
        let mut routine = routine.clone();
        routine.insert("routineId".to_string(), json!(id));
        if let Some(run_id) = routine.get("runId").and_then(Value::as_str).map(new_run) {
            routine.insert("runId".to_string(), Value::String(run_id));
        }
        copy.insert("routine".to_string(), Value::Object(routine));
    }
    if let Some([status, routine_id, run_id]) = message.get("itemType").and_then(Value::as_str).and_then(run_event)
        && let Some(id) = new_routine(routine_id)
    {
        let run_id = new_run(run_id);
        let item_type = format!("{RUN_EVENT}{status}:{id}:{run_id}");
        if !is_identifier(id) || !is_identifier(&run_id) || !is_identifier(&item_type) {
            return Err(unusable());
        }
        copy.insert("itemType".to_string(), Value::String(item_type));
    }
    Ok(copy)
}

fn imported_messages(
    messages: &[Map<String, Value>],
    agents: &Renamed,
    routines: &Renamed,
    runs: &Renamed,
) -> Outcome<Vec<Map<String, Value>>> {
    copied_messages(messages, &HashMap::new())?
        .iter()
        .map(|message| {
            let mut copy = with_routine_copies(message, routines, runs)?;
            let sender = copy.get("senderAgentId").and_then(Value::as_str).and_then(|id| agents.get(id)).cloned();
            copy.swap_remove("exchange");
            copy.swap_remove("senderAgentId");
            if copy.get("status").and_then(Value::as_str) == Some("streaming") {
                copy.insert("status".to_string(), json!("interrupted"));
            }
            if let Some(sender) = sender.filter(|sender| !sender.is_empty()) {
                copy.insert("senderAgentId".to_string(), Value::String(sender));
            }
            Ok(copy)
        })
        .collect()
}

fn with_files(messages: &mut [Map<String, Value>], copies: &HashMap<String, Value>) {
    let replace = |file: &mut Value| {
        if let Some(copy) = file_id(file).ok().and_then(|id| copies.get(id)) {
            *file = copy.clone();
        }
    };
    for message in messages {
        message.get_mut("attachments").and_then(Value::as_array_mut).into_iter().flatten().for_each(replace);
        message.get_mut("voiceRecording").into_iter().for_each(replace);
    }
}

pub fn run_files(name: &str, args: &Args) -> Outcome {
    match name {
        "copiedMessages" => reply(copied_messages(&args.parse::<Vec<_>>(0)?, &args.parse(1)?)?),
        "routineCopies" => reply(with_routine_copies(&args.parse(0)?, &args.parse(1)?, &args.parse(2)?)?),
        "importedMessages" => {
            reply(imported_messages(&args.parse::<Vec<_>>(0)?, &args.parse(1)?, &args.parse(2)?, &args.parse(3)?)?)
        }
        "withFiles" => {
            let mut messages: Vec<Map<String, Value>> = args.parse(0)?;
            with_files(&mut messages, &args.parse(1)?);
            reply(messages)
        }
        _ => Err(Failure::unknown(name)),
    }
}
