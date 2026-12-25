use crate::args::Args;
use crate::catalog::{mutation, placeholders, query};
use crate::channel_rules::{
    Assignment, Document, browser_left_channel, decode_assignment, decode_channel, deleted_message, field,
    has_same_model_content, is_channel_message, is_channel_task, is_deleted, is_folder_list, list, readable_message,
    stored_assignment, verbatim_part, with_seen_dependencies, without_message, without_messages, without_summary,
};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::instances::Instances;
use crate::js_text::{number_value, utf16_slice};
use crate::lone_surrogates::{stored_json, without_lone_surrogates};
use crate::orchestration::{
    Event, command_result, delete_aggregate_history, delete_receipts_of, dispatch, dispatch_in_transaction,
    require_transaction,
};
use indexmap::{IndexMap, IndexSet};
use rusqlite::{Connection, OptionalExtension, Params, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const PREVIEW_SOURCE: usize = 2_560;
const SHOWN: &str =
    r#"(instr(message_json, '"deleted"') = 0 OR json_extract(message_json, '$.deleted') IS NOT 1)"#;
const ITEM_TYPE: &str = "COALESCE(json_extract(message_json, '$.message.itemType'), '')";
const HIDDEN_ITEMS: &str = "'plan', 'subagents', 'commentary'";
const TASK_COUNTS: &str = "SELECT
    COALESCE(SUM(json_extract(task_json, '$.state') = 'running'), 0) AS running,
    COALESCE(SUM(json_extract(task_json, '$.state') IN ('queued', 'waiting', 'running')), 0) AS open
  FROM projection_channel_tasks WHERE channel_id = ?";
const CHANNEL_THREADS: &str =
    "SELECT channel_id, agent_id, thread_id FROM projection_channel_contexts ORDER BY channel_id, agent_id";
const DELETED_WITH_CHANNEL: [&str; 9] = [
    "contexts",
    "summaries",
    "reads",
    "assignments",
    "tasks",
    "messages",
    "routine_runs",
    "routines",
    "memories",
];
const REBUILT: [&str; 7] = ["assignments", "tasks", "messages", "summaries", "reads", "contexts", "memories"];

static STORES: Instances<State> = Instances::new();
static RELEASED_CONNECTIONS: AtomicU64 = AtomicU64::new(0);

type ConnectionKey = (usize, u64);
type Raw = Box<RawValue>;

#[derive(Default)]
struct State {
    completed_changes: HashMap<String, i64>,
    counts_version: Option<(ConnectionKey, i64)>,
    unread: HashMap<String, HashMap<[String; 2], i64>>,
    tasks: HashMap<String, TaskCounts>,
    folders: Option<(ConnectionKey, HashMap<String, IndexSet<String>>)>,
    moved_folders: Vec<IndexSet<String>>,
}

impl State {
    fn forget_counts(&mut self, channel_id: &str) {
        self.unread.remove(channel_id);
        self.tasks.remove(channel_id);
    }
}

#[derive(Clone, Copy)]
struct TaskCounts {
    running: i64,
    open: i64,
}

#[derive(PartialEq)]
struct FolderSource {
    folders: Vec<String>,
    agent_ids: Vec<String>,
}

impl FolderSource {
    fn of(channel: &Value) -> Option<FolderSource> {
        let texts = |items: Vec<&Value>| items.into_iter().filter_map(Value::as_str).map(str::to_string).collect();
        let source = FolderSource {
            folders: texts(list(channel, "folders").iter().collect()),
            agent_ids: texts(list(channel, "members").iter().map(|member| &member["agentId"]).collect()),
        };
        (channel["archived"] != true && !source.folders.is_empty()).then_some(source)
    }

    fn stored(channel_json: &str) -> Option<FolderSource> {
        let channel = stored_json(channel_json).ok()?;
        FolderSource::of(&channel).filter(|_| is_folder_list(&channel["folders"]))
    }
}

struct Change {
    channel: Document,
    messages: Vec<Value>,
    tasks: Vec<Document>,
    assignments: Vec<Document>,
}

impl Change {
    fn of(channel: Document, messages: Vec<Value>) -> Change {
        Change { channel, messages, tasks: Vec::new(), assignments: Vec::new() }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Context {
    thread_id: String,
    session_id: Option<String>,
    through_sequence: i64,
    summary_version: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContextThread {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
    thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    version: i64,
    through_sequence: i64,
    text: String,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct OlderExtent {
    older_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    oldest_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PagePlace {
    older_cursor: Option<Value>,
    through_sequence: Value,
    #[serde(flatten)]
    extent: Option<OlderExtent>,
}

#[derive(Serialize)]
struct AgentWork {
    assignment: Assignment,
    channel: Raw,
}

struct Store<'a> {
    db: &'a Connection,
    state: &'a mut State,
}

pub fn connection_released() {
    RELEASED_CONNECTIONS.fetch_add(1, Ordering::Relaxed);
}

fn reply(value: impl Serialize) -> Outcome<String> {
    Ok(serde_json::to_string(&value)?)
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome<String> {
    match name {
        "open" => reply(STORES.create(State::default())),
        "close" => {
            STORES.remove(args.parse(0)?);
            reply(())
        }
        _ => STORES.with(args.integer(0)?, |state| Store { db, state }.run(name, args)),
    }
}

pub fn run_files(name: &str, _args: &Args) -> Outcome {
    Err(Failure::unknown(name))
}

impl Store<'_> {
    fn run(&mut self, name: &str, args: &Args) -> Outcome<String> {
        let owner = || args.text(1);
        match name {
            "memberFolders" => reply(self.member_folders(owner()?)?),
            "messagesAfterRead" => reply(self.messages_after_read(owner()?, args.text(2)?, args.number(3)?)?),
            "completedMessageChanges" => reply(self.state.completed_changes.get(owner()?).copied().unwrap_or(0)),
            "get" => reply(self.channel(owner()?)?.raw()?),
            "movedFolders" => reply(std::mem::take(&mut self.state.moved_folders)),
            "ids" => reply(self.texts("channelStore.ids", ())?),
            "archivedIds" => reply(self.texts("channelStore.archivedIds", ())?),
            "exists" => reply(self.exists("channelStore.exists", "", [owner()?])?),
            "list" => reply(self.list(owner()?, args.text(2)?)?),
            "messages" => {
                let before = args.value(2).as_f64();
                Ok(stored_list(&self.messages(owner()?, before, args.value(3).as_f64())?))
            }
            "messagesAfter" => {
                Ok(stored_list(&self.messages_where("sequence > ?", params![owner()?, args.number(2)?])?))
            }
            "messagesMentioning" => {
                Ok(stored_list(&self.messages_mentioning(owner()?, args.number(2)?, &args.texts(3)?)?))
            }
            "message" => {
                let sql = query("channelStore.message", &[SHOWN]);
                Ok(stored_list(&self.all_texts(&sql, [owner()?, args.text(2)?])?))
            }
            "messagesById" => {
                let ids = serde_json::to_string(args.value(2))?;
                let sql = query("channelStore.messagesById", &[SHOWN]);
                Ok(stored_list(&self.all_texts(&sql, params![owner()?, ids])?))
            }
            "task" => {
                let sql = query("channelStore.task", &[]);
                Ok(stored_list(&self.all_texts(&sql, [owner()?, args.text(2)?])?))
            }
            "tasks" => self.tasks(owner()?),
            "tasksInStates" => {
                Ok(stored_list(&self.in_states("channelStore.tasksInStates", owner()?, &args.texts(2)?)?))
            }
            "assignments" => reply(self.assignments(owner()?)?),
            "agentAssignments" => {
                let sql = query("channelStore.agentAssignments", &[]);
                reply(decoded(self.all_texts(&sql, [owner()?, args.text(2)?])?, stored_assignment)?)
            }
            "assignment" => {
                let sql = query("channelStore.assignment", &[]);
                let found = self.optional_text(&sql, [owner()?, args.text(2)?])?;
                reply(found.map(stored_assignment).transpose()?)
            }
            "assignmentsInStates" => {
                let found = self.in_states("channelStore.assignmentsInStates", owner()?, &args.texts(2)?)?;
                reply(decoded(found, stored_assignment)?)
            }
            "hasTaskInState" => reply(self.has_state("channelStore.hasTaskInState", None, &args.texts(1)?)?),
            "hasAssignmentInState" => {
                reply(self.has_state("channelStore.hasAssignmentInState", None, &args.texts(1)?)?)
            }
            "hasAgentAssignmentInState" => reply(self.has_state(
                "channelStore.hasAgentAssignmentInState",
                Some(owner()?),
                &args.texts(2)?,
            )?),
            "agentWork" => reply(self.agent_work(owner()?, &args.texts(2)?)?),
            "assignmentForDelivery" => {
                let found = self.optional_text(&query("channelStore.assignmentForDelivery", &[]), [owner()?])?;
                reply(found.map(stored_assignment).transpose()?)
            }
            "page" => self.page(owner()?, args.value(2).as_f64(), args.number(3)?, args.flag(4)?),
            "withSeenDependencies" => {
                reply(with_seen_dependencies(&self.assignments(owner()?)?, args.list(2)?))
            }
            "olderExtent" => reply(self.older_extent(owner()?, args.number(2)?)?),
            "commit" => reply(self.commit(owner()?, args.text(2)?, |_, _| Ok(()))?),
            "captureMessage" => reply(self.capture_message(args.text(1)?, args.text(2)?)?),
            "deleteMessage" => reply(self.delete_message(args.text(1)?, args.text(2)?)?),
            "deleteHistory" => reply(self.delete_history(args.text(1)?)?),
            "context" => reply(self.context(owner()?, args.text(2)?)?),
            "executionThreads" => reply(self.context_threads("channelStore.executionThreads", ())?),
            "contexts" => reply(self.context_threads("channelStore.contexts", [owner()?])?),
            "contextThreads" => reply(self.texts("channelStore.contextThreads", [owner()?])?),
            "contextThreadsForAgent" => reply(self.texts("channelStore.contextThreadsForAgent", [owner()?])?),
            "allContextThreads" => reply(self.texts("channelStore.allContextThreads", ())?),
            "contextResetSequence" => {
                let sql = query("channelStore.contextResetSequence", &[SHOWN]);
                reply(self.sequence(&sql, [owner()?, "context-reset"])?)
            }
            "clearAgentContexts" => reply(self.clear_agent_contexts(owner()?)?),
            "delete" => reply(self.delete(owner()?, args.optional_text(2)?)?),
            "channelForThread" => {
                reply(self.optional_text(&query("channelStore.clearAgentContexts", &[]), [owner()?])?)
            }
            "acceptContext" => reply(self.accept_context(
                owner()?,
                args.text(2)?,
                args.text(3)?,
                args.number(4)?,
                args.number(5)?,
            )?),
            "resetContextsForSession" => reply(self.reset_contexts(owner()?)?),
            "summary" => reply(self.summary(owner()?)?),
            "saveSummary" => reply(self.save_summary(owner()?, args.text(2)?)?),
            "adoptReads" => reply(self.adopt_reads(owner()?, args.text(2)?)?),
            "markRead" => {
                let sequence = args.value(3).as_f64().unwrap_or(0.0);
                reply(self.mark_read(owner()?, args.text(2)?, sequence, args.text(4)?)?)
            }
            "rebuild" => reply(self.rebuild(owner()?)?),
            _ => Err(Failure::unknown(name)),
        }
    }

    fn connection_key(&self) -> ConnectionKey {
        (self.db.handle() as usize, RELEASED_CONNECTIONS.load(Ordering::Relaxed))
    }

    fn all_texts(&self, sql: &str, params: impl Params) -> Outcome<Vec<String>> {
        all_texts(self.db, sql, params)
    }

    fn texts(&self, name: &str, params: impl Params) -> Outcome<Vec<String>> {
        all_texts(self.db, &query(name, &[]), params)
    }

    fn optional_text(&self, sql: &str, params: impl Params) -> Outcome<Option<String>> {
        Ok(self.db.prepare_cached(sql)?.query_row(params, |row| row.get(0)).optional()?)
    }

    fn exists(&self, name: &str, fragment: &str, params: impl Params) -> Outcome<bool> {
        Ok(self.db.prepare_cached(&query(name, &[fragment]))?.exists(params)?)
    }

    fn sequence(&self, sql: &str, params: impl Params) -> Outcome<i64> {
        let newest: Option<i64> = self.db.prepare_cached(sql)?.query_row(params, |row| row.get("sequence"))?;
        Ok(newest.unwrap_or(0))
    }

    fn stored_sequence(&self, channel_id: &str) -> Outcome<i64> {
        self.sequence(&query("channelStore.storedSequence", &[]), [channel_id])
    }

    fn channel(&self, channel_id: &str) -> Outcome<Document> {
        channel(self.db, channel_id)
    }

    fn member_folders(&mut self, agent_id: &str) -> Outcome<Vec<String>> {
        let key = self.connection_key();
        let kept = self.state.folders.take_if(|(connection, _)| self.db.is_autocommit() && *connection == key);
        let folders = match kept {
            Some((_, folders)) => folders,
            None => self.merged_folders()?,
        };
        let found = folders.get(agent_id).map(|paths| paths.iter().cloned().collect()).unwrap_or_default();
        if self.db.is_autocommit() {
            self.state.folders = Some((key, folders));
        }
        Ok(found)
    }

    fn merged_folders(&self) -> Outcome<HashMap<String, IndexSet<String>>> {
        let mut merged: HashMap<String, IndexSet<String>> = HashMap::new();
        let channels = self.all_texts(&query("channelStore.readMemberFolders", &["channel_json"]), ())?;
        for source in channels.iter().filter_map(|channel| FolderSource::stored(channel)) {
            for agent_id in source.agent_ids {
                merged.entry(agent_id).or_default().extend(source.folders.iter().cloned());
            }
        }
        Ok(merged)
    }

    fn messages_after_read(&self, channel_id: &str, member_id: &str, limit: f64) -> Outcome<i64> {
        let sql = format!(
            "SELECT COUNT(*) FROM (
  SELECT 1 FROM projection_channel_messages
  WHERE channel_id = ?
    AND sequence > COALESCE(
      (SELECT through_sequence FROM projection_channel_reads WHERE channel_id = ? AND member_id = ?), 0)
    AND {SHOWN}
  LIMIT ?)"
        );
        let values = params![channel_id, channel_id, member_id, limit];
        Ok(self.db.prepare_cached(&sql)?.query_row(values, |row| row.get(0))?)
    }

    fn keeps_counts(&mut self) -> Outcome<bool> {
        if !self.db.is_autocommit() {
            return Ok(false);
        }
        let data_version = self.db.prepare_cached("PRAGMA data_version")?.query_row((), |row| row.get(0))?;
        let version = Some((self.connection_key(), data_version));
        if self.state.counts_version != version {
            self.state.unread.clear();
            self.state.tasks.clear();
            self.state.counts_version = version;
        }
        Ok(true)
    }

    fn unread_count(&mut self, channel_id: &str, member_id: &str, other_id: &str, keep: bool) -> Outcome<i64> {
        let key = [member_id.to_string(), other_id.to_string()];
        let kept = self.state.unread.get(channel_id).and_then(|counts| counts.get(&key)).filter(|_| keep);
        if let Some(count) = kept {
            return Ok(*count);
        }
        let sql = format!(
            "SELECT COUNT(*) FROM projection_channel_messages
  WHERE channel_id = ?
    AND sequence > COALESCE(
      (SELECT through_sequence FROM projection_channel_reads WHERE channel_id = ? AND member_id = ?), 0)
    AND {SHOWN}
    AND json_extract(message_json, '$.author.id') IS NOT ?
    AND json_extract(message_json, '$.author.id') IS NOT ?
    AND {ITEM_TYPE} NOT IN ({HIDDEN_ITEMS}, 'channel-change', 'context-reset')
    AND {ITEM_TYPE} NOT LIKE 'channel-routing-event:%'
    AND {ITEM_TYPE} NOT LIKE 'mcp-sign-in:%'
    AND {ITEM_TYPE} NOT LIKE 'setting-link:%'"
        );
        let values = [channel_id, channel_id, member_id, member_id, other_id];
        let count = self.db.prepare_cached(&sql)?.query_row(values, |row| row.get(0))?;
        if keep {
            self.state.unread.entry(channel_id.to_string()).or_default().insert(key, count);
        }
        Ok(count)
    }

    fn task_counts(&mut self, channel_id: &str, keep: bool) -> Outcome<TaskCounts> {
        if let Some(counts) = self.state.tasks.get(channel_id).filter(|_| keep) {
            return Ok(*counts);
        }
        let counts = self.db.prepare_cached(TASK_COUNTS)?.query_row([channel_id], |row| {
            Ok(TaskCounts { running: row.get("running")?, open: row.get("open")? })
        })?;
        if keep {
            self.state.tasks.insert(channel_id.to_string(), counts);
        }
        Ok(counts)
    }

    fn list(&mut self, member_id: &str, other_id: &str) -> Outcome<Vec<Value>> {
        let sql = format!(
            "SELECT c.channel_json,
  (SELECT message_json FROM projection_channel_messages AS m
    WHERE m.channel_id = c.channel_id AND {SHOWN} AND {ITEM_TYPE} NOT IN ({HIDDEN_ITEMS})
    ORDER BY m.sequence DESC, m.message_id DESC LIMIT 1)
  FROM projection_channels AS c ORDER BY c.rowid"
        );
        let rows: Vec<(String, Option<String>)> = self
            .db
            .prepare_cached(&sql)?
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let keep = self.keeps_counts()?;
        let threads: Vec<(String, String, String)> = self
            .db
            .prepare_cached(CHANNEL_THREADS)?
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(channel_json, latest)| {
                let mut summary = decode_channel(channel_json)?.value;
                let id = field(&summary, "id")?.to_string();
                let tasks = self.task_counts(&id, keep)?;
                let unread = self.unread_count(&id, member_id, other_id, keep)?;
                let latest = latest.map(|text| readable_message(self.db, &text)).transpose()?.flatten();
                let is_member = |agent_id: &str| {
                    list(&summary, "members").iter().any(|member| member["agentId"] == agent_id)
                };
                let threads: Vec<Value> = threads
                    .iter()
                    .filter(|(channel_id, agent_id, _)| *channel_id == id && is_member(agent_id))
                    .map(|(_, agent_id, thread_id)| json!({ "agentId": agent_id, "threadId": thread_id }))
                    .collect();
                summary["unreadCount"] = json!(unread);
                summary["activeTasks"] = json!(tasks.running);
                summary["openTasks"] = json!(tasks.open);
                summary["lastMessage"] = latest.as_ref().map_or(Value::Null, last_message);
                summary["threads"] = json!(threads);
                Ok(json!({ "summary": summary, "textlessPreview": latest.as_ref().map(textless_preview) }))
            })
            .collect()
    }

    fn messages(&self, channel_id: &str, before: Option<f64>, limit: Option<f64>) -> Outcome<Vec<String>> {
        let values = params![channel_id, before.unwrap_or(MAX_SAFE_INTEGER), limit.unwrap_or(-1.0)];
        let mut found = self.all_texts(&query("channelStore.messages", &[SHOWN]), values)?;
        found.reverse();
        Ok(found)
    }

    fn messages_where(&self, condition: &str, params: impl Params) -> Outcome<Vec<String>> {
        self.all_texts(&query("channelStore.messagesWhere", &[condition, SHOWN]), params)
    }

    fn messages_mentioning(&self, channel_id: &str, after: f64, values: &[&str]) -> Outcome<Vec<String>> {
        let parts: Vec<&str> = values.iter().map(|value| verbatim_part(value)).collect();
        match parts.as_slice() {
            [] => Ok(Vec::new()),
            [part] => self.messages_where(
                "sequence > ? AND instr(message_json, ?) > 0",
                params![channel_id, after, part],
            ),
            _ => self.messages_where(
                "sequence > ? AND EXISTS (SELECT 1 FROM json_each(?) WHERE instr(message_json, value) > 0)",
                params![channel_id, after, serde_json::to_string(&parts)?],
            ),
        }
    }

    fn in_states(&self, name: &str, channel_id: &str, states: &[&str]) -> Outcome<Vec<String>> {
        if states.is_empty() {
            return Ok(Vec::new());
        }
        let values = std::iter::once(&channel_id).chain(states);
        self.all_texts(&query(name, &[&placeholders(states.len())]), params_from_iter(values))
    }

    fn has_state(&self, name: &str, agent_id: Option<&str>, states: &[&str]) -> Outcome<bool> {
        let values = agent_id.iter().chain(states);
        Ok(!states.is_empty() && self.exists(name, &placeholders(states.len()), params_from_iter(values))?)
    }

    fn tasks(&self, channel_id: &str) -> Outcome<String> {
        Ok(stored_list(&self.texts("channelStore.tasks", [channel_id])?))
    }

    fn assignments(&self, channel_id: &str) -> Outcome<Vec<Assignment>> {
        decoded(self.texts("channelStore.assignments", [channel_id])?, stored_assignment)
    }

    fn agent_work(&self, agent_id: &str, states: &[&str]) -> Outcome<Vec<AgentWork>> {
        if states.is_empty() {
            return Ok(Vec::new());
        }
        let ranking: Vec<String> = (0..states.len()).map(|rank| format!("WHEN ? THEN {rank}")).collect();
        let sql = query("channelStore.agentWork", &[&placeholders(states.len()), &ranking.join(" ")]);
        let values = std::iter::once(&agent_id).chain(states).chain(states);
        let rows: Vec<(String, String)> = self
            .db
            .prepare_cached(&sql)?
            .query_map(params_from_iter(values), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(assignment, channel)| {
                Ok(AgentWork { assignment: stored_assignment(assignment)?, channel: decode_channel(channel)?.raw()? })
            })
            .collect()
    }

    fn page(&self, channel_id: &str, before: Option<f64>, limit: f64, with_extent: bool) -> Outcome<String> {
        let mut messages = self.messages(channel_id, before, Some(limit + 1.0))?;
        let has_older = messages.len() as f64 > limit;
        messages.drain(..messages.len().min(usize::from(has_older)));
        let first = messages.first().filter(|_| has_older);
        let older_cursor = first.map(|text| Ok::<_, Failure>(stored_json(text)?["sequence"].take())).transpose()?;
        let newest = self.messages(channel_id, None, Some(1.0))?;
        let through_sequence = newest.first().map_or(Ok(json!(0)), |text| self.shown_sequence(text))?;
        let cursor = older_cursor.as_ref().and_then(Value::as_f64).filter(|_| with_extent);
        let channel = self.channel(channel_id)?.text;
        let tasks = self.tasks(channel_id)?;
        let messages = stored_list(&messages);
        let extent = cursor.map(|cursor| self.older_extent(channel_id, cursor)).transpose()?;
        let place = reply(PagePlace { older_cursor, through_sequence, extent })?;
        Ok(format!(r#"{{"channel":{channel},"tasks":{tasks},"messages":{messages},"place":{place}}}"#))
    }

    fn shown_sequence(&self, message_json: &str) -> Outcome {
        let mut message = stored_json(message_json)?;
        if !is_channel_message(self.db, &message)? {
            return Err(Failure::message("Invalid stored channel message."));
        }
        Ok(message["sequence"].take())
    }

    fn older_extent(&self, channel_id: &str, before: f64) -> Outcome<OlderExtent> {
        let sql = query("channelStore.olderExtent", &[SHOWN, SHOWN]);
        Ok(self.db.prepare_cached(&sql)?.query_row(params![channel_id, channel_id, before], |row| {
            Ok(OlderExtent { older_count: row.get("older_count")?, oldest_at: row.get("oldest_at")? })
        })?)
    }

    fn commit(
        &mut self,
        operation_id: &str,
        change_json: &str,
        finish: impl FnOnce(&Connection, i64) -> Outcome<()>,
    ) -> Outcome<Raw> {
        let command = format!("channels:{operation_id}");
        if let Some(stored) = command_result(self.db, &command)? {
            return decode_channel(stored)?.raw();
        }
        let mut payload: IndexMap<String, Raw> = serde_json::from_str(change_json)?;
        let tasks = documents(&payload, "tasks")?;
        if !tasks.iter().all(|task| is_channel_task(&task.value)) {
            return Err(Failure::message("Invalid channel task."));
        }
        let channel = next_channel(raw(&payload, "channel")?)?;
        let id = channel.field("id")?.to_string();
        let mut messages = Vec::new();
        for message in documents(&payload, "messages")? {
            let is_new = is_deleted(&message.value)
                || !self.exists("channelStore.commit", "", [&*id, field(&message.value, "id")?])?;
            if is_new {
                messages.push(message);
            }
        }
        payload.insert("channel".to_string(), channel.raw()?);
        let texts: Vec<&str> = messages.iter().map(|message| &*message.text).collect();
        payload.insert("messages".to_string(), RawValue::from_string(format!("[{}]", texts.join(",")))?);
        let change = Change {
            channel,
            messages: messages.into_iter().map(|message| message.value).collect(),
            tasks,
            assignments: documents(&payload, "assignments")?,
        };
        let event = channel_event(&id, "channel.changed", payload);
        self.save(&command, &[event], &change, |db, sequences| {
            let is_channel_only =
                change.messages.is_empty() && change.tasks.is_empty() && change.assignments.is_empty();
            if is_channel_only {
                execute(db, "channelStore.deleteOrchestrationEvents", params![id, sequences[0], id])?;
            }
            finish(db, sequences[0])
        })
    }

    fn save(
        &mut self,
        command: &str,
        events: &[Event<'_, impl Serialize>],
        change: &Change,
        finish: impl FnOnce(&Connection, &[i64]) -> Outcome<()>,
    ) -> Outcome<Raw> {
        dispatch_in_transaction(self.db, command, events, |db, sequences| {
            project(db, self.state, change)?;
            finish(db, sequences)?;
            change.channel.raw()
        })
    }

    fn capture_message(&mut self, channel_json: &str, message_json: &str) -> Outcome<Raw> {
        let (channel, message) = (stored_json(channel_json)?, stored_json(message_json)?);
        let prefix = format!("capture:{}:{}:", field(&channel, "id")?, message["id"]);
        let change = format!(
            r#"{{"channel":{channel_json},"messages":[{message_json}],"tasks":[],"assignments":[]}}"#
        );
        self.commit(&format!("{prefix}{}", clock::uuid()), &change, |db, sequence| {
            let low = format!("channels:{prefix}");
            let high = format!("{low}\u{ffff}");
            let range = "command_id > ? AND command_id < ?";
            let commands = all_texts(
                db,
                &mutation("channelStore.deleteOrchestrationEventsForCaptureMessage", &[range, range]),
                params![low, high, sequence, low, high],
            )?;
            delete_receipts_of(db, &commands)
        })
    }

    fn delete_message(&mut self, channel_json: &str, message_json: &str) -> Outcome<Raw> {
        let deleted = deleted_message(&stored_json(message_json)?)?;
        let channel = with_next_revision(stored_json(channel_json)?);
        let id = channel.field("id")?.to_string();
        let command = format!("channels:message-deleted:{id}:{}:{}", field(&deleted, "id")?, clock::uuid());
        let payload = json!({ "channel": channel.value, "messages": [deleted], "tasks": [], "assignments": [] });
        let events = [channel_event(&id, "channel.changed", payload)];
        self.save(&command, &events, &Change::of(channel, vec![deleted.clone()]), |db, _| {
            let sql = query("channelStore.deleteMessage", &[]);
            let events: Vec<(i64, String)> = db
                .prepare_cached(&sql)?
                .query_map(params![id, deleted["id"].to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (sequence, payload) in events {
                let event = serde_json::from_str(&payload).ok();
                if let Some(event) = event.and_then(|event| without_message(event, &deleted)) {
                    execute(db, "channelStore.updateOrchestrationEvents", params![event.to_string(), sequence])?;
                }
            }
            Ok(())
        })
    }

    fn delete_history(&mut self, channel_json: &str) -> Outcome<bool> {
        let channel = with_next_revision(stored_json(channel_json)?);
        let id = channel.field("id")?.to_string();
        let through_sequence = self.stored_sequence(&id)?;
        if through_sequence == 0 {
            return Ok(false);
        }
        let summary = Summary { version: self.summary(&id)?.version + 1, through_sequence, text: String::new() };
        let change = json!({ "channel": channel.value, "messages": [], "tasks": [], "assignments": [] });
        let events = [
            channel_event(&id, "channel.changed", change),
            channel_event(&id, "channel.summarized", serde_json::to_value(&summary)?),
        ];
        let command = format!("channels:history-deleted:{id}:{}", clock::uuid());
        self.save(&command, &events, &Change::of(channel, Vec::new()), |db, own_sequences| {
            empty_messages(db, &id)?;
            write_summary(db, &id, &summary)?;
            empty_events(db, &id, own_sequences)
        })?;
        Ok(true)
    }

    fn context(&self, channel_id: &str, agent_id: &str) -> Outcome<Context> {
        let found = self
            .db
            .prepare_cached(&query("channelStore.context", &[]))?
            .query_row([channel_id, agent_id], |row| {
                Ok(Context {
                    thread_id: row.get("thread_id")?,
                    session_id: row.get("session_id")?,
                    through_sequence: row.get("through_sequence")?,
                    summary_version: row.get("summary_version")?,
                })
            })
            .optional()?;
        if let Some(context) = found {
            return Ok(context);
        }
        let thread_id = format!("openbot-thread-{}", clock::uuid());
        let payload = json!({ "agentId": agent_id, "threadId": thread_id });
        let events = [channel_event(channel_id, "channel.context-created", payload)];
        dispatch(self.db, &format!("channel-context:{channel_id}:{agent_id}"), &events, |db, sequences| {
            let now = clock::now_iso();
            let title = channel(db, channel_id)?;
            let thread = params![thread_id, agent_id, title.field("name")?, now, now, sequences[0]];
            execute(db, "channelStore.insertThreads", thread)?;
            execute(db, "channelStore.insertChannelContexts", [channel_id, agent_id, &thread_id])?;
            Ok(Context { thread_id: thread_id.clone(), session_id: None, through_sequence: 0, summary_version: 0 })
        })
    }

    fn context_threads(&self, name: &str, params: impl Params) -> Outcome<Vec<ContextThread>> {
        let is_execution = name == "channelStore.executionThreads";
        let mut statement = self.db.prepare_cached(&query(name, &[]))?;
        let rows = statement.query_map(params, |row| {
            let agent_id = Some(row.get("agent_id")?);
            let (id, agent_id) = if is_execution { (agent_id, None) } else { (None, agent_id) };
            let channel_id = is_execution.then(|| row.get("channel_id")).transpose()?;
            Ok(ContextThread { id, agent_id, thread_id: row.get("thread_id")?, channel_id })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn clear_agent_contexts(&self, agent_id: &str) -> Outcome<()> {
        let threads = self.texts("channelStore.contextThreadsForAgent", [agent_id])?;
        if threads.is_empty() {
            return Ok(());
        }
        let event = Event {
            aggregate_type: "channel-agent",
            aggregate_id: agent_id,
            event_type: "channel.agent-contexts-cleared".to_string(),
            occurred_at: None,
            payload: json!({ "threadIds": threads }),
        };
        let command = format!("channel-agent-contexts-cleared:{agent_id}:{}", clock::uuid());
        dispatch(self.db, &command, &[event], |db, sequences| {
            let now = clock::now_iso();
            for thread_id in &threads {
                let channel_id = self.optional_text(&query("channelStore.clearAgentContexts", &[]), [thread_id])?;
                let sql = query("channelStore.clearAgentContextsProjectionThreads", &[]);
                let thread: Option<(String, String)> =
                    db.prepare_cached(&sql)?.query_row([thread_id], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
                let (Some(channel_id), Some((title, created_at))) = (channel_id, thread) else { continue };
                delete_thread_records(db, thread_id)?;
                execute(db, "channelStore.deleteChannelContexts", [thread_id])?;
                execute(db, "channelStore.deleteThreads", [thread_id])?;
                let thread = params![thread_id, agent_id, title, created_at, now, sequences[0]];
                execute(db, "channelStore.insertThreads", thread)?;
                execute(db, "channelStore.insertChannelContexts", [&*channel_id, agent_id, thread_id])?;
            }
            Ok(())
        })
    }

    fn delete(&mut self, channel_id: &str, operation_id: Option<&str>) -> Outcome<()> {
        if !self.exists("channelStore.exists", "", [channel_id])? {
            return Err(Failure::text("error.backend.channelNotFound"));
        }
        let threads = self.texts("channelStore.contextThreads", [channel_id])?;
        let command = format!("channel-delete:{}", operation_id.map_or_else(clock::uuid, str::to_string));
        let events = [channel_event(channel_id, "channel.deleted", json!({ "threadIds": threads }))];
        dispatch_in_transaction(self.db, &command, &events, |db, _| {
            self.state.forget_counts(channel_id);
            replace_member_folders(db, self.state, channel_id, None)?;
            let memories = all_texts(db, &query("channelStore.delete", &[]), [channel_id])?;
            let routines = routine_ids(db, channel_id)?;
            forget_routine_webhooks(db, &routines)?;
            delete_aggregate_history(db, "channel", &[channel_id])?;
            delete_aggregate_history(db, "channel-memory", &borrowed(&memories))?;
            delete_aggregate_history(db, "channel-routine", &borrowed(&routines))?;
            delete_aggregate_history(db, "channel-routine-run", &borrowed(&routines))?;
            if !routines.is_empty() {
                let marks = placeholders(routines.len());
                let sql = mutation("channelStore.deleteChannelRoutineTriggers", &[&marks]);
                db.prepare(&sql)?.execute(params_from_iter(&routines))?;
            }
            delete_channel_rows(db, channel_id, &DELETED_WITH_CHANNEL)?;
            for thread_id in &threads {
                delete_thread_records(db, thread_id)?;
                execute(db, "channelStore.deleteThreads", [thread_id])?;
            }
            Ok(())
        })
    }

    fn accept_context(
        &self,
        channel_id: &str,
        agent_id: &str,
        session_id: &str,
        through: f64,
        version: f64,
    ) -> Outcome<()> {
        let current: Option<(Option<String>, f64, f64)> = self
            .db
            .prepare_cached(&query("channelStore.acceptContext", &[]))?
            .query_row([channel_id, agent_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .optional()?;
        if current.is_some_and(|current| current == (Some(session_id.to_string()), through, version)) {
            return Ok(());
        }
        let payload = json!({
            "agentId": agent_id,
            "sessionId": session_id,
            "throughSequence": number_value(through),
            "summaryVersion": number_value(version),
        });
        let events = [channel_event(channel_id, "channel.context-accepted", payload)];
        dispatch(self.db, &format!("channel-context-accepted:{}", clock::uuid()), &events, |db, _| {
            let values = params![session_id, through, version, channel_id, agent_id];
            execute(db, "channelStore.updateChannelContextsForAcceptContext", values)
        })
    }

    fn reset_contexts(&self, session_id: &str) -> Outcome<()> {
        let contexts: Vec<(String, String)> = self
            .db
            .prepare_cached(&query("channelStore.resetContextsForSession", &[]))?
            .query_map([session_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (channel_id, agent_id) in contexts {
            self.accept_context(&channel_id, &agent_id, session_id, 0.0, 0.0)?;
        }
        Ok(())
    }

    fn summary(&self, channel_id: &str) -> Outcome<Summary> {
        let mut statement = self.db.prepare_cached(&query("channelStore.summary", &[]))?;
        let found = statement.query_row([channel_id], |row| {
            Ok(Summary {
                version: row.get("version")?,
                through_sequence: row.get("through_sequence")?,
                text: row.get("text")?,
            })
        });
        Ok(found.optional()?.unwrap_or_default())
    }

    fn save_summary(&self, channel_id: &str, summary_json: &str) -> Outcome<()> {
        let summary: Summary = serde_json::from_value(stored_json(summary_json)?)?;
        let payload = RawValue::from_string(summary_json.to_string())?;
        let events = [channel_event(channel_id, "channel.summarized", payload)];
        dispatch(self.db, &format!("channel-summary:{channel_id}:{}", summary.version), &events, |db, _| {
            write_summary(db, channel_id, &summary)
        })
    }

    fn adopt_reads(&mut self, from: &str, to: &str) -> Outcome<()> {
        if from == to {
            return Ok(());
        }
        let reads: Vec<(String, f64)> = self
            .db
            .prepare_cached(&query("channelStore.adoptReads", &[]))?
            .query_map([from], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (channel_id, through) in reads {
            if !self.exists("channelStore.hasReadCursor", "", [&*channel_id, to])? {
                self.mark_read(&channel_id, to, through, &format!("adopt:{from}:{channel_id}"))?;
            }
        }
        Ok(())
    }

    fn mark_read(&mut self, channel_id: &str, member_id: &str, sequence: f64, operation_id: &str) -> Outcome<Raw> {
        let through = sequence.min(self.stored_sequence(channel_id)? as f64);
        let sql = query("channelStore.markRead", &[]);
        let current: Option<f64> =
            self.db.prepare_cached(&sql)?.query_row([channel_id, member_id], |row| row.get(0)).optional()?;
        if current.is_some_and(|current| through <= current) {
            return self.channel(channel_id)?.raw();
        }
        let payload = json!({ "memberId": member_id, "throughSequence": number_value(through) });
        let events = [channel_event(channel_id, "channel.read", payload)];
        dispatch(self.db, &format!("channel-read:{member_id}:{operation_id}"), &events, |db, _| {
            self.state.unread.remove(channel_id);
            execute(db, "channelStore.upsertChannelReads", params![channel_id, member_id, through])?;
            channel(db, channel_id)?.raw()
        })
    }

    fn rebuild(&mut self, channel_id: &str) -> Outcome<()> {
        require_transaction(self.db)?;
        self.state.forget_counts(channel_id);
        let events: Vec<(String, String, String, i64)> = self
            .db
            .prepare_cached(&query("channelStore.rebuild", &[]))?
            .query_map([channel_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        delete_channel_rows(self.db, channel_id, &REBUILT)?;
        for (kind, payload, occurred_at, sequence) in events {
            self.replay(channel_id, &kind, &stored_json(&payload)?, &occurred_at, sequence)?;
        }
        Ok(())
    }

    fn replay(
        &mut self,
        channel_id: &str,
        kind: &str,
        event: &Value,
        occurred_at: &str,
        sequence: i64,
    ) -> Outcome<()> {
        let problem = match kind {
            "channel.changed" => "Invalid channel change event.",
            "channel.context-created" => "Invalid channel context event.",
            "channel.context-accepted" => "Invalid context acceptance event.",
            "channel.summarized" => "Invalid channel summary event.",
            "channel.read" => "Invalid channel read event.",
            _ => "Unknown channel event.",
        };
        let invalid = || Failure::message(if event.is_object() { problem } else { "Invalid channel event." });
        let text = |key: &str| event[key].as_str().ok_or_else(invalid);
        let number = |key: &str| event[key].as_f64().ok_or_else(invalid);
        match kind {
            "channel.changed" => {
                let rows = |key: &str| event[key].as_array().cloned().ok_or_else(invalid);
                let (messages, tasks) = (rows("messages")?, rows("tasks")?);
                let assignments = rows("assignments")?;
                for message in &messages {
                    if !is_channel_message(self.db, message)? {
                        return Err(invalid());
                    }
                }
                if !tasks.iter().all(is_channel_task) {
                    return Err(invalid());
                }
                let change = Change {
                    channel: decode_channel(event["channel"].to_string())?,
                    messages,
                    tasks: tasks.into_iter().map(Document::of).collect(),
                    assignments: assignments
                        .iter()
                        .map(|value| Ok(Document::of(serde_json::to_value(decode_assignment(value)?)?)))
                        .collect::<Outcome<_>>()?,
                };
                project(self.db, self.state, &change)
            }
            "channel.context-created" => {
                let (agent_id, thread_id) = (text("agentId")?, text("threadId")?);
                let title = self.channel(channel_id)?;
                let thread =
                    params![thread_id, agent_id, title.field("name")?, occurred_at, occurred_at, sequence];
                execute(self.db, "channelStore.insertThreadsForRebuild", thread)?;
                execute(self.db, "channelStore.insertChannelContexts", [channel_id, agent_id, thread_id])
            }
            "channel.context-accepted" => execute(
                self.db,
                "channelStore.updateChannelContextsForAcceptContext",
                params![
                    text("sessionId")?,
                    number("throughSequence")?,
                    number("summaryVersion")?,
                    channel_id,
                    text("agentId")?
                ],
            ),
            "channel.summarized" => execute(
                self.db,
                "channelStore.insertChannelSummaries",
                params![channel_id, number("version")?, number("throughSequence")?, text("text")?],
            ),
            "channel.read" => execute(
                self.db,
                "channelStore.upsertChannelReads",
                params![channel_id, text("memberId")?, number("throughSequence")?],
            ),
            _ => Err(invalid()),
        }
    }
}

fn all_texts(db: &Connection, sql: &str, params: impl Params) -> Outcome<Vec<String>> {
    Ok(db.prepare_cached(sql)?.query_map(params, |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

fn execute(db: &Connection, name: &str, params: impl Params) -> Outcome<()> {
    db.prepare_cached(&mutation(name, &[]))?.execute(params)?;
    Ok(())
}

fn borrowed(items: &[String]) -> Vec<&str> {
    items.iter().map(String::as_str).collect()
}

fn decoded<T>(texts: Vec<String>, decode: impl Fn(String) -> Outcome<T>) -> Outcome<Vec<T>> {
    texts.into_iter().map(decode).collect()
}

fn stored_list(documents: &[String]) -> String {
    without_lone_surrogates(&format!("[{}]", documents.join(",")))
}

fn raw<'a>(fields: &'a IndexMap<String, Raw>, key: &str) -> Outcome<&'a RawValue> {
    fields.get(key).map(|value| &**value).ok_or_else(|| Failure::message(format!("The channel change has no {key}.")))
}

fn documents(fields: &IndexMap<String, Raw>, key: &str) -> Outcome<Vec<Document>> {
    let items: Vec<Raw> = serde_json::from_str(raw(fields, key)?.get())?;
    items.into_iter().map(|item| Document::parse(item.get())).collect()
}

fn channel_event<'a, P>(channel_id: &'a str, event_type: &str, payload: P) -> Event<'a, P> {
    Event {
        aggregate_type: "channel",
        aggregate_id: channel_id,
        event_type: event_type.to_string(),
        occurred_at: None,
        payload,
    }
}

fn channel(db: &Connection, channel_id: &str) -> Outcome<Document> {
    let stored: Option<String> = db
        .prepare_cached(&query("channelStore.get", &[]))?
        .query_row([channel_id], |row| row.get("channel_json"))
        .optional()?;
    decode_channel(stored.ok_or_else(|| Failure::text("error.backend.channelNotFound"))?)
}

fn next_revision(channel: &Value) -> Value {
    number_value(channel["revision"].as_f64().unwrap_or(0.0) + 1.0)
}

fn with_next_revision(mut channel: Value) -> Document {
    channel["revision"] = next_revision(&channel);
    Document::of(channel)
}

fn next_channel(channel: &RawValue) -> Outcome<Document> {
    let value = stored_json(channel.get())?;
    let mut fields: IndexMap<String, Raw> = serde_json::from_str(channel.get())?;
    if browser_left_channel(&value) {
        fields.insert("browser".to_string(), RawValue::from_string(r#"{"kind":"none"}"#.to_string())?);
    }
    fields.insert("revision".to_string(), RawValue::from_string(next_revision(&value).to_string())?);
    Document::parse(serde_json::to_string(&fields)?)
}

fn last_message(entry: &Value) -> Value {
    let (author, message) = (&entry["author"], &entry["message"]);
    json!({
        "authorName": author["name"],
        "author": { "kind": author["kind"], "id": author["id"] },
        "status": message["status"],
        "text": utf16_slice(message["text"].as_str().unwrap_or(""), 0, PREVIEW_SOURCE),
        "at": message["createdAt"],
    })
}

fn textless_preview(entry: &Value) -> &'static str {
    let message = &entry["message"];
    if message.get("questionPrompt").is_some() {
        "Asked a question"
    } else if !list(message, "attachments").is_empty() {
        "Sent an attachment"
    } else {
        "Sent a message"
    }
}

fn replace_member_folders(
    db: &Connection,
    state: &mut State,
    channel_id: &str,
    next: Option<FolderSource>,
) -> Outcome<()> {
    let sql = query("channelStore.replaceMemberFolders", &["channel_json"]);
    let stored: Option<String> = db.prepare_cached(&sql)?.query_row([channel_id], |row| row.get(0)).optional()?;
    let previous = stored.and_then(|channel| FolderSource::stored(&channel));
    if previous != next {
        state.folders = None;
        state.moved_folders.push([previous, next].into_iter().flatten().flat_map(|source| source.agent_ids).collect());
    }
    Ok(())
}

fn project(db: &Connection, state: &mut State, change: &Change) -> Outcome<()> {
    let channel_id = change.channel.field("id")?;
    state.forget_counts(channel_id);
    replace_member_folders(db, state, channel_id, FolderSource::of(&change.channel.value))?;
    execute(db, "channelStore.upsertChannels", [channel_id, &change.channel.text])?;
    for message in &change.messages {
        project_message(db, state, channel_id, message)?;
    }
    for task in &change.tasks {
        execute(db, "channelStore.upsertChannelTasks", [task.field("id")?, channel_id, &task.text])?;
    }
    for assignment in &change.assignments {
        let values = params![
            assignment.field("id")?,
            channel_id,
            assignment.field("taskId")?,
            assignment.value["deliveryId"].as_str(),
            assignment.text
        ];
        execute(db, "channelStore.upsertChannelAssignments", values)?;
    }
    Ok(())
}

struct StoredMessage {
    sequence: i64,
    text: String,
    is_streaming: bool,
    is_deleted: bool,
}

fn project_message(db: &Connection, state: &mut State, channel_id: &str, message: &Value) -> Outcome<()> {
    let message_id = field(message, "id")?;
    let stored = db
        .prepare_cached(&query("channelStore.project", &[]))?
        .query_row([channel_id, message_id], |row| {
            let status: rusqlite::types::Value = row.get("status")?;
            let deleted: rusqlite::types::Value = row.get("deleted")?;
            Ok(StoredMessage {
                sequence: row.get("sequence")?,
                text: row.get("message_json")?,
                is_streaming: status == rusqlite::types::Value::Text("streaming".to_string()),
                is_deleted: deleted == rusqlite::types::Value::Integer(1),
            })
        })
        .optional()?;
    if stored.as_ref().is_some_and(|stored| stored.is_deleted) && !is_deleted(message) {
        return Ok(());
    }
    let sequence = match &stored {
        Some(stored) => stored.sequence,
        None => db
            .prepare_cached(&query("channelStore.projectProjectionChannelMessages", &[]))?
            .query_row([channel_id], |row| row.get("next"))?,
    };
    let mut projected = message.clone();
    projected["sequence"] = json!(sequence);
    let values = params![channel_id, message_id, sequence, projected.to_string()];
    execute(db, "channelStore.upsertChannelMessages", values)?;
    let Some(stored) = stored else { return Ok(()) };
    let before = stored_json(&stored.text)?;
    if is_channel_message(db, &before)? && has_same_model_content(&before, message) {
        return Ok(());
    }
    if !stored.is_streaming {
        *state.completed_changes.entry(channel_id.to_string()).or_default() += 1;
    }
    execute(db, "channelStore.updateChannelSummaries", params![channel_id, sequence])?;
    execute(db, "channelStore.updateChannelContexts", params![channel_id, sequence])
}

fn write_summary(db: &Connection, channel_id: &str, summary: &Summary) -> Outcome<()> {
    let values = params![channel_id, summary.version, summary.through_sequence, summary.text];
    execute(db, "channelStore.upsertChannelSummaries", values)
}

fn empty_messages(db: &Connection, channel_id: &str) -> Outcome<()> {
    for message_id in all_texts(db, &query("channelStore.deleteHistory", &[SHOWN]), [channel_id])? {
        let stored: String = db
            .prepare_cached(&query("channelStore.deleteHistoryProjectionChannelMessages", &[]))?
            .query_row([channel_id, &message_id], |row| row.get(0))?;
        let message = stored_json(&stored)?;
        if is_channel_message(db, &message)? {
            let emptied = deleted_message(&message)?.to_string();
            execute(db, "channelStore.updateChannelMessages", params![emptied, channel_id, message_id])?;
        }
    }
    Ok(())
}

fn empty_events(db: &Connection, channel_id: &str, own_sequences: &[i64]) -> Outcome<()> {
    let sequences: Vec<i64> = db
        .prepare_cached(&query("channelStore.deleteHistoryOrchestrationEvents", &[]))?
        .query_map([channel_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for sequence in sequences.into_iter().filter(|sequence| !own_sequences.contains(sequence)) {
        let (kind, payload): (String, String) = db
            .prepare_cached(&query("channelStore.deleteHistoryOrchestrationEvents2", &[]))?
            .query_row([sequence], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let Ok(event) = serde_json::from_str(&payload) else { continue };
        let emptied = if kind == "channel.summarized" { without_summary(event) } else { without_messages(event)? };
        if let Some(event) = emptied {
            execute(db, "channelStore.updateOrchestrationEvents", params![event.to_string(), sequence])?;
        }
    }
    Ok(())
}

fn delete_channel_rows(db: &Connection, channel_id: &str, tables: &[&str]) -> Outcome<()> {
    for table in tables {
        db.prepare_cached(&mutation("channelStore.deleteChannel", &[table]))?.execute([channel_id])?;
    }
    execute(db, "channelStore.deleteChannels", [channel_id])
}

fn delete_thread_records(db: &Connection, thread_id: &str) -> Outcome<()> {
    delete_aggregate_history(db, "thread", &[thread_id])?;
    execute(db, "databaseCore.deleteAttachments", [format!("{thread_id}:"), format!("{thread_id};")])
}

fn routine_ids(db: &Connection, channel_id: &str) -> Outcome<Vec<String>> {
    let mut ids: IndexSet<String> =
        all_texts(db, &query("channelStore.channelRoutineIds", &[]), [channel_id])?.into_iter().collect();
    for table in ["projection_channel_routines", "projection_channel_routine_runs"] {
        ids.extend(all_texts(db, &query("channelStore.channelRoutineIdsWHERE", &[table]), [channel_id])?);
    }
    Ok(ids.into_iter().collect())
}

fn forget_routine_webhooks(db: &Connection, routine_ids: &[String]) -> Outcome<()> {
    let table = "projection_channel_routine_webhooks";
    let now = clock::now_iso();
    for routine_id in routine_ids {
        db.prepare_cached(&mutation("webhookRouteStore.insertWebhookRouteRevocations", &[table]))?
            .execute([&now, routine_id])?;
        db.prepare_cached(&format!("DELETE FROM {table} WHERE routine_id = ?"))?.execute([routine_id])?;
        let receipts = "webhookRouteStore.deleteWebhookReceiptsForRevokeRoutineWebhooks";
        execute(db, receipts, ["channel", routine_id])?;
    }
    Ok(())
}
