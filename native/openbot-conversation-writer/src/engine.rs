mod current;
pub mod history;
mod maintenance;
pub mod retention;

use openbot_sql::{error_parts, js_json, js_text, sql_value};
use rusqlite::{
    Connection, OptionalExtension, Transaction, TransactionBehavior, params, params_from_iter,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

const CONVERSATION_UPDATED: &str = "conversation.snapshot-updated";
const ORDERED_THREAD_MESSAGES: &str = "WITH ordered AS (
  SELECT created_at, ordinal, message_id, author, item_type, group_start, group_first, group_id, turn_rank
  FROM projection_thread_messages WHERE thread_id = ?
)";
const ORDER_KEY_COLUMNS: &str =
    "group_start, group_first, group_id, turn_rank, created_at, ordinal, message_id";
const ORDER_KEY_DESC: &str = "group_start DESC, group_first DESC, group_id DESC, turn_rank DESC, created_at DESC, ordinal DESC, message_id DESC";
const ROLE_RANK_SQL: &str = "CASE
      WHEN author = 'user' THEN 0
      WHEN author = 'assistant' THEN CASE WHEN item_type IN ('commentary', 'plan') THEN 1 ELSE 3 END
      WHEN json_extract(message_json, '$.exchange.direction') = 'incoming' THEN 0
      ELSE 2
    END";
const STEERED_SQL: &str = "json_extract(message_json, '$.steered') IS 1";

fn uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn parse_iso_millis(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let digit = |at: usize| -> Option<i64> {
        let b = *bytes.get(at)?;
        if b.is_ascii_digit() {
            Some(i64::from(b - b'0'))
        } else {
            None
        }
    };
    let num = |from: usize, len: usize| -> Option<i64> {
        let mut value = 0i64;
        for offset in from..from + len {
            value = value * 10 + digit(offset)?;
        }
        Some(value)
    };
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year = num(0, 4)?;
    let month = num(5, 2)?;
    let day = num(8, 2)?;
    let hour = num(11, 2)?;
    let minute = num(14, 2)?;
    let second = num(17, 2)?;
    let mut zone = 19;
    let mut millis = 0;
    if bytes.get(zone) == Some(&b'.') {
        zone += 1;
        let start = zone;
        while bytes.get(zone).is_some_and(u8::is_ascii_digit) {
            zone += 1;
        }
        millis = match zone - start {
            0 => return None,
            1 => digit(start)? * 100,
            2 => num(start, 2)? * 10,
            _ => num(start, 3)?,
        };
    }
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 24
        || minute > 59
        || second > 59
        || (hour == 24 && minute + second + millis != 0)
    {
        return None;
    }
    let offset = match &bytes[zone..] {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] | [sign @ (b'+' | b'-'), _, _, _, _] => {
            let hours = num(zone + 1, 2)?;
            let minutes = num(bytes.len() - 2, 2)?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            (hours * 60 + minutes) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => return None,
    };
    Some(
        days_from_civil(year, month, day) * 86_400_000
            + hour * 3_600_000
            + (minute - offset) * 60_000
            + second * 1000
            + millis,
    )
}

fn iso_from_millis(millis: i64) -> String {
    let days = millis.div_euclid(86_400_000);
    let rem = millis.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        year,
        month,
        day,
        rem / 3_600_000,
        (rem / 60_000) % 60,
        (rem / 1000) % 60,
        rem % 1000
    )
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Deserialize)]
struct ChangesInput {
    #[serde(rename = "agentId")]
    agent_id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(rename = "activeTurnId")]
    active_turn_id: Option<String>,
    #[serde(rename = "changedMessages", default)]
    changed_messages: Vec<Value>,
    #[serde(rename = "removedMessageIds", default)]
    removed_message_ids: Vec<String>,
    #[serde(rename = "deletedMessageIds", default)]
    deleted_message_ids: Vec<String>,
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(default)]
    detail: Option<Value>,
    #[serde(rename = "commandId")]
    command_id: String,
    #[serde(rename = "commandIdGenerated", default)]
    command_id_generated: bool,
    now: String,
}

#[derive(Deserialize)]
struct AppendInput {
    #[serde(rename = "agentId")]
    agent_id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(rename = "activeTurnId")]
    active_turn_id: Option<String>,
    message: Value,
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(default)]
    detail: Option<Value>,
    #[serde(rename = "commandId")]
    command_id: String,
    now: String,
}

#[derive(Deserialize)]
struct StreamInput {
    #[serde(default, rename = "snapshotRevision")]
    snapshot_revision: Option<i64>,
    #[serde(rename = "agentId")]
    agent_id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(rename = "activeTurnId")]
    active_turn_id: Option<String>,
    message: Value,
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(default)]
    detail: Option<Value>,
    #[serde(rename = "commandId")]
    command_id: String,
    now: String,
}

#[derive(Deserialize)]
struct UpsertInput {
    #[serde(rename = "agentId")]
    agent_id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(default, rename = "activeTurnId")]
    active_turn_id: Option<String>,
    #[serde(default, rename = "hasActiveTurnId")]
    has_active_turn_id: bool,
    message: Value,
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(default)]
    detail: Option<Value>,
    #[serde(rename = "commandId")]
    command_id: String,
    now: String,
}

#[derive(Deserialize)]
struct ReplaceAgentsInput {
    #[serde(rename = "commandId")]
    command_id: String,
    agents: Vec<Value>,
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(default, rename = "modelChange")]
    model_change: Option<Value>,
    now: String,
}

#[derive(Deserialize)]
struct StageInput {
    staged: String,
    now: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", content = "input", rename_all = "camelCase")]
enum Command {
    PersistConversationChanges(ChangesInput),
    AppendConversationMessage(AppendInput),
    PersistStreamingMessage(StreamInput),
    WriteStreamUpdates(Vec<StreamInput>),
    StageHistory(StageInput),
    CompactHistory(i64),
    IndexMessages(usize),
    PruneRetention(retention::Cursor),
    SaveSnapshot(current::Save),
    PersistConversation(SnapshotInput),
    UpsertProviderHistoryMessage(UpsertInput),
    DeleteThreadHistory(DeleteHistoryInput),
    ImportProviderHistoryMessages(ImportInput),
    ReplaceMailboxState(MailboxInput),
    ApplyMailboxChanges(MailboxInput),
    PersistConversationAndMailbox(MailboxComboInput),
    PersistConversationChangesAndMailbox(MailboxComboInput),
    ReplaceAgents(ReplaceAgentsInput),
}

#[derive(Deserialize)]
struct RequestId {
    id: u64,
}

#[derive(Deserialize)]
struct Request {
    id: u64,
    command: Command,
}

#[derive(Default)]
pub struct WriterState {
    streamed: HashMap<String, i64>,
    streamed_order: std::collections::VecDeque<String>,
}

impl WriterState {
    fn get_streamed(&self, key: &str) -> Option<i64> {
        self.streamed.get(key).copied()
    }

    fn set_streamed(&mut self, key: String, sequence: i64) {
        if self.streamed.contains_key(&key) {
            self.streamed_order.retain(|existing| existing != &key);
        }
        self.streamed.insert(key.clone(), sequence);
        self.streamed_order.push_back(key);
        while self.streamed.len() > 1024 {
            let Some(oldest) = self.streamed_order.pop_front() else {
                break;
            };
            self.streamed.remove(&oldest);
        }
    }
}

fn streamed_key(thread_id: &str, event_type: &str, message_id: &str) -> String {
    serde_json::to_string(&[thread_id, event_type, message_id]).unwrap_or_default()
}

fn text_field(object: &Value, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_string)
}

fn receipt_revision(connection: &Connection, command_id: &str) -> Result<Option<i64>, String> {
    let row = connection
        .query_row(
            "SELECT result_json FROM orchestration_command_receipts WHERE command_id = ?",
            [command_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    row.map(|text| {
        let parsed: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        parsed
            .get("revision")
            .and_then(Value::as_i64)
            .ok_or_else(|| "Invalid receipt result.".to_string())
    })
    .transpose()
}

fn insert_receipt(
    transaction: &Transaction,
    command_id: &str,
    now: &str,
    sequence: i64,
    result: &Value,
) -> Result<(), String> {
    let result_json = serde_json::to_string(result).map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO orchestration_command_receipts (command_id, accepted_at, first_sequence, last_sequence, result_json) VALUES (?, ?, ?, ?, ?)",
            params![command_id, now, sequence, sequence, result_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

struct OrderInputs {
    turn: Option<String>,
    inputs: String,
    keyed: bool,
}

fn read_order_inputs(
    transaction: &Transaction,
    thread_id: &str,
    message_ids: &[String],
) -> Result<HashMap<String, OrderInputs>, String> {
    let mut out = HashMap::new();
    let sql = format!(
        "SELECT NULLIF(turn_id, '') AS turn, created_at || char(0) || ordinal || char(0) || ({ROLE_RANK_SQL}) || char(0) || ({STEERED_SQL}) AS inputs, group_id IS NOT NULL AS keyed FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?"
    );
    let mut statement = transaction
        .prepare(&sql)
        .map_err(|error| error_parts(&error).0)?;
    for message_id in message_ids {
        let row = statement
            .query_row(params![thread_id, message_id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .optional()
            .map_err(|error| error_parts(&error).0)?;
        if let Some((turn, inputs, keyed)) = row {
            out.insert(
                message_id.clone(),
                OrderInputs {
                    turn,
                    inputs,
                    keyed: keyed != 0,
                },
            );
        }
    }
    Ok(out)
}

pub fn refresh_order_sql(filter: &str) -> String {
    format!(
        "WITH ranked AS (
  SELECT message_id, created_at, ordinal, NULLIF(turn_id, '') AS turn, {ROLE_RANK_SQL} AS role_rank,
    {STEERED_SQL} AS steered, item_type = 'question_prompt' AS question
  FROM projection_thread_messages WHERE thread_id = ? {filter}
), steers AS (
  SELECT *, role_rank = 0 AND created_at > CASE WHEN steered THEN MIN(created_at) OVER (PARTITION BY turn)
    ELSE MIN(CASE WHEN question THEN created_at END) OVER (PARTITION BY turn) END AS late_steer
  FROM ranked
), keyed AS (
  SELECT message_id,
    CASE WHEN turn IS NULL THEN created_at ELSE MIN(created_at) OVER turn_by_time END AS group_start,
    CASE WHEN turn IS NULL THEN ordinal ELSE FIRST_VALUE(ordinal) OVER turn_by_time END AS group_first,
    CASE WHEN turn IS NULL THEN 'message:' || message_id ELSE 'turn:' || turn END AS group_id,
    CASE WHEN turn IS NULL THEN 0
      WHEN SUM(role_rank = 0) OVER turn_by_time >= 2 OR SUM(late_steer) OVER turn_by_time >= 1 THEN 4
      ELSE role_rank END AS turn_rank
  FROM steers
  WINDOW turn_by_time AS (PARTITION BY turn ORDER BY created_at, ordinal)
)
UPDATE projection_thread_messages AS message
SET group_start = keyed.group_start, group_first = keyed.group_first,
  group_id = keyed.group_id, turn_rank = keyed.turn_rank
FROM keyed
WHERE message.thread_id = ? AND message.message_id = keyed.message_id
  AND (message.group_start, message.group_first, message.group_id, message.turn_rank)
    IS NOT (keyed.group_start, keyed.group_first, keyed.group_id, keyed.turn_rank)"
    )
}

fn refresh_order(
    transaction: &Transaction,
    thread_id: &str,
    filter: &str,
    key: Option<&str>,
) -> Result<(), String> {
    let sql = refresh_order_sql(filter);
    match key {
        Some(key_value) => {
            transaction
                .execute(&sql, params![thread_id, key_value, thread_id])
                .map_err(|error| error_parts(&error).0)?;
        }
        None => {
            transaction
                .execute(&sql, params![thread_id, thread_id])
                .map_err(|error| error_parts(&error).0)?;
        }
    }
    Ok(())
}

fn refresh_changed_order(
    transaction: &Transaction,
    thread_id: &str,
    before: &HashMap<String, OrderInputs>,
    message_ids: &[String],
) -> Result<(), String> {
    let unique_ids: Vec<&String> = {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for id in message_ids {
            if seen.insert(id.clone()) {
                out.push(id);
            }
        }
        out
    };
    let after = read_order_inputs(
        transaction,
        thread_id,
        &unique_ids
            .iter()
            .map(|id| (*id).clone())
            .collect::<Vec<_>>(),
    )?;
    let mut turns: Vec<String> = Vec::new();
    let mut singles: Vec<String> = Vec::new();
    for id in &unique_ids {
        let previous = before.get(*id);
        let current = after.get(*id);
        if let (Some(prev), Some(curr)) = (previous, current)
            && curr.keyed
            && prev.inputs == curr.inputs
            && prev.turn == curr.turn
        {
            continue;
        }
        if let Some(prev) = previous
            && let Some(turn) = &prev.turn
            && !turns.contains(turn)
        {
            turns.push(turn.clone());
        }
        if let Some(curr) = current {
            if let Some(turn) = &curr.turn {
                if !turns.contains(turn) {
                    turns.push(turn.clone());
                }
            } else if !singles.contains(id) {
                singles.push((*id).clone());
            }
        }
    }
    for turn in &turns {
        refresh_order(transaction, thread_id, "AND turn_id = ?", Some(turn))?;
    }
    for id in &singles {
        refresh_order(transaction, thread_id, "AND message_id = ?", Some(id))?;
    }
    Ok(())
}

fn record_usage_message(
    transaction: &Transaction,
    agent_id: &str,
    message: &Value,
    provider: &str,
    model: &str,
) -> Result<(), String> {
    let author = text_field(message, "author").unwrap_or_default();
    if author != "user" && author != "assistant" {
        return Ok(());
    }
    let status = text_field(message, "status").unwrap_or_default();
    let item_type = text_field(message, "itemType");
    if author == "assistant"
        && (status != "completed"
            && item_type
                .as_deref()
                .is_some_and(|kind| kind != "agentMessage" && kind != "final_answer"))
    {
        return Ok(());
    }
    let message_id = text_field(message, "id").unwrap_or_default();
    let turn_id = text_field(message, "turnId").unwrap_or_default();
    let created_at = text_field(message, "createdAt").unwrap_or_default();
    transaction
        .execute(
            "INSERT OR IGNORE INTO agent_usage_activity SELECT ?, ?, '', ?, ?, ?, ?, ? WHERE ? >= (SELECT applied_at FROM schema_migrations WHERE version = 15)",
            params![
                agent_id,
                format!("message:{message_id}"),
                turn_id,
                provider,
                model,
                author,
                created_at,
                created_at
            ],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn is_turn_end_event(event_type: &str) -> bool {
    matches!(
        event_type,
        "turn.completed" | "turn.reconciled-after-restart" | "turn.interrupted-by-restart"
    )
}

fn activity_turn_id(
    event_type: &str,
    detail: Option<&Value>,
    active_turn_id: Option<&str>,
) -> Option<String> {
    if is_turn_end_event(event_type)
        && let Some(turn_id) = detail
            .and_then(|value| value.get("turnId"))
            .and_then(Value::as_str)
    {
        return Some(turn_id.to_string());
    }
    active_turn_id.map(str::to_string)
}

fn merge_live_message(existing: &Value, updated: &Value) -> Value {
    let mut out = existing.clone();
    if let (Some(out_obj), Some(upd_obj)) = (out.as_object_mut(), updated.as_object()) {
        for (key, value) in upd_obj {
            out_obj.insert(key.clone(), value.clone());
        }
        if let Some(id) = existing.get("id").cloned() {
            out_obj.insert("id".to_string(), id);
        }
        if let Some(author) = existing.get("author").cloned() {
            out_obj.insert("author".to_string(), author);
        }
        let created_at = if updated.get("delivery").is_some_and(|v| !v.is_null()) {
            updated.get("createdAt").cloned()
        } else {
            existing.get("createdAt").cloned()
        };
        match created_at {
            Some(value) => {
                out_obj.insert("createdAt".to_string(), value);
            }
            None => {
                out_obj.remove("createdAt");
            }
        }
        let turn_id = updated
            .get("turnId")
            .cloned()
            .or_else(|| existing.get("turnId").cloned());
        match turn_id {
            Some(value) => {
                out_obj.insert("turnId".to_string(), value);
            }
            None => {
                out_obj.remove("turnId");
            }
        }
    }
    out
}

fn valid_message(value: &Value) -> bool {
    let Some(id) = value.get("id").and_then(Value::as_str) else {
        return false;
    };
    let Some(author) = value.get("author").and_then(Value::as_str) else {
        return false;
    };
    let Some(status) = value.get("status").and_then(Value::as_str) else {
        return false;
    };
    let Some(created_at) = value.get("createdAt").and_then(Value::as_str) else {
        return false;
    };
    !id.is_empty()
        && value.get("text").is_some_and(Value::is_string)
        && created_at.chars().count() <= 160
        && matches!(author, "user" | "assistant" | "agent" | "system")
        && matches!(status, "streaming" | "completed" | "failed" | "interrupted")
}

fn keep_new_messages_after_stored(
    transaction: &Transaction,
    thread_id: &str,
    messages: &mut [Value],
) -> Result<(), String> {
    let newest: Option<String> = transaction
        .query_row(
            "SELECT MAX(created_at) AS created_at FROM projection_thread_messages
             WHERE thread_id = ? AND group_start >= (
               SELECT group_start FROM projection_thread_messages
               WHERE thread_id = ? AND group_start IS NOT NULL ORDER BY group_start DESC LIMIT 1
             )",
            params![thread_id, thread_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?
        .flatten();
    let Some(newest_text) = newest else {
        return Ok(());
    };
    let floor = parse_iso_millis(&newest_text).ok_or("Unsupported message timestamp.")?;
    if floor <= now_millis() {
        return Ok(());
    }
    let mut unstored: Vec<(usize, i64)> = Vec::new();
    for (index, message) in messages.iter_mut().enumerate() {
        let Some(message_id) = text_field(message, "id") else {
            continue;
        };
        let stored: Option<String> = transaction
            .query_row(
                "SELECT created_at FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?",
                params![thread_id, message_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error_parts(&error).0)?;
        match stored {
            Some(stored_at) => {
                let current = text_field(message, "createdAt").unwrap_or_default();
                let saved = parse_iso_millis(&stored_at).ok_or("Unsupported message timestamp.")?;
                let incoming =
                    parse_iso_millis(&current).ok_or("Unsupported message timestamp.")?;
                if saved > incoming
                    && let Some(object) = message.as_object_mut()
                {
                    object.insert("createdAt".to_string(), Value::String(stored_at));
                }
            }
            None => {
                if let Some(created) = text_field(message, "createdAt") {
                    let millis =
                        parse_iso_millis(&created).ok_or("Unsupported message timestamp.")?;
                    unstored.push((index, millis));
                }
            }
        }
    }
    unstored.sort_by_key(|entry| entry.1);
    let mut floor = floor;
    for (index, millis) in unstored {
        if millis > floor {
            floor = millis;
            continue;
        }
        floor += 1;
        if let Some(message) = messages.get_mut(index)
            && let Some(object) = message.as_object_mut()
        {
            object.insert(
                "createdAt".to_string(),
                Value::String(iso_from_millis(floor)),
            );
        }
    }
    Ok(())
}

fn previous_shown_message_id(
    transaction: &Connection,
    thread_id: &str,
    message_id: &str,
) -> Result<Option<String>, String> {
    let sql = format!(
        "{ORDERED_THREAD_MESSAGES}
         SELECT message_id FROM ordered
         WHERE ({ORDER_KEY_COLUMNS}) < (SELECT {ORDER_KEY_COLUMNS} FROM ordered WHERE message_id = ?)
         ORDER BY {ORDER_KEY_DESC} LIMIT 1"
    );
    transaction
        .query_row(&sql, params![thread_id, message_id], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .map_err(|error| error_parts(&error).0)
}

fn is_deleted_message_value(value: &Value, message_id: &str) -> bool {
    value.get("id").and_then(Value::as_str) == Some(message_id)
}

fn scrubbed_payload(payload: &Value, message_id: &str) -> Option<Value> {
    scrubbed_payload_with(payload, &|value| {
        is_deleted_message_value(value, message_id)
    })
}

fn scrubbed_payload_with(payload: &Value, is_deleted: &dyn Fn(&Value) -> bool) -> Option<Value> {
    let mut next = payload.as_object().cloned()?;
    let mut changed = false;
    if let Some(snapshot) = payload.get("snapshot")
        && let Some(messages) = snapshot.get("messages").and_then(Value::as_array)
        && messages.iter().any(is_deleted)
    {
        let filtered: Vec<Value> = messages
            .iter()
            .filter(|v| !is_deleted(v))
            .cloned()
            .collect();
        if let Some(snapshot_obj) = next.get_mut("snapshot").and_then(Value::as_object_mut) {
            snapshot_obj.insert("messages".to_string(), Value::Array(filtered));
        }
        changed = true;
    }
    if let Some(messages) = payload.get("changedMessages").and_then(Value::as_array)
        && messages.iter().any(is_deleted)
    {
        let filtered: Vec<Value> = messages
            .iter()
            .filter(|v| !is_deleted(v))
            .cloned()
            .collect();
        next.insert("changedMessages".to_string(), Value::Array(filtered));
        changed = true;
    }
    for key in ["appendedMessage", "streamedMessage", "importedMessage"] {
        let deleted = payload.get(key).is_some_and(is_deleted);
        if !deleted {
            continue;
        }
        next.shift_remove(key);
        if !next.get("changedMessages").is_some_and(Value::is_array) {
            next.insert("changedMessages".to_string(), Value::Array(vec![]));
        }
        changed = true;
    }
    if changed {
        Some(Value::Object(next))
    } else {
        None
    }
}

pub fn record_deleted_thread_message(
    transaction: &Connection,
    thread_id: &str,
    message_id: &str,
    deleted_at: &str,
) -> Result<(), String> {
    transaction
        .execute(
            "INSERT OR IGNORE INTO projection_deleted_thread_messages (thread_id, message_id, deleted_at) VALUES (?, ?, ?)",
            params![thread_id, message_id, deleted_at],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM projection_pinned_thread_messages WHERE thread_id = ? AND message_id = ?",
            params![thread_id, message_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    let previous = previous_shown_message_id(transaction, thread_id, message_id)?;
    let previous_value = previous.map_or(Value::Null, Value::String);
    transaction
        .execute(
            "UPDATE projection_thread_reads SET through_message_id = ? WHERE thread_id = ? AND through_message_id = ?",
            params_from_iter([
                sql_value(&previous_value),
                sql_value(&Value::String(thread_id.to_string())),
                sql_value(&Value::String(message_id.to_string())),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "UPDATE projection_thread_read_baselines SET through_message_id = ? WHERE thread_id = ? AND through_message_id = ?",
            params_from_iter([
                sql_value(&previous_value),
                sql_value(&Value::String(thread_id.to_string())),
                sql_value(&Value::String(message_id.to_string())),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    let needle = serde_json::to_string(message_id)
        .map_err(|error| error.to_string())?
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or_default()
        .to_string();
    let mut statement = transaction
        .prepare(
            "SELECT sequence, payload_json FROM orchestration_events WHERE aggregate_type = 'thread' AND aggregate_id = ? AND instr(payload_json, ?) > 0",
        )
        .map_err(|error| error_parts(&error).0)?;
    let rows = statement
        .query_map(params![thread_id, needle], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| error_parts(&error).0)?;
    let mut collected = Vec::new();
    for row in rows {
        collected.push(row.map_err(|error| error_parts(&error).0)?);
    }
    drop(statement);
    for (sequence, payload_json) in collected {
        let payload: Value =
            js_text::stored_json(&payload_json).map_err(|error| error.to_string())?;
        if let Some(scrubbed) = scrubbed_payload(&payload, message_id) {
            transaction
                .execute(
                    "UPDATE orchestration_events SET payload_json = ? WHERE sequence = ?",
                    params![
                        js_json::text(&scrubbed).map_err(|error| error.to_string())?,
                        sequence
                    ],
                )
                .map_err(|error| error_parts(&error).0)?;
        }
    }
    Ok(())
}

fn replaced_update(
    previous: &Value,
    changed_messages: &[Value],
    active_turn_id: Option<&str>,
) -> bool {
    let Some(previous_obj) = previous.as_object() else {
        return false;
    };
    let previous_active = previous_obj.get("activeTurnId").and_then(Value::as_str);
    if previous_active != active_turn_id {
        return false;
    }
    let removed = previous_obj
        .get("removedMessageIds")
        .and_then(Value::as_array);
    if removed.is_none_or(|list| !list.is_empty()) {
        return false;
    }
    let Some(messages) = previous_obj
        .get("changedMessages")
        .and_then(Value::as_array)
    else {
        return false;
    };
    if messages.len() > changed_messages.len() {
        return false;
    }
    messages.iter().enumerate().all(|(index, message)| {
        let Some(next) = changed_messages.get(index) else {
            return false;
        };
        let Some(message_obj) = message.as_object() else {
            return false;
        };
        if message_obj.get("id") != next.get("id") {
            return false;
        }
        if message_obj.get("author") != next.get("author") {
            return false;
        }
        let next_delivery = next.get("delivery").is_some_and(|v| !v.is_null());
        if !next_delivery && message_obj.get("createdAt") != next.get("createdAt") {
            return false;
        }
        if let Some(next_obj) = next.as_object() {
            message_obj.iter().all(|(key, old)| {
                next_obj
                    .get(key)
                    .is_some_and(|new| !new.is_null() || old.is_null())
            })
        } else {
            false
        }
    })
}

fn supersede_previous_update(
    transaction: &Transaction,
    thread_id: &str,
    sequence: i64,
    changed_messages: &[Value],
    active_turn_id: Option<&str>,
) -> Result<(), String> {
    let previous: Option<(i64, String, String)> = transaction
        .query_row(
            "SELECT sequence, command_id, event_type FROM orchestration_events WHERE aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ? ORDER BY sequence DESC LIMIT 1",
            params![thread_id, sequence],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some((previous_sequence, command_id, event_type)) = previous else {
        return Ok(());
    };
    if event_type != CONVERSATION_UPDATED {
        return Ok(());
    }
    let prefix = "conversation:conversation.snapshot-updated:";
    let Some(rest) = command_id.strip_prefix(prefix) else {
        return Ok(());
    };
    let uuid_shape = rest.len() == 36
        && rest.chars().enumerate().all(|(index, ch)| {
            matches!(index, 8 | 13 | 18 | 23) && ch == '-' || ch.is_ascii_hexdigit()
        });
    if !uuid_shape {
        return Ok(());
    }
    let payload: Option<String> = transaction
        .query_row(
            "SELECT payload_json FROM orchestration_events WHERE sequence = ?",
            [previous_sequence],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some(payload_text) = payload else {
        return Ok(());
    };
    let payload_value: Value =
        serde_json::from_str(&payload_text).map_err(|error| error.to_string())?;
    if !replaced_update(&payload_value, changed_messages, active_turn_id) {
        return Ok(());
    }
    transaction
        .execute(
            "DELETE FROM projection_thread_activities WHERE activity_id = ?",
            [format!("{CONVERSATION_UPDATED}:{previous_sequence}")],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM orchestration_events WHERE sequence = ?",
            [previous_sequence],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM orchestration_command_receipts WHERE command_id = ?",
            [&command_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn ensure_thread_projection(
    transaction: &Transaction,
    agent: &Value,
    sequence: i64,
    now: &str,
) -> Result<(), String> {
    let Some(thread_id) = text_field(agent, "threadId") else {
        return Ok(());
    };
    let updated_at = text_field(agent, "updatedAt").unwrap_or_else(|| now.to_string());
    let name = text_field(agent, "name").unwrap_or_default();
    let agent_id = text_field(agent, "id").unwrap_or_default();
    transaction
        .execute(
            "INSERT INTO projection_threads (thread_id, agent_id, title, active_turn_id, created_at, updated_at, last_event_sequence) VALUES (?, ?, ?, NULL, ?, ?, ?) ON CONFLICT(thread_id) DO UPDATE SET agent_id = excluded.agent_id, title = excluded.title, updated_at = excluded.updated_at, last_event_sequence = MAX(projection_threads.last_event_sequence, excluded.last_event_sequence)",
            params![thread_id, agent_id, name, updated_at, updated_at, sequence],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn append_message(connection: &mut Connection, input: &AppendInput) -> Result<i64, String> {
    if let Some(revision) = receipt_revision(connection, &input.command_id)? {
        return Ok(revision);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let message_id = text_field(&input.message, "id").unwrap_or_default();
    let deleted: bool = transaction
        .query_row(
            "SELECT 1 FROM projection_deleted_thread_messages WHERE thread_id = ? AND message_id = ?",
            params![input.thread_id, message_id],
            |_| Ok(()),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?
        .is_some();
    if deleted {
        let revision: i64 = transaction
            .query_row(
                "SELECT last_event_sequence FROM projection_threads WHERE thread_id = ?",
                [&input.thread_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| error_parts(&error).0)?
            .unwrap_or(0);
        drop(transaction);
        return Ok(revision);
    }
    let mut messages = vec![input.message.clone()];
    keep_new_messages_after_stored(&transaction, &input.thread_id, &mut messages)?;
    let message = messages.into_iter().next().unwrap_or(Value::Null);
    let agent_json: Option<String> = transaction
        .query_row(
            "SELECT agent_json FROM projection_agents WHERE agent_id = ?",
            [&input.agent_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some(agent_text) = agent_json else {
        return Err(format!(
            "Unknown agent thread for conversation append: {}",
            input.agent_id
        ));
    };
    let agent: Value = serde_json::from_str(&agent_text).map_err(|error| error.to_string())?;
    if text_field(&agent, "threadId").as_deref() != Some(input.thread_id.as_str()) {
        return Err(format!(
            "Unknown agent thread for conversation append: {}",
            input.agent_id
        ));
    }
    let detail = input
        .detail
        .clone()
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::Object(Map::new()));
    let mut payload = Map::new();
    payload.insert("detail".to_string(), detail.clone());
    payload.insert("appendedMessage".to_string(), message.clone());
    payload.insert(
        "activeTurnId".to_string(),
        input
            .active_turn_id
            .clone()
            .map_or(Value::Null, Value::String),
    );
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    let occurred_at = text_field(&message, "createdAt").unwrap_or_default();
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'thread', ?, ?, ?, ?)",
            params![uuid_v4(), input.command_id, input.thread_id, input.event_type, occurred_at, payload_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();
    ensure_thread_projection(&transaction, &agent, sequence, &input.now)?;
    let ordinal: i64 = transaction
        .query_row(
            "SELECT COALESCE(MAX(ordinal), -1) + 1 AS ordinal FROM projection_thread_messages WHERE thread_id = ?",
            [&input.thread_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?
        .unwrap_or(0);
    transaction
        .execute(
            "INSERT INTO projection_thread_messages (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params_from_iter([
                sql_value(&Value::String(input.thread_id.clone())),
                sql_value(&Value::String(message_id.clone())),
                sql_value(&text_field(&message, "turnId").map_or(Value::Null, Value::String)),
                sql_value(&Value::String(text_field(&message, "author").unwrap_or_default())),
                sql_value(&Value::String(text_field(&message, "status").unwrap_or_default())),
                sql_value(&text_field(&message, "itemType").map_or(Value::Null, Value::String)),
                sql_value(&Value::String(text_field(&message, "createdAt").unwrap_or_default())),
                sql_value(&Value::from(ordinal)),
                sql_value(&Value::String(
                    serde_json::to_string(&message).map_err(|error| error.to_string())?,
                )),
                sql_value(&Value::from(sequence)),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    refresh_changed_order(
        &transaction,
        &input.thread_id,
        &HashMap::new(),
        std::slice::from_ref(&message_id),
    )?;
    let agent_id_value = text_field(&agent, "id").unwrap_or_default();
    let provider = text_field(&agent, "provider").unwrap_or_default();
    let model = text_field(&agent, "model").unwrap_or_default();
    record_usage_message(&transaction, &agent_id_value, &message, &provider, &model)?;
    if let Some(attachments) = message.get("attachments").and_then(Value::as_array) {
        for attachment in attachments {
            let attachment_id = text_field(attachment, "id").unwrap_or_default();
            transaction
                .execute(
                    "INSERT INTO projection_attachments (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence) VALUES (?, 'thread-message', ?, ?, '', ?, ?, ?)",
                    params![
                        format!("{}:{}:{}", input.thread_id, message_id, attachment_id),
                        format!("{}:{}", input.thread_id, message_id),
                        text_field(attachment, "name").unwrap_or_default(),
                        serde_json::to_string(attachment).map_err(|error| error.to_string())?,
                        text_field(&message, "createdAt").unwrap_or_default(),
                        sequence
                    ],
                )
                .map_err(|error| error_parts(&error).0)?;
        }
    }
    transaction
        .execute(
            "UPDATE projection_threads SET active_turn_id = ?, updated_at = ?, last_event_sequence = ? WHERE thread_id = ?",
            params_from_iter([
                sql_value(&input.active_turn_id.clone().map_or(Value::Null, Value::String)),
                sql_value(&Value::String(text_field(&message, "createdAt").unwrap_or_default())),
                sql_value(&Value::from(sequence)),
                sql_value(&Value::String(input.thread_id.clone())),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    let activity_turn_id = text_field(&message, "turnId").or_else(|| input.active_turn_id.clone());
    transaction
        .execute(
            "INSERT INTO projection_thread_activities (activity_id, thread_id, turn_id, activity_type, payload_json, created_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params_from_iter([
                sql_value(&Value::String(uuid_v4())),
                sql_value(&Value::String(input.thread_id.clone())),
                sql_value(&activity_turn_id.map_or(Value::Null, Value::String)),
                sql_value(&Value::String(input.event_type.clone())),
                sql_value(&Value::String(
                    serde_json::to_string(&detail).map_err(|error| error.to_string())?,
                )),
                sql_value(&Value::String(text_field(&message, "createdAt").unwrap_or_default())),
                sql_value(&Value::from(sequence)),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    let result = serde_json::json!({"revision": sequence});
    insert_receipt(
        &transaction,
        &input.command_id,
        &input.now,
        sequence,
        &result,
    )?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(sequence)
}

fn supersede_streamed(
    transaction: &Transaction,
    thread_id: &str,
    message_id: &str,
    event_type: &str,
    retained: i64,
    remembered: Option<i64>,
) -> Result<(), String> {
    let previous: Option<(i64, String)> = transaction
        .query_row(
            "SELECT e.sequence, e.command_id FROM projection_thread_messages m JOIN orchestration_events e ON e.sequence = m.last_event_sequence WHERE m.thread_id = ? AND m.message_id = ? AND e.aggregate_type = 'thread' AND e.aggregate_id = ? AND e.event_type = ? AND e.sequence < ? AND json_extract(e.payload_json, '$.streamedMessage.id') = ?",
            params![thread_id, message_id, thread_id, event_type, retained, message_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let previous = match previous {
        Some(found) => Some(found),
        None => match remembered {
            Some(remembered_sequence) => transaction
                .query_row(
                    "SELECT sequence, command_id FROM orchestration_events WHERE sequence = ? AND aggregate_type = 'thread' AND aggregate_id = ? AND event_type = ? AND sequence < ? AND json_extract(payload_json, '$.streamedMessage.id') = ?",
                    params![remembered_sequence, thread_id, event_type, retained, message_id],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(|error| error_parts(&error).0)?,
            None => None,
        },
    };
    let Some((sequence, command_id)) = previous else {
        return Ok(());
    };
    transaction
        .execute(
            "DELETE FROM orchestration_events WHERE sequence = ?",
            [sequence],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM orchestration_command_receipts WHERE command_id = ?",
            [&command_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

type StoredMessageKey = (i64, Option<String>, String, Option<String>, String);

fn stream_projector(
    transaction: &Transaction,
    input: &StreamInput,
    sequence: i64,
    state: &mut WriterState,
) -> Result<(), String> {
    let message_id = text_field(&input.message, "id").unwrap_or_default();
    let agent_json: Option<String> = transaction
        .query_row(
            "SELECT agent_json FROM projection_agents WHERE agent_id = ?",
            [&input.agent_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some(agent_text) = agent_json else {
        return Err(format!(
            "Unknown agent for conversation: {}",
            input.agent_id
        ));
    };
    let agent: Value = serde_json::from_str(&agent_text).map_err(|error| error.to_string())?;
    ensure_thread_projection(transaction, &agent, sequence, &input.now)?;
    let key = streamed_key(&input.thread_id, &input.event_type, &message_id);
    let remembered = state.get_streamed(&key);
    supersede_streamed(
        transaction,
        &input.thread_id,
        &message_id,
        &input.event_type,
        sequence,
        remembered,
    )?;
    let order_before = read_order_inputs(
        transaction,
        &input.thread_id,
        std::slice::from_ref(&message_id),
    )?;
    let stored: Option<StoredMessageKey> = transaction
        .query_row(
            "SELECT ordinal, turn_id, author, item_type, created_at FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?",
            params![input.thread_id, message_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let has_key = stored
        .as_ref()
        .is_some_and(|(_, turn_id, author, item_type, created_at)| {
            turn_id.as_deref() == text_field(&input.message, "turnId").as_deref()
                && author == &text_field(&input.message, "author").unwrap_or_default()
                && item_type.as_deref() == text_field(&input.message, "itemType").as_deref()
                && created_at == &text_field(&input.message, "createdAt").unwrap_or_default()
        });
    if has_key {
        transaction
            .execute(
                "UPDATE projection_thread_messages SET status = ?, message_json = ?, last_event_sequence = ? WHERE thread_id = ? AND message_id = ?",
                params![
                    text_field(&input.message, "status").unwrap_or_default(),
                    serde_json::to_string(&input.message).map_err(|error| error.to_string())?,
                    sequence,
                    input.thread_id,
                    message_id
                ],
            )
            .map_err(|error| error_parts(&error).0)?;
    } else {
        let ordinal = match &stored {
            Some((stored_ordinal, _, _, _, _)) => *stored_ordinal,
            None => transaction
                .query_row(
                    "SELECT COALESCE(MAX(ordinal), -1) + 1 AS ordinal FROM projection_thread_messages WHERE thread_id = ?",
                    [&input.thread_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(|error| error_parts(&error).0)?
                .unwrap_or(0),
        };
        transaction
            .execute(
                "INSERT INTO projection_thread_messages (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(thread_id, message_id) DO UPDATE SET turn_id = excluded.turn_id, author = excluded.author, status = excluded.status, item_type = excluded.item_type, created_at = excluded.created_at, ordinal = excluded.ordinal, message_json = excluded.message_json, last_event_sequence = excluded.last_event_sequence",
                params_from_iter([
                    sql_value(&Value::String(input.thread_id.clone())),
                    sql_value(&Value::String(message_id.clone())),
                    sql_value(&text_field(&input.message, "turnId").map_or(Value::Null, Value::String)),
                    sql_value(&Value::String(text_field(&input.message, "author").unwrap_or_default())),
                    sql_value(&Value::String(text_field(&input.message, "status").unwrap_or_default())),
                    sql_value(&text_field(&input.message, "itemType").map_or(Value::Null, Value::String)),
                    sql_value(&Value::String(text_field(&input.message, "createdAt").unwrap_or_default())),
                    sql_value(&Value::from(ordinal)),
                    sql_value(&Value::String(
                        serde_json::to_string(&input.message).map_err(|error| error.to_string())?,
                    )),
                    sql_value(&Value::from(sequence)),
                ]),
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    refresh_changed_order(
        transaction,
        &input.thread_id,
        &order_before,
        std::slice::from_ref(&message_id),
    )?;
    let agent_id_value = text_field(&agent, "id").unwrap_or_default();
    record_usage_message(
        transaction,
        &agent_id_value,
        &input.message,
        &text_field(&agent, "provider").unwrap_or_default(),
        &text_field(&agent, "model").unwrap_or_default(),
    )?;
    transaction
        .execute(
            "UPDATE projection_threads SET active_turn_id = ?, updated_at = ?, last_event_sequence = ? WHERE thread_id = ?",
            params_from_iter([
                sql_value(&input.active_turn_id.clone().map_or(Value::Null, Value::String)),
                sql_value(&Value::String(input.now.clone())),
                sql_value(&Value::from(sequence)),
                sql_value(&Value::String(input.thread_id.clone())),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn stream_one(
    transaction: &Transaction,
    input: &StreamInput,
    state: &mut WriterState,
) -> Result<i64, String> {
    let detail = input
        .detail
        .clone()
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::Object(Map::new()));
    let mut payload = Map::new();
    payload.insert("detail".to_string(), detail);
    payload.insert("streamedMessage".to_string(), input.message.clone());
    payload.insert(
        "activeTurnId".to_string(),
        input
            .active_turn_id
            .clone()
            .map_or(Value::Null, Value::String),
    );
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'thread', ?, ?, ?, ?)",
            params![uuid_v4(), input.command_id, input.thread_id, input.event_type, input.now, payload_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();
    stream_projector(transaction, input, sequence, state)?;
    let result = serde_json::json!({"revision": sequence});
    insert_receipt(
        transaction,
        &input.command_id,
        &input.now,
        sequence,
        &result,
    )?;
    let message_id = text_field(&input.message, "id").unwrap_or_default();
    state.set_streamed(
        streamed_key(&input.thread_id, &input.event_type, &message_id),
        sequence,
    );
    Ok(sequence)
}

fn stream_single(
    connection: &mut Connection,
    input: &StreamInput,
    state: &mut WriterState,
) -> Result<i64, String> {
    if let Some(revision) = receipt_revision(connection, &input.command_id)? {
        return Ok(revision);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let sequence = stream_one(&transaction, input, state)?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(sequence)
}

fn stream_batch(
    connection: &mut Connection,
    inputs: &mut [StreamInput],
    state: &mut WriterState,
) -> Result<Vec<Value>, String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let plans = inputs
        .iter_mut()
        .map(|input| current::prepare_stream(&transaction, input))
        .collect::<Result<Vec<_>, _>>()?;
    let mut results = Vec::with_capacity(inputs.len());
    for (input, plan) in inputs.iter().zip(plans) {
        let adjusted_time = match plan {
            current::Stream::Skip(revision) => {
                results.push(serde_json::json!({"revision": revision}));
                continue;
            }
            current::Stream::Write(created_at) => created_at,
        };
        transaction
            .execute("SAVEPOINT openbot_savepoint", [])
            .map_err(|error| error_parts(&error).0)?;
        let streamed = (|| -> Result<i64, String> {
            if let Some(revision) = receipt_revision(&transaction, &input.command_id)? {
                return Ok(revision);
            }
            stream_one(&transaction, input, state)
        })();
        match streamed {
            Ok(revision) => {
                transaction
                    .execute("RELEASE openbot_savepoint", [])
                    .map_err(|error| error_parts(&error).0)?;
                let mut entry = serde_json::json!({"revision": revision});
                if let Some(time) = adjusted_time {
                    entry["createdAt"] = Value::String(time);
                }
                results.push(entry);
            }
            Err(message) => {
                transaction
                    .execute("ROLLBACK TO openbot_savepoint", [])
                    .map_err(|error| error_parts(&error).0)?;
                transaction
                    .execute("RELEASE openbot_savepoint", [])
                    .map_err(|error| error_parts(&error).0)?;
                results.push(serde_json::json!({"error": {"message": message}}));
            }
        }
    }
    if results.iter().any(|row| row.get("error").is_some()) {
        let mut committed = HashSet::new();
        for (input, result) in inputs.iter().zip(&mut results).rev() {
            let Some(id) = input.message["id"].as_str() else {
                continue;
            };
            let key = (input.thread_id.as_str(), id);
            if result.get("error").is_some() {
                result["retry"] = Value::Bool(!committed.contains(&key));
            } else {
                committed.insert(key);
            }
        }
    }
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(results)
}

fn prune_conversation_snapshots(
    transaction: &Transaction,
    thread_id: &str,
    retained_sequence: i64,
) -> Result<(), String> {
    transaction
        .execute(
            "DELETE FROM projection_thread_activities WHERE thread_id = ? AND last_event_sequence IN (SELECT sequence FROM orchestration_events WHERE aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ? AND (json_type(payload_json, '$.snapshot') = 'object' OR json_type(payload_json, '$.streamedMessage') = 'object'))",
            params![thread_id, thread_id, retained_sequence],
        )
        .map_err(|error| error_parts(&error).0)?;
    let mut statement = transaction
        .prepare(
            "SELECT command_id FROM orchestration_events WHERE aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ? AND (json_type(payload_json, '$.snapshot') = 'object' OR json_type(payload_json, '$.streamedMessage') = 'object')",
        )
        .map_err(|error| error_parts(&error).0)?;
    let rows = statement
        .query_map(params![thread_id, retained_sequence], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|error| error_parts(&error).0)?;
    let mut command_ids = Vec::new();
    for row in rows {
        command_ids.push(row.map_err(|error| error_parts(&error).0)?);
    }
    drop(statement);
    transaction
        .execute(
            "DELETE FROM orchestration_events WHERE aggregate_type = 'thread' AND aggregate_id = ? AND sequence < ? AND (json_type(payload_json, '$.snapshot') = 'object' OR json_type(payload_json, '$.streamedMessage') = 'object')",
            params![thread_id, retained_sequence],
        )
        .map_err(|error| error_parts(&error).0)?;
    for command_id in &command_ids {
        transaction
            .execute(
                "DELETE FROM orchestration_command_receipts WHERE command_id = ? AND NOT EXISTS (SELECT 1 FROM orchestration_events WHERE command_id = ?)",
                params![command_id, command_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct SnapshotInput {
    snapshot: Value,
    #[serde(rename = "eventType")]
    event_type: String,
    detail: Value,
    #[serde(default)]
    recovery: Value,
    #[serde(rename = "commandId")]
    command_id: String,
    now: String,
}

fn image_pixel_size(value: Option<&Value>) -> bool {
    let Some(text) = value.and_then(Value::as_str) else {
        return false;
    };
    let trimmed = text.trim();
    let separator = trimmed
        .char_indices()
        .find(|(_, ch)| *ch == '×' || *ch == 'x' || *ch == 'X')
        .map(|(index, _)| index);
    let Some(sep) = separator else {
        return false;
    };
    let width = trimmed[..sep].trim();
    let height = trimmed[sep + trimmed[sep..].chars().next().map_or(0, char::len_utf8)..].trim();
    let valid = |part: &str| {
        !part.is_empty() && part.len() <= 5 && part.chars().all(|ch| ch.is_ascii_digit())
    };
    valid(width) && valid(height)
}

fn merge_image_generation(stored: Option<&Value>, update: Option<&Value>) -> Option<Value> {
    match (stored, update) {
        (None, None) => None,
        (Some(value), None) => Some(value.clone()),
        (None, Some(value)) => Some(value.clone()),
        (Some(stored_value), Some(update_value)) => {
            let keep_size = image_pixel_size(stored_value.get("resolution"))
                && !image_pixel_size(update_value.get("resolution"));
            let mut result = update_value.clone();
            if let Some(result_obj) = result.as_object_mut() {
                let update_has_prompt = update_value
                    .as_object()
                    .is_some_and(|obj| obj.contains_key("prompt"));
                if !update_has_prompt && let Some(prompt) = stored_value.get("prompt").cloned() {
                    result_obj.insert("prompt".to_string(), prompt);
                }
                if keep_size {
                    match stored_value.get("resolution").cloned() {
                        Some(resolution) => {
                            result_obj.insert("resolution".to_string(), resolution);
                        }
                        None => {
                            result_obj.remove("resolution");
                        }
                    }
                    match stored_value.get("aspectRatio").cloned() {
                        Some(aspect) => {
                            result_obj.insert("aspectRatio".to_string(), aspect);
                        }
                        None => {
                            result_obj.remove("aspectRatio");
                        }
                    }
                }
            }
            Some(result)
        }
    }
}

fn merge_values_by_key(
    existing: Option<&Vec<Value>>,
    imported: Option<&Vec<Value>>,
    key_of: &dyn Fn(&Value) -> String,
) -> Option<Vec<Value>> {
    if existing.is_none() && imported.is_none() {
        return None;
    }
    let mut order: Vec<String> = Vec::new();
    let mut by_key: HashMap<String, Value> = HashMap::new();
    for value in existing
        .into_iter()
        .flatten()
        .chain(imported.into_iter().flatten())
    {
        let key = key_of(value);
        if !by_key.contains_key(&key) {
            order.push(key.clone());
        }
        by_key.insert(key, value.clone());
    }
    Some(
        order
            .iter()
            .filter_map(|key| by_key.get(key).cloned())
            .collect(),
    )
}

fn merge_imported_message(existing: &Value, imported: &Value) -> Value {
    let mut out = existing.clone();
    let Some(out_obj) = out.as_object_mut() else {
        return imported.clone();
    };
    if let Some(imported_obj) = imported.as_object() {
        for (key, value) in imported_obj {
            out_obj.insert(key.clone(), value.clone());
        }
    }
    for key in ["id", "author", "createdAt"] {
        match existing.get(key).cloned() {
            Some(value) => {
                out_obj.insert(key.to_string(), value);
            }
            None => {
                out_obj.remove(key);
            }
        }
    }
    let turn_id = existing
        .get("turnId")
        .cloned()
        .filter(|value| !value.is_null())
        .or_else(|| {
            imported
                .get("turnId")
                .cloned()
                .filter(|value| !value.is_null())
        });
    match turn_id {
        Some(value) => {
            out_obj.insert("turnId".to_string(), value);
        }
        None => {
            out_obj.remove("turnId");
        }
    }
    let attachments = merge_values_by_key(
        existing.get("attachments").and_then(Value::as_array),
        imported.get("attachments").and_then(Value::as_array),
        &|value| text_field(value, "id").unwrap_or_default(),
    );
    match attachments {
        Some(values) => {
            out_obj.insert("attachments".to_string(), Value::Array(values));
        }
        None => {
            out_obj.remove("attachments");
        }
    }
    let reactions = merge_values_by_key(
        existing.get("reactions").and_then(Value::as_array),
        imported.get("reactions").and_then(Value::as_array),
        &|value| serde_json::to_string(value).unwrap_or_default(),
    );
    match reactions {
        Some(values) => {
            out_obj.insert("reactions".to_string(), Value::Array(values));
        }
        None => {
            out_obj.remove("reactions");
        }
    }
    let image_generation = merge_image_generation(
        existing.get("imageGeneration"),
        imported.get("imageGeneration"),
    );
    if let Some(value) = &image_generation {
        out_obj.insert("imageGeneration".to_string(), value.clone());
    }
    let existing_attachments_empty = existing
        .get("attachments")
        .and_then(Value::as_array)
        .is_none_or(|list| list.is_empty());
    let imported_attachments_empty = imported
        .get("attachments")
        .and_then(Value::as_array)
        .is_none_or(|list| list.is_empty());
    let kept_unsaved_image = text_field(existing, "itemType").as_deref()
        == Some("image_generation")
        && matches!(
            text_field(existing, "status").as_deref(),
            Some("failed" | "interrupted")
        )
        && existing_attachments_empty
        && imported_attachments_empty;
    if kept_unsaved_image {
        if let Some(status) = existing.get("status").cloned() {
            out_obj.insert("status".to_string(), status);
        }
        let stored_image = existing.get("imageGeneration");
        if let Some(error) = stored_image.and_then(|image| image.get("error")).cloned() {
            let mut image = image_generation
                .clone()
                .or_else(|| stored_image.cloned())
                .unwrap_or(Value::Object(Map::new()));
            if let Some(image_obj) = image.as_object_mut() {
                image_obj.insert("error".to_string(), error);
            }
            out_obj.insert("imageGeneration".to_string(), image);
        }
    }
    Value::Object(out_obj.clone())
}

fn upsert_inner(transaction: &Transaction, input: &UpsertInput) -> Result<i64, String> {
    if let Some(revision) = receipt_revision(transaction, &input.command_id)? {
        return Ok(revision);
    }
    let message_id = text_field(&input.message, "id").unwrap_or_default();
    let deleted: bool = transaction
        .query_row(
            "SELECT 1 FROM projection_deleted_thread_messages WHERE thread_id = ? AND message_id = ?",
            params![input.thread_id, message_id],
            |_| Ok(()),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?
        .is_some();
    if deleted {
        let revision: i64 = transaction
            .query_row(
                "SELECT last_event_sequence FROM projection_threads WHERE thread_id = ?",
                [&input.thread_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| error_parts(&error).0)?
            .unwrap_or(0);
        return Ok(revision);
    }
    let existing_row: Option<(i64, String)> = transaction
        .query_row(
            "SELECT ordinal, message_json FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?",
            params![input.thread_id, message_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let existing_value: Option<Value> = existing_row.as_ref().and_then(|(_, json)| {
        let parsed: Value = serde_json::from_str(json).ok()?;
        if valid_message(&parsed) {
            Some(parsed)
        } else {
            None
        }
    });
    if !input.has_active_turn_id
        && let (Some(existing), Some((_, existing_json))) = (&existing_value, &existing_row)
    {
        let merged = merge_imported_message(existing, &input.message);
        let merged_json = serde_json::to_string(&merged).map_err(|error| error.to_string())?;
        if merged_json == *existing_json {
            let revision: i64 = transaction
                .query_row(
                    "SELECT last_event_sequence FROM projection_threads WHERE thread_id = ?",
                    [&input.thread_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(|error| error_parts(&error).0)?
                .unwrap_or(0);
            return Ok(revision);
        }
    }
    let detail = input
        .detail
        .clone()
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::Object(Map::new()));
    let mut payload = Map::new();
    payload.insert("detail".to_string(), detail.clone());
    payload.insert("importedMessage".to_string(), input.message.clone());
    if input.has_active_turn_id {
        payload.insert(
            "activeTurnId".to_string(),
            input
                .active_turn_id
                .clone()
                .map_or(Value::Null, Value::String),
        );
    }
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    let occurred_at = text_field(&input.message, "createdAt").unwrap_or_default();
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'thread', ?, ?, ?, ?)",
            params![uuid_v4(), input.command_id, input.thread_id, input.event_type, occurred_at, payload_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();
    let agent_json: Option<String> = transaction
        .query_row(
            "SELECT agent_json FROM projection_agents WHERE agent_id = ?",
            [&input.agent_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some(agent_text) = agent_json else {
        return Err(format!(
            "Unknown agent thread for provider history: {}",
            input.agent_id
        ));
    };
    let agent: Value = serde_json::from_str(&agent_text).map_err(|error| error.to_string())?;
    let agent_id_value = text_field(&agent, "id").unwrap_or_default();
    let thread_owner: Option<String> = transaction
        .query_row(
            "SELECT agent_id FROM projection_threads WHERE thread_id = ?",
            [&input.thread_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    match &thread_owner {
        Some(owner) => {
            if owner != &agent_id_value {
                return Err(format!(
                    "Provider history thread belongs to another agent: {}",
                    input.thread_id
                ));
            }
        }
        None => {
            if text_field(&agent, "threadId").as_deref() != Some(input.thread_id.as_str()) {
                return Err(format!(
                    "Unknown provider history thread: {}",
                    input.thread_id
                ));
            }
            ensure_thread_projection(transaction, &agent, sequence, &input.now)?;
        }
    }
    let message = match &existing_value {
        Some(existing) => merge_imported_message(existing, &input.message),
        None => input.message.clone(),
    };
    let order_before = read_order_inputs(
        transaction,
        &input.thread_id,
        std::slice::from_ref(&message_id),
    )?;
    let ordinal = match &existing_row {
        Some((stored_ordinal, _)) => *stored_ordinal,
        None => transaction
            .query_row(
                "SELECT COALESCE(MAX(ordinal), -1) + 1 AS ordinal FROM projection_thread_messages WHERE thread_id = ?",
                [&input.thread_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| error_parts(&error).0)?
            .unwrap_or(0),
    };
    transaction
        .execute(
            "INSERT INTO projection_thread_messages (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(thread_id, message_id) DO UPDATE SET turn_id = excluded.turn_id, author = excluded.author, status = excluded.status, item_type = excluded.item_type, created_at = excluded.created_at, ordinal = excluded.ordinal, message_json = excluded.message_json, last_event_sequence = excluded.last_event_sequence",
            params_from_iter([
                sql_value(&Value::String(input.thread_id.clone())),
                sql_value(&Value::String(message_id.clone())),
                sql_value(&text_field(&message, "turnId").map_or(Value::Null, Value::String)),
                sql_value(&Value::String(text_field(&message, "author").unwrap_or_default())),
                sql_value(&Value::String(text_field(&message, "status").unwrap_or_default())),
                sql_value(&text_field(&message, "itemType").map_or(Value::Null, Value::String)),
                sql_value(&Value::String(text_field(&message, "createdAt").unwrap_or_default())),
                sql_value(&Value::from(ordinal)),
                sql_value(&Value::String(
                    serde_json::to_string(&message).map_err(|error| error.to_string())?,
                )),
                sql_value(&Value::from(sequence)),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    refresh_changed_order(
        transaction,
        &input.thread_id,
        &order_before,
        std::slice::from_ref(&message_id),
    )?;
    record_usage_message(
        transaction,
        &agent_id_value,
        &message,
        &text_field(&agent, "provider").unwrap_or_default(),
        &text_field(&agent, "model").unwrap_or_default(),
    )?;
    if let Some(attachments) = message.get("attachments").and_then(Value::as_array) {
        for attachment in attachments {
            transaction
                .execute(
                    "INSERT OR REPLACE INTO projection_attachments (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence) VALUES (?, 'thread-message', ?, ?, '', ?, ?, ?)",
                    params![
                        format!("{}:{}:{}", input.thread_id, message_id, text_field(attachment, "id").unwrap_or_default()),
                        format!("{}:{}", input.thread_id, message_id),
                        text_field(attachment, "name").unwrap_or_default(),
                        serde_json::to_string(attachment).map_err(|error| error.to_string())?,
                        text_field(&message, "createdAt").unwrap_or_default(),
                        sequence
                    ],
                )
                .map_err(|error| error_parts(&error).0)?;
        }
    }
    if input.has_active_turn_id {
        transaction
            .execute(
                "UPDATE projection_threads SET active_turn_id = ?, updated_at = ?, last_event_sequence = ? WHERE thread_id = ?",
                params_from_iter([
                    sql_value(&input.active_turn_id.clone().map_or(Value::Null, Value::String)),
                    sql_value(&Value::String(input.now.clone())),
                    sql_value(&Value::from(sequence)),
                    sql_value(&Value::String(input.thread_id.clone())),
                ]),
            )
            .map_err(|error| error_parts(&error).0)?;
    } else {
        transaction
            .execute(
                "UPDATE projection_threads SET updated_at = ?, last_event_sequence = ? WHERE thread_id = ?",
                params![input.now, sequence, input.thread_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    let activity_turn_id = text_field(&message, "turnId").or_else(|| input.active_turn_id.clone());
    transaction
        .execute(
            "INSERT INTO projection_thread_activities (activity_id, thread_id, turn_id, activity_type, payload_json, created_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params_from_iter([
                sql_value(&Value::String(uuid_v4())),
                sql_value(&Value::String(input.thread_id.clone())),
                sql_value(&activity_turn_id.map_or(Value::Null, Value::String)),
                sql_value(&Value::String(input.event_type.clone())),
                sql_value(&Value::String(
                    serde_json::to_string(&detail).map_err(|error| error.to_string())?,
                )),
                sql_value(&Value::String(occurred_at)),
                sql_value(&Value::from(sequence)),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    let result = serde_json::json!({"revision": sequence});
    insert_receipt(
        transaction,
        &input.command_id,
        &input.now,
        sequence,
        &result,
    )?;
    Ok(sequence)
}

fn upsert_message(connection: &mut Connection, input: &UpsertInput) -> Result<i64, String> {
    if let Some(revision) = receipt_revision(connection, &input.command_id)? {
        return Ok(revision);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let sequence = upsert_inner(&transaction, input)?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(sequence)
}

#[derive(Deserialize)]
struct ImportInput {
    #[serde(rename = "sessionId")]
    session_id: String,
    #[serde(rename = "turnId")]
    turn_id: String,
    #[serde(rename = "agentId")]
    agent_id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    messages: Vec<Value>,
    #[serde(rename = "throughItemIndex")]
    through_item_index: Option<i64>,
    complete: bool,
    #[serde(default)]
    compact: bool,
    #[serde(default)]
    detail: Option<Value>,
    now: String,
}

fn import_messages(connection: &mut Connection, input: &ImportInput) -> Result<(), String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    for message in &input.messages {
        let upsert = UpsertInput {
            agent_id: input.agent_id.clone(),
            thread_id: input.thread_id.clone(),
            active_turn_id: None,
            has_active_turn_id: false,
            message: message.clone(),
            event_type: "provider-history.message-imported".to_string(),
            detail: input.detail.clone(),
            command_id: format!(
                "conversation:provider-history.message-imported:{}",
                uuid_v4()
            ),
            now: input.now.clone(),
        };
        upsert_inner(&transaction, &upsert)?;
    }
    if let Some(through) = input.through_item_index {
        if through < 0 {
            return Err("Invalid provider history item progress.".to_string());
        }
        transaction
            .execute(
                "UPDATE provider_history_staging SET imported = 1 WHERE session_id = ? AND turn_id = ? AND item_index <= ?",
                params![input.session_id, input.turn_id, through],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    if input.complete {
        transaction
            .execute(
                "UPDATE provider_history_turns SET imported = 1, updated_at = ? WHERE session_id = ? AND turn_id = ?",
                params![input.now, input.session_id, input.turn_id],
            )
            .map_err(|error| error_parts(&error).0)?;
        transaction
            .execute(
                "UPDATE provider_history_staging SET imported = 1 WHERE session_id = ? AND turn_id = ?",
                params![input.session_id, input.turn_id],
            )
            .map_err(|error| error_parts(&error).0)?;
        if input.compact {
            history::compact_turn(&transaction, &input.session_id, &input.turn_id)?;
        }
    }
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn persist_snapshot_inner(transaction: &Transaction, input: &SnapshotInput) -> Result<i64, String> {
    let snapshot = &input.snapshot;
    let thread_id = text_field(snapshot, "threadId").unwrap_or_default();
    let agent_id_input = text_field(snapshot, "agentId").unwrap_or_default();
    let active_turn_id = text_field(snapshot, "activeTurnId");
    let mut payload = Map::new();
    payload.insert("detail".to_string(), input.detail.clone());
    payload.insert("snapshot".to_string(), snapshot.clone());
    payload.insert("recovery".to_string(), input.recovery.clone());
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'thread', ?, ?, ?, ?)",
            params![uuid_v4(), input.command_id, thread_id, input.event_type, input.now, payload_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();
    let agent_json: Option<String> = transaction
        .query_row(
            "SELECT agent_json FROM projection_agents WHERE agent_id = ?",
            [&agent_id_input],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some(agent_text) = agent_json else {
        return Err(format!(
            "Unknown agent for conversation: {}",
            agent_id_input
        ));
    };
    let agent: Value = serde_json::from_str(&agent_text).map_err(|error| error.to_string())?;
    ensure_thread_projection(transaction, &agent, sequence, &input.now)?;
    transaction
        .execute(
            "UPDATE projection_threads SET active_turn_id = ?, updated_at = ?, last_event_sequence = ? WHERE thread_id = ?",
            params_from_iter([
                sql_value(&active_turn_id.clone().map_or(Value::Null, Value::String)),
                sql_value(&Value::String(input.now.clone())),
                sql_value(&Value::from(sequence)),
                sql_value(&Value::String(thread_id.clone())),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    let snapshot_messages: Vec<Value> = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let snapshot_ids: HashSet<String> = snapshot_messages
        .iter()
        .filter_map(|message| text_field(message, "id"))
        .collect();
    let stale_ids: Vec<String> = {
        let mut statement = transaction
            .prepare("SELECT message_id FROM projection_thread_messages WHERE thread_id = ?")
            .map_err(|error| error_parts(&error).0)?;
        let rows = statement
            .query_map([&thread_id], |row| row.get::<_, String>(0))
            .map_err(|error| error_parts(&error).0)?;
        let mut ids = Vec::new();
        for row in rows {
            let id = row.map_err(|error| error_parts(&error).0)?;
            if !snapshot_ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    };
    for stale_id in &stale_ids {
        transaction
            .execute(
                "DELETE FROM projection_attachments WHERE owner_kind = 'thread-message' AND owner_id = ?",
                [format!("{thread_id}:{stale_id}")],
            )
            .map_err(|error| error_parts(&error).0)?;
        transaction
            .execute(
                "DELETE FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?",
                params![thread_id, stale_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    let agent_id_value = text_field(&agent, "id").unwrap_or_default();
    let provider = text_field(&agent, "provider").unwrap_or_default();
    let model = text_field(&agent, "model").unwrap_or_default();
    for (ordinal, message) in snapshot_messages.iter().enumerate() {
        let message_id = text_field(message, "id").unwrap_or_default();
        record_usage_message(transaction, &agent_id_value, message, &provider, &model)?;
        transaction
            .execute(
                "INSERT INTO projection_thread_messages (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(thread_id, message_id) DO UPDATE SET turn_id = excluded.turn_id, author = excluded.author, status = excluded.status, item_type = excluded.item_type, created_at = excluded.created_at, ordinal = excluded.ordinal, message_json = excluded.message_json, last_event_sequence = excluded.last_event_sequence",
                params_from_iter([
                    sql_value(&Value::String(thread_id.clone())),
                    sql_value(&Value::String(message_id.clone())),
                    sql_value(&text_field(message, "turnId").map_or(Value::Null, Value::String)),
                    sql_value(&Value::String(text_field(message, "author").unwrap_or_default())),
                    sql_value(&Value::String(text_field(message, "status").unwrap_or_default())),
                    sql_value(&text_field(message, "itemType").map_or(Value::Null, Value::String)),
                    sql_value(&Value::String(text_field(message, "createdAt").unwrap_or_default())),
                    sql_value(&Value::from(ordinal as i64)),
                    sql_value(&Value::String(
                        serde_json::to_string(message).map_err(|error| error.to_string())?,
                    )),
                    sql_value(&Value::from(sequence)),
                ]),
            )
            .map_err(|error| error_parts(&error).0)?;
        if let Some(attachments) = message.get("attachments").and_then(Value::as_array) {
            for attachment in attachments {
                transaction
                    .execute(
                        "INSERT OR REPLACE INTO projection_attachments (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence) VALUES (?, 'thread-message', ?, ?, '', ?, ?, ?)",
                        params![
                            format!("{thread_id}:{message_id}:{}", text_field(attachment, "id").unwrap_or_default()),
                            format!("{thread_id}:{message_id}"),
                            text_field(attachment, "name").unwrap_or_default(),
                            serde_json::to_string(attachment).map_err(|error| error.to_string())?,
                            text_field(message, "createdAt").unwrap_or_default(),
                            sequence
                        ],
                    )
                    .map_err(|error| error_parts(&error).0)?;
            }
        }
    }
    let activity_turn_id = activity_turn_id(
        &input.event_type,
        Some(&input.detail),
        active_turn_id.as_deref(),
    );
    transaction
        .execute(
            "INSERT INTO projection_thread_activities (activity_id, thread_id, turn_id, activity_type, payload_json, created_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params_from_iter([
                sql_value(&Value::String(uuid_v4())),
                sql_value(&Value::String(thread_id.clone())),
                sql_value(&activity_turn_id.map_or(Value::Null, Value::String)),
                sql_value(&Value::String(input.event_type.clone())),
                sql_value(&Value::String(
                    serde_json::to_string(&input.detail).map_err(|error| error.to_string())?,
                )),
                sql_value(&Value::String(input.now.clone())),
                sql_value(&Value::from(sequence)),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    if let Some(active_turn) = &active_turn_id {
        transaction
            .execute(
                "INSERT INTO projection_turns (turn_id, thread_id, provider_session_id, status, started_at, completed_at, last_event_sequence) VALUES (?, ?, (SELECT id FROM projection_provider_sessions WHERE thread_id = ? AND state = 'active' ORDER BY created_at DESC LIMIT 1), 'running', ?, NULL, ?) ON CONFLICT(turn_id) DO UPDATE SET status = 'running', last_event_sequence = excluded.last_event_sequence WHERE projection_turns.completed_at IS NULL",
                params![active_turn, thread_id, thread_id, input.now, sequence],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    if is_turn_end_event(&input.event_type)
        && let Some(turn_id) = input.detail.get("turnId").and_then(Value::as_str)
    {
        let status = input
            .detail
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                if input.event_type == "turn.interrupted-by-restart" {
                    "interrupted".to_string()
                } else {
                    "completed".to_string()
                }
            });
        transaction
            .execute(
                "UPDATE projection_turns SET status = ?, completed_at = ?, last_event_sequence = ? WHERE thread_id = ? AND turn_id = ?",
                params![status, input.now, sequence, thread_id, turn_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    refresh_order(transaction, &thread_id, "", None)?;
    prune_conversation_snapshots(transaction, &thread_id, sequence)?;
    Ok(sequence)
}

fn persist_snapshot(connection: &mut Connection, input: &SnapshotInput) -> Result<i64, String> {
    if let Some(revision) = receipt_revision(connection, &input.command_id)? {
        return Ok(revision);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let sequence = persist_snapshot_inner(&transaction, input)?;
    let result = serde_json::json!({"revision": sequence});
    insert_receipt(
        &transaction,
        &input.command_id,
        &input.now,
        sequence,
        &result,
    )?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(sequence)
}

fn scrub_all_messages(
    transaction: &Connection,
    table: &str,
    where_clause: &str,
    thread_id: &str,
) -> Result<(), String> {
    let sql = format!(
        "SELECT rowid AS row_key FROM {table} WHERE {where_clause} AND (instr(payload_json, 'Message') > 0 OR instr(payload_json, '\"snapshot\"') > 0)"
    );
    let mut statement = transaction
        .prepare(&sql)
        .map_err(|error| error_parts(&error).0)?;
    let rows = statement
        .query_map([thread_id], |row| row.get::<_, i64>(0))
        .map_err(|error| error_parts(&error).0)?;
    let mut row_keys = Vec::new();
    for row in rows {
        row_keys.push(row.map_err(|error| error_parts(&error).0)?);
    }
    drop(statement);
    for row_key in row_keys {
        let payload_text: Option<String> = transaction
            .query_row(
                &format!("SELECT payload_json FROM {table} WHERE rowid = ?"),
                [row_key],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| error_parts(&error).0)?;
        let Some(payload_text) = payload_text else {
            continue;
        };
        let payload: Value =
            js_text::stored_json(&payload_text).map_err(|error| error.to_string())?;
        if let Some(scrubbed) = scrubbed_payload_with(&payload, &|value| {
            value.get("id").and_then(Value::as_str).is_some()
        }) {
            transaction
                .execute(
                    &format!("UPDATE {table} SET payload_json = ? WHERE rowid = ?"),
                    params![
                        js_json::text(&scrubbed).map_err(|error| error.to_string())?,
                        row_key
                    ],
                )
                .map_err(|error| error_parts(&error).0)?;
        }
    }
    Ok(())
}

pub fn record_deleted_thread_history(
    transaction: &Connection,
    thread_id: &str,
    deleted_at: &str,
) -> Result<(), String> {
    transaction
        .execute(
            "INSERT OR IGNORE INTO projection_deleted_thread_messages (thread_id, message_id, deleted_at) SELECT thread_id, message_id, ? FROM projection_thread_messages WHERE thread_id = ?",
            params![deleted_at, thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM projection_pinned_thread_messages WHERE thread_id = ?",
            [thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "UPDATE projection_thread_reads SET through_message_id = NULL WHERE thread_id = ?",
            [thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "UPDATE projection_thread_read_baselines SET through_message_id = NULL WHERE thread_id = ?",
            [thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    scrub_all_messages(
        transaction,
        "orchestration_events",
        "aggregate_type = 'thread' AND aggregate_id = ?",
        thread_id,
    )?;
    scrub_all_messages(
        transaction,
        "projection_thread_activities",
        "thread_id = ?",
        thread_id,
    )
}

#[derive(Deserialize)]
struct DeleteHistoryInput {
    #[serde(rename = "agentId")]
    agent_id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(rename = "commandId")]
    command_id: String,
    now: String,
}

fn delete_thread_history(
    connection: &mut Connection,
    input: &DeleteHistoryInput,
) -> Result<i64, String> {
    if let Some(revision) = receipt_revision(connection, &input.command_id)? {
        return Ok(revision);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let mut payload = Map::new();
    payload.insert("detail".to_string(), Value::Object(Map::new()));
    payload.insert("changedMessages".to_string(), Value::Array(vec![]));
    payload.insert("removedMessageIds".to_string(), Value::Array(vec![]));
    payload.insert("activeTurnId".to_string(), Value::Null);
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'thread', ?, 'conversation.history-deleted', ?, ?)",
            params![uuid_v4(), input.command_id, input.thread_id, input.now, payload_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();
    let thread_owner: Option<String> = transaction
        .query_row(
            "SELECT agent_id FROM projection_threads WHERE thread_id = ?",
            [&input.thread_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    match &thread_owner {
        Some(owner) if owner == &input.agent_id => {}
        _ => {
            return Err(format!(
                "Unknown agent for conversation changes: {}",
                input.agent_id
            ));
        }
    }
    record_deleted_thread_history(&transaction, &input.thread_id, &input.now)?;
    transaction
        .execute(
            "DELETE FROM projection_attachments WHERE owner_kind = 'thread-message' AND owner_id >= ? AND owner_id < ?",
            params![format!("{}:", input.thread_id), format!("{};", input.thread_id)],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM projection_thread_messages WHERE thread_id = ?",
            [&input.thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM projection_thread_summaries WHERE thread_id = ?",
            [&input.thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    let summary_where = "FROM orchestration_events WHERE aggregate_type = 'thread' AND aggregate_id = ? AND event_type = 'thread.summary-created'";
    let summary_commands: Vec<String> = {
        let mut statement = transaction
            .prepare(&format!("SELECT DISTINCT command_id {summary_where}"))
            .map_err(|error| error_parts(&error).0)?;
        let rows = statement
            .query_map([&input.thread_id], |row| row.get::<_, String>(0))
            .map_err(|error| error_parts(&error).0)?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(|error| error_parts(&error).0)?);
        }
        ids
    };
    transaction
        .execute(
            &format!(
                "DELETE FROM projection_thread_activities WHERE thread_id = ? AND last_event_sequence IN (SELECT sequence {summary_where})"
            ),
            params![input.thread_id, input.thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(&format!("DELETE {summary_where}"), [&input.thread_id])
        .map_err(|error| error_parts(&error).0)?;
    for command_id in &summary_commands {
        transaction
            .execute(
                "DELETE FROM orchestration_command_receipts WHERE command_id = ? AND NOT EXISTS (SELECT 1 FROM orchestration_events WHERE command_id = ?)",
                params![command_id, command_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    transaction
        .execute(
            "UPDATE projection_threads SET updated_at = ?, last_event_sequence = ? WHERE thread_id = ?",
            params![input.now, sequence, input.thread_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    let result = Value::from(sequence);
    insert_receipt(
        &transaction,
        &input.command_id,
        &input.now,
        sequence,
        &result,
    )?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(sequence)
}

fn persist_changes_inner(transaction: &Transaction, input: &ChangesInput) -> Result<i64, String> {
    let mut deleted_ids: HashSet<String> = HashSet::new();
    {
        let mut statement = transaction
            .prepare(
                "SELECT message_id FROM projection_deleted_thread_messages WHERE thread_id = ?",
            )
            .map_err(|error| error_parts(&error).0)?;
        let rows = statement
            .query_map([input.thread_id.as_str()], |row| row.get::<_, String>(0))
            .map_err(|error| error_parts(&error).0)?;
        for row in rows {
            deleted_ids.insert(row.map_err(|error| error_parts(&error).0)?);
        }
    }
    for id in &input.deleted_message_ids {
        deleted_ids.insert(id.clone());
    }
    let mut changed_messages: Vec<Value> = input
        .changed_messages
        .iter()
        .filter(|message| {
            let id = text_field(message, "id").unwrap_or_default();
            !deleted_ids.contains(&id)
        })
        .cloned()
        .collect();
    keep_new_messages_after_stored(transaction, &input.thread_id, &mut changed_messages)?;

    let mut removed_message_ids: Vec<String> = Vec::new();
    for id in input
        .removed_message_ids
        .iter()
        .chain(input.deleted_message_ids.iter())
    {
        if !removed_message_ids.contains(id) {
            removed_message_ids.push(id.clone());
        }
    }

    let detail = input
        .detail
        .clone()
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::Object(Map::new()));
    let mut payload = Map::new();
    payload.insert("detail".to_string(), detail.clone());
    payload.insert(
        "changedMessages".to_string(),
        Value::Array(changed_messages.clone()),
    );
    payload.insert(
        "removedMessageIds".to_string(),
        Value::Array(
            removed_message_ids
                .iter()
                .map(|id| Value::String(id.clone()))
                .collect(),
        ),
    );
    payload.insert(
        "activeTurnId".to_string(),
        input
            .active_turn_id
            .clone()
            .map_or(Value::Null, Value::String),
    );
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'thread', ?, ?, ?, ?)",
            params![
                uuid_v4(),
                input.command_id,
                input.thread_id,
                input.event_type,
                input.now,
                payload_json
            ],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();

    let agent_json: Option<String> = transaction
        .query_row(
            "SELECT agent_json FROM projection_agents WHERE agent_id = ?",
            [&input.agent_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some(agent_text) = agent_json else {
        return Err(format!(
            "Unknown agent for conversation changes: {}",
            input.agent_id
        ));
    };
    let agent: Value = serde_json::from_str(&agent_text).map_err(|error| error.to_string())?;
    let agent_id_value = text_field(&agent, "id").unwrap_or_default();
    let thread_owner: Option<String> = transaction
        .query_row(
            "SELECT agent_id FROM projection_threads WHERE thread_id = ?",
            [&input.thread_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let mismatch = match &thread_owner {
        Some(owner) => owner != &agent_id_value,
        None => text_field(&agent, "threadId").as_deref() != Some(input.thread_id.as_str()),
    };
    if mismatch {
        return Err(format!(
            "Unknown agent for conversation changes: {}",
            input.agent_id
        ));
    }
    if thread_owner.is_none() {
        ensure_thread_projection(transaction, &agent, sequence, &input.now)?;
    }

    let written_message_ids: Vec<String> = changed_messages
        .iter()
        .filter_map(|message| text_field(message, "id"))
        .chain(removed_message_ids.iter().cloned())
        .collect();
    let order_before = read_order_inputs(transaction, &input.thread_id, &written_message_ids)?;
    let provider = text_field(&agent, "provider").unwrap_or_default();
    let model = text_field(&agent, "model").unwrap_or_default();
    let mut append_ordinal: Option<i64> = None;
    for imported in &changed_messages {
        let message_id = text_field(imported, "id").unwrap_or_default();
        let existing_row: Option<(i64, String)> = transaction
            .query_row(
                "SELECT ordinal, message_json FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?",
                params![input.thread_id, message_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(|error| error_parts(&error).0)?;
        let existing_value: Option<Value> = existing_row.as_ref().and_then(|(_, json)| {
            let parsed: Value = serde_json::from_str(json).ok()?;
            if valid_message(&parsed) {
                Some(parsed)
            } else {
                None
            }
        });
        let message = match &existing_value {
            Some(existing) => merge_live_message(existing, imported),
            None => imported.clone(),
        };
        let ordinal = match &existing_row {
            Some((stored_ordinal, _)) => *stored_ordinal,
            None => {
                if append_ordinal.is_none() {
                    let next: i64 = transaction
                        .query_row(
                            "SELECT COALESCE(MAX(ordinal), -1) + 1 AS ordinal FROM projection_thread_messages WHERE thread_id = ?",
                            [&input.thread_id],
                            |row| row.get::<_, i64>(0),
                        )
                        .optional()
                        .map_err(|error| error_parts(&error).0)?
                        .unwrap_or(0);
                    append_ordinal = Some(next);
                }
                let value = append_ordinal.unwrap_or(0);
                append_ordinal = Some(value + 1);
                value
            }
        };
        let merged_id = text_field(&message, "id").unwrap_or_default();
        let turn_id = text_field(&message, "turnId");
        transaction
            .execute(
                "INSERT INTO projection_thread_messages (thread_id, message_id, turn_id, author, status, item_type, created_at, ordinal, message_json, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(thread_id, message_id) DO UPDATE SET turn_id = excluded.turn_id, author = excluded.author, status = excluded.status, item_type = excluded.item_type, created_at = excluded.created_at, ordinal = excluded.ordinal, message_json = excluded.message_json, last_event_sequence = excluded.last_event_sequence",
                params_from_iter([
                    sql_value(&Value::String(input.thread_id.clone())),
                    sql_value(&Value::String(merged_id.clone())),
                    sql_value(&turn_id.map_or(Value::Null, Value::String)),
                    sql_value(&Value::String(text_field(&message, "author").unwrap_or_default())),
                    sql_value(&Value::String(text_field(&message, "status").unwrap_or_default())),
                    sql_value(&text_field(&message, "itemType").map_or(Value::Null, Value::String)),
                    sql_value(&Value::String(text_field(&message, "createdAt").unwrap_or_default())),
                    sql_value(&Value::from(ordinal)),
                    sql_value(&Value::String(
                        serde_json::to_string(&message).map_err(|error| error.to_string())?,
                    )),
                    sql_value(&Value::from(sequence)),
                ]),
            )
            .map_err(|error| error_parts(&error).0)?;
        record_usage_message(transaction, &agent_id_value, &message, &provider, &model)?;
        let owner_id = format!("{}:{}", input.thread_id, merged_id);
        transaction
            .execute(
                "DELETE FROM projection_attachments WHERE owner_kind = 'thread-message' AND owner_id = ?",
                [&owner_id],
            )
            .map_err(|error| error_parts(&error).0)?;
        if let Some(attachments) = message.get("attachments").and_then(Value::as_array) {
            for attachment in attachments {
                let attachment_id = text_field(attachment, "id").unwrap_or_default();
                transaction
                    .execute(
                        "INSERT OR REPLACE INTO projection_attachments (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence) VALUES (?, 'thread-message', ?, ?, '', ?, ?, ?)",
                        params![
                            format!("{owner_id}:{attachment_id}"),
                            owner_id,
                            text_field(attachment, "name").unwrap_or_default(),
                            serde_json::to_string(attachment).map_err(|error| error.to_string())?,
                            text_field(&message, "createdAt").unwrap_or_default(),
                            sequence
                        ],
                    )
                    .map_err(|error| error_parts(&error).0)?;
            }
        }
    }
    for message_id in &input.deleted_message_ids {
        record_deleted_thread_message(transaction, &input.thread_id, message_id, &input.now)?;
    }
    for message_id in &removed_message_ids {
        transaction
            .execute(
                "DELETE FROM projection_attachments WHERE owner_kind = 'thread-message' AND owner_id = ?",
                [format!("{}:{}", input.thread_id, message_id)],
            )
            .map_err(|error| error_parts(&error).0)?;
        transaction
            .execute(
                "DELETE FROM projection_thread_messages WHERE thread_id = ? AND message_id = ?",
                params![input.thread_id, message_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    refresh_changed_order(
        transaction,
        &input.thread_id,
        &order_before,
        &written_message_ids,
    )?;
    transaction
        .execute(
            "UPDATE projection_threads SET active_turn_id = ?, updated_at = ?, last_event_sequence = ? WHERE thread_id = ?",
            params_from_iter([
                sql_value(&input.active_turn_id.clone().map_or(Value::Null, Value::String)),
                sql_value(&Value::String(input.now.clone())),
                sql_value(&Value::from(sequence)),
                sql_value(&Value::String(input.thread_id.clone())),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    if let Some(active_turn_id) = &input.active_turn_id {
        transaction
            .execute(
                "INSERT INTO projection_turns (turn_id, thread_id, provider_session_id, status, started_at, completed_at, last_event_sequence) VALUES (?, ?, (SELECT id FROM projection_provider_sessions WHERE thread_id = ? AND state = 'active' ORDER BY created_at DESC LIMIT 1), 'running', ?, NULL, ?) ON CONFLICT(turn_id) DO UPDATE SET status = 'running', last_event_sequence = excluded.last_event_sequence WHERE projection_turns.completed_at IS NULL",
                params![active_turn_id, input.thread_id, input.thread_id, input.now, sequence],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    if is_turn_end_event(&input.event_type)
        && let Some(turn_id) = detail.get("turnId").and_then(Value::as_str)
    {
        let status = detail
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                if input.event_type == "turn.interrupted-by-restart" {
                    "interrupted".to_string()
                } else {
                    "completed".to_string()
                }
            });
        transaction
                .execute(
                    "UPDATE projection_turns SET status = ?, completed_at = ?, last_event_sequence = ? WHERE thread_id = ? AND turn_id = ?",
                    params![status, input.now, sequence, input.thread_id, turn_id],
                )
                .map_err(|error| error_parts(&error).0)?;
    }
    if input.event_type == "turn.interrupted-by-restart" {
        transaction
            .execute(
                "UPDATE projection_turns SET status = 'interrupted', completed_at = COALESCE(completed_at, ?), last_event_sequence = ? WHERE thread_id = ? AND status = 'running'",
                params![input.now, sequence, input.thread_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    let activity_id = if input.event_type == CONVERSATION_UPDATED {
        format!("{CONVERSATION_UPDATED}:{sequence}")
    } else {
        uuid_v4()
    };
    transaction
        .execute(
            "INSERT INTO projection_thread_activities (activity_id, thread_id, turn_id, activity_type, payload_json, created_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params_from_iter([
                sql_value(&Value::String(activity_id)),
                sql_value(&Value::String(input.thread_id.clone())),
                sql_value(
                    &activity_turn_id(&input.event_type, Some(&detail), input.active_turn_id.as_deref())
                        .map_or(Value::Null, Value::String),
                ),
                sql_value(&Value::String(input.event_type.clone())),
                sql_value(&Value::String(
                    serde_json::to_string(&detail).map_err(|error| error.to_string())?,
                )),
                sql_value(&Value::String(input.now.clone())),
                sql_value(&Value::from(sequence)),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    if input.event_type == CONVERSATION_UPDATED && input.command_id_generated {
        supersede_previous_update(
            transaction,
            &input.thread_id,
            sequence,
            &changed_messages,
            input.active_turn_id.as_deref(),
        )?;
    }
    Ok(sequence)
}

fn persist_changes(connection: &mut Connection, input: &ChangesInput) -> Result<i64, String> {
    if let Some(revision) = receipt_revision(connection, &input.command_id)? {
        return Ok(revision);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let sequence = persist_changes_inner(&transaction, input)?;
    let result = serde_json::json!({"revision": sequence});
    insert_receipt(
        &transaction,
        &input.command_id,
        &input.now,
        sequence,
        &result,
    )?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(sequence)
}

#[derive(Deserialize)]
struct MailboxChangesInput {
    #[serde(rename = "messageIds", default)]
    message_ids: Vec<String>,
    #[serde(rename = "deliveryIds", default)]
    delivery_ids: Vec<String>,
    #[serde(rename = "draftIds", default)]
    draft_ids: Vec<String>,
    #[serde(rename = "generatedAttachmentIds", default)]
    generated_attachment_ids: Vec<String>,
    #[serde(rename = "reactionKeys", default)]
    reaction_keys: Vec<String>,
    #[serde(rename = "idempotencyUpserts", default)]
    idempotency_upserts: Vec<(String, String)>,
    #[serde(rename = "idempotencyDeletes", default)]
    idempotency_deletes: Vec<String>,
    #[serde(rename = "messageLookup", default)]
    message_lookup: Option<Map<String, Value>>,
    #[serde(rename = "deliveryLookup", default)]
    delivery_lookup: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
struct MailboxInput {
    #[serde(rename = "commandId")]
    command_id: String,
    #[serde(rename = "eventType")]
    event_type: String,
    state: Value,
    #[serde(default)]
    changes: Option<MailboxChangesInput>,
    #[serde(default, rename = "fileDeletions")]
    file_deletions: Vec<String>,
    now: String,
}

#[derive(Deserialize)]
struct MailboxComboInput {
    #[serde(rename = "mailboxInput")]
    mailbox_input: MailboxInput,
    #[serde(default, rename = "snapshotInput")]
    snapshot_input: Option<SnapshotInput>,
    #[serde(default, rename = "changesInput")]
    changes_input: Option<ChangesInput>,
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
        None => "undefined".to_string(),
    }
}

fn field_string(value: &Value, key: &str) -> String {
    js_string(value.get(key))
}

fn opt_field_string(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn array_values(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn receipt_exists(connection: &Connection, command_id: &str) -> Result<bool, String> {
    let found: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM orchestration_command_receipts WHERE command_id = ?",
            [command_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    Ok(found.is_some())
}

fn row_key(values: &[String]) -> String {
    serde_json::to_string(&values).unwrap_or_default()
}

fn delete_rows_not_in(
    transaction: &Transaction,
    table: &str,
    columns: &[&str],
    kept: &HashSet<String>,
    where_clause: &str,
) -> Result<(), String> {
    let sql = format!(
        "SELECT {} FROM {} WHERE {}",
        columns.join(", "),
        table,
        where_clause
    );
    let rows: Vec<Vec<String>> = {
        let mut statement = transaction
            .prepare(&sql)
            .map_err(|error| error_parts(&error).0)?;
        let mut query_rows = statement.query([]).map_err(|error| error_parts(&error).0)?;
        let mut collected = Vec::new();
        while let Some(row) = query_rows.next().map_err(|error| error_parts(&error).0)? {
            let mut values = Vec::new();
            for index in 0..columns.len() {
                let value: String = row.get(index).map_err(|error| error_parts(&error).0)?;
                values.push(value);
            }
            collected.push(values);
        }
        collected
    };
    let delete_sql = format!(
        "DELETE FROM {} WHERE {}",
        table,
        columns
            .iter()
            .map(|column| format!("{column} = ?"))
            .collect::<Vec<String>>()
            .join(" AND ")
    );
    for row in rows {
        if kept.contains(&row_key(&row)) {
            continue;
        }
        transaction
            .execute(&delete_sql, params_from_iter(row.iter()))
            .map_err(|error| error_parts(&error).0)?;
    }
    Ok(())
}

struct ChangedRows {
    entries: Vec<(String, Value)>,
}

impl ChangedRows {
    fn set(&mut self, key: String, row: Value) {
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|(entry_key, _)| *entry_key == key)
        {
            existing.1 = row;
        } else {
            self.entries.push((key, row));
        }
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(entry_key, _)| entry_key == key)
            .map(|(_, row)| row)
    }

    fn contains(&self, key: &str) -> bool {
        self.entries.iter().any(|(entry_key, _)| entry_key == key)
    }
}

fn changed_rows(
    rows: &[Value],
    keys: &[String],
    key_of: &dyn Fn(&Value) -> String,
    lookup: Option<&Map<String, Value>>,
) -> ChangedRows {
    let mut out = ChangedRows {
        entries: Vec::new(),
    };
    if let Some(map) = lookup {
        for key in keys {
            if let Some(row) = map.get(key) {
                out.set(key.clone(), row.clone());
            }
        }
        return out;
    }
    let key_set: HashSet<&str> = keys.iter().map(String::as_str).collect();
    for row in rows {
        let key = key_of(row);
        if key_set.contains(key.as_str()) {
            out.set(key, row.clone());
        }
    }
    out
}

fn absent_keys<'a>(keys: &'a [String], present: &ChangedRows) -> Vec<&'a String> {
    keys.iter()
        .filter(|key| !present.contains(key.as_str()))
        .collect()
}

fn reaction_key(reaction: &Value) -> [String; 4] {
    let empty_actor = Value::Object(Map::new());
    let actor = reaction.get("actor").unwrap_or(&empty_actor);
    let kind = opt_field_string(actor, "kind").unwrap_or_default();
    let is_agent = kind == "agent";
    [
        field_string(reaction, "agentId"),
        field_string(reaction, "messageId"),
        if is_agent { "agent".to_string() } else { kind },
        if is_agent {
            field_string(actor, "agentId")
        } else {
            String::new()
        },
    ]
}

fn parse_reaction_row_key(key: &str) -> Result<[String; 4], String> {
    let parsed: Value =
        serde_json::from_str(key).map_err(|_| "Invalid mailbox reaction key.".to_string())?;
    let parts = parsed
        .as_array()
        .ok_or_else(|| "Invalid mailbox reaction key.".to_string())?;
    let mut out = [String::new(), String::new(), String::new(), String::new()];
    for (index, slot) in out.iter_mut().enumerate() {
        let Some(text) = parts.get(index).and_then(Value::as_str) else {
            return Err("Invalid mailbox reaction key.".to_string());
        };
        *slot = text.to_string();
    }
    Ok(out)
}

struct AttachmentRow {
    id: String,
    owner_kind: String,
    owner_id: String,
    name: String,
    path: String,
    metadata_json: String,
    created_at: String,
}

fn message_attachment_rows(message: &Value) -> Vec<AttachmentRow> {
    array_values(message, "attachments")
        .iter()
        .map(|attachment| AttachmentRow {
            id: field_string(attachment, "id"),
            owner_kind: "mailbox-message".to_string(),
            owner_id: field_string(message, "id"),
            name: field_string(attachment, "name"),
            path: field_string(attachment, "path"),
            metadata_json: serde_json::to_string(attachment).unwrap_or_default(),
            created_at: field_string(message, "createdAt"),
        })
        .collect()
}

fn draft_attachment_row(draft: &Value) -> AttachmentRow {
    AttachmentRow {
        id: field_string(draft, "id"),
        owner_kind: "draft".to_string(),
        owner_id: field_string(draft, "id"),
        name: field_string(draft, "name"),
        path: field_string(draft, "path"),
        metadata_json: serde_json::to_string(draft).unwrap_or_default(),
        created_at: field_string(draft, "createdAt"),
    }
}

fn generated_attachment_row(attachment: &Value, now: &str) -> AttachmentRow {
    AttachmentRow {
        id: field_string(attachment, "id"),
        owner_kind: "generated".to_string(),
        owner_id: field_string(attachment, "id"),
        name: field_string(attachment, "name"),
        path: field_string(attachment, "path"),
        metadata_json: serde_json::to_string(attachment).unwrap_or_default(),
        created_at: now.to_string(),
    }
}

const MAILBOX_MESSAGE_UPSERT: &str = "
      INSERT INTO projection_mailbox_messages
        (message_id, sender_kind, sender_agent_id, text, reply_to_message_id, created_at, message_json, last_event_sequence)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(message_id) DO UPDATE SET
        sender_kind = excluded.sender_kind,
        sender_agent_id = excluded.sender_agent_id,
        text = excluded.text,
        reply_to_message_id = excluded.reply_to_message_id,
        created_at = excluded.created_at,
        message_json = excluded.message_json,
        last_event_sequence = excluded.last_event_sequence
      WHERE projection_mailbox_messages.message_json IS NOT excluded.message_json
    ";
const MAILBOX_DELIVERY_UPSERT: &str = "
      INSERT INTO projection_deliveries
        (delivery_id, message_id, recipient_agent_id, status, turn_id, error, created_at, delivery_json, last_event_sequence)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(delivery_id) DO UPDATE SET
        message_id = excluded.message_id,
        recipient_agent_id = excluded.recipient_agent_id,
        status = excluded.status,
        turn_id = excluded.turn_id,
        error = excluded.error,
        created_at = excluded.created_at,
        delivery_json = excluded.delivery_json,
        last_event_sequence = excluded.last_event_sequence
      WHERE projection_deliveries.delivery_json IS NOT excluded.delivery_json
    ";
const MAILBOX_REACTION_UPSERT: &str = "
      INSERT INTO projection_reactions
        (agent_id, message_id, actor_kind, actor_agent_id, emoji, updated_at, last_event_sequence)
      VALUES (?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(agent_id, message_id, actor_kind, actor_agent_id) DO UPDATE SET
        emoji = excluded.emoji,
        updated_at = excluded.updated_at,
        last_event_sequence = excluded.last_event_sequence
      WHERE projection_reactions.emoji IS NOT excluded.emoji
        OR projection_reactions.updated_at IS NOT excluded.updated_at
    ";
const MAILBOX_ATTACHMENT_UPSERT: &str = "
      INSERT INTO projection_attachments
        (attachment_id, owner_kind, owner_id, name, path, metadata_json, created_at, last_event_sequence)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(attachment_id) DO UPDATE SET
        owner_kind = excluded.owner_kind,
        owner_id = excluded.owner_id,
        name = excluded.name,
        path = excluded.path,
        metadata_json = excluded.metadata_json,
        created_at = excluded.created_at,
        last_event_sequence = excluded.last_event_sequence
      WHERE projection_attachments.owner_kind IS NOT excluded.owner_kind
        OR projection_attachments.owner_id IS NOT excluded.owner_id
        OR projection_attachments.name IS NOT excluded.name
        OR projection_attachments.path IS NOT excluded.path
        OR projection_attachments.metadata_json IS NOT excluded.metadata_json
    ";
const MAILBOX_QUEUE_UPSERT: &str = "
      INSERT INTO projection_queue_state
        (agent_id, paused, metadata_json, last_event_sequence) VALUES (?, ?, ?, ?)
      ON CONFLICT(agent_id) DO UPDATE SET
        paused = excluded.paused,
        metadata_json = excluded.metadata_json,
        last_event_sequence = excluded.last_event_sequence
      WHERE projection_queue_state.paused IS NOT excluded.paused
        OR projection_queue_state.metadata_json IS NOT excluded.metadata_json
    ";
const MAILBOX_IDEMPOTENCY_UPSERT: &str = "
      INSERT INTO projection_mailbox_idempotency (idempotency_key, message_id)
      VALUES (?, ?)
      ON CONFLICT(idempotency_key) DO UPDATE SET
        message_id = excluded.message_id
      WHERE projection_mailbox_idempotency.message_id IS NOT excluded.message_id
    ";

fn write_mailbox_message(
    transaction: &Transaction,
    message: &Value,
    sequence: i64,
) -> Result<(), String> {
    let empty_sender = Value::Object(Map::new());
    let sender = message.get("sender").unwrap_or(&empty_sender);
    transaction
        .execute(
            MAILBOX_MESSAGE_UPSERT,
            params![
                field_string(message, "id"),
                field_string(sender, "kind"),
                opt_field_string(sender, "agentId"),
                field_string(message, "text"),
                opt_field_string(message, "replyToMessageId"),
                field_string(message, "createdAt"),
                serde_json::to_string(message).map_err(|error| error.to_string())?,
                sequence,
            ],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn write_mailbox_delivery(
    transaction: &Transaction,
    delivery: &Value,
    sequence: i64,
) -> Result<(), String> {
    transaction
        .execute(
            MAILBOX_DELIVERY_UPSERT,
            params![
                field_string(delivery, "id"),
                field_string(delivery, "messageId"),
                field_string(delivery, "recipientAgentId"),
                field_string(delivery, "status"),
                opt_field_string(delivery, "turnId"),
                opt_field_string(delivery, "error"),
                field_string(delivery, "createdAt"),
                serde_json::to_string(delivery).map_err(|error| error.to_string())?,
                sequence,
            ],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn write_mailbox_reaction(
    transaction: &Transaction,
    reaction: &Value,
    sequence: i64,
) -> Result<(), String> {
    let key = reaction_key(reaction);
    transaction
        .execute(
            MAILBOX_REACTION_UPSERT,
            params![
                key[0],
                key[1],
                key[2],
                key[3],
                field_string(reaction, "emoji"),
                field_string(reaction, "updatedAt"),
                sequence,
            ],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn upsert_mailbox_attachment(
    transaction: &Transaction,
    row: &AttachmentRow,
    sequence: i64,
) -> Result<(), String> {
    transaction
        .execute(
            MAILBOX_ATTACHMENT_UPSERT,
            params![
                row.id,
                row.owner_kind,
                row.owner_id,
                row.name,
                row.path,
                row.metadata_json,
                row.created_at,
                sequence,
            ],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn sync_idempotency_table(transaction: &Transaction, state: &Value) -> Result<(), String> {
    let entries: Vec<(String, String)> = state
        .get("idempotency")
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .map(|(key, value)| (key.clone(), js_string(Some(value))))
                .collect()
        })
        .unwrap_or_default();
    let kept: HashSet<String> = entries
        .iter()
        .map(|(key, _)| row_key(std::slice::from_ref(key)))
        .collect();
    delete_rows_not_in(
        transaction,
        "projection_mailbox_idempotency",
        &["idempotency_key"],
        &kept,
        "1",
    )?;
    for (key, message_id) in &entries {
        transaction
            .execute(MAILBOX_IDEMPOTENCY_UPSERT, params![key, message_id])
            .map_err(|error| error_parts(&error).0)?;
    }
    Ok(())
}

fn mailbox_attachment_rows(state: &Value, now: &str) -> Vec<AttachmentRow> {
    let mut rows = Vec::new();
    for message in array_values(state, "messages") {
        rows.extend(message_attachment_rows(&message));
    }
    for draft in array_values(state, "drafts") {
        rows.push(draft_attachment_row(&draft));
    }
    for attachment in array_values(state, "generatedAttachments") {
        rows.push(generated_attachment_row(&attachment, now));
    }
    rows
}

fn mailbox_replace_rows(
    transaction: &Transaction,
    state: &Value,
    sequence: i64,
    now: &str,
) -> Result<(), String> {
    let messages = array_values(state, "messages");
    let deliveries = array_values(state, "deliveries");
    let reactions = array_values(state, "reactions");
    let attachments = mailbox_attachment_rows(state, now);
    let kept_deliveries: HashSet<String> = deliveries
        .iter()
        .map(|delivery| row_key(std::slice::from_ref(&field_string(delivery, "id"))))
        .collect();
    delete_rows_not_in(
        transaction,
        "projection_deliveries",
        &["delivery_id"],
        &kept_deliveries,
        "1",
    )?;
    let kept_messages: HashSet<String> = messages
        .iter()
        .map(|message| row_key(std::slice::from_ref(&field_string(message, "id"))))
        .collect();
    delete_rows_not_in(
        transaction,
        "projection_mailbox_messages",
        &["message_id"],
        &kept_messages,
        "1",
    )?;
    let kept_reactions: HashSet<String> = reactions
        .iter()
        .map(|reaction| row_key(&reaction_key(reaction)))
        .collect();
    delete_rows_not_in(
        transaction,
        "projection_reactions",
        &["agent_id", "message_id", "actor_kind", "actor_agent_id"],
        &kept_reactions,
        "1",
    )?;
    let kept_attachments: HashSet<String> = attachments
        .iter()
        .map(|attachment| row_key(std::slice::from_ref(&attachment.id)))
        .collect();
    delete_rows_not_in(
        transaction,
        "projection_attachments",
        &["attachment_id"],
        &kept_attachments,
        "owner_kind IN ('mailbox-message', 'draft', 'generated')",
    )?;
    for message in &messages {
        write_mailbox_message(transaction, message, sequence)?;
    }
    for delivery in &deliveries {
        write_mailbox_delivery(transaction, delivery, sequence)?;
    }
    for reaction in &reactions {
        write_mailbox_reaction(transaction, reaction, sequence)?;
    }
    for attachment in &attachments {
        upsert_mailbox_attachment(transaction, attachment, sequence)?;
    }
    sync_idempotency_table(transaction, state)
}

fn stored_attachment_ids(
    transaction: &Transaction,
    message_id: &str,
) -> Result<Vec<String>, String> {
    let text: Option<String> = transaction
        .query_row(
            "SELECT message_json FROM projection_mailbox_messages WHERE message_id = ?",
            [message_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    let Some(text) = text else {
        return Ok(Vec::new());
    };
    let parsed: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let mut ids = Vec::new();
    for attachment in array_values(&parsed, "attachments") {
        if let Some(id) = opt_field_string(&attachment, "id") {
            ids.push(id);
        }
    }
    Ok(ids)
}

fn mailbox_apply_rows(
    transaction: &Transaction,
    state: &Value,
    changes: &MailboxChangesInput,
    sequence: i64,
    now: &str,
) -> Result<(), String> {
    let messages = changed_rows(
        &array_values(state, "messages"),
        &changes.message_ids,
        &|message| field_string(message, "id"),
        changes.message_lookup.as_ref(),
    );
    let deliveries = changed_rows(
        &array_values(state, "deliveries"),
        &changes.delivery_ids,
        &|delivery| field_string(delivery, "id"),
        changes.delivery_lookup.as_ref(),
    );
    let reactions = changed_rows(
        &array_values(state, "reactions"),
        &changes.reaction_keys,
        &|reaction| row_key(&reaction_key(reaction)),
        None,
    );
    let drafts = changed_rows(
        &array_values(state, "drafts"),
        &changes.draft_ids,
        &|draft| field_string(draft, "id"),
        None,
    );
    let generated = changed_rows(
        &array_values(state, "generatedAttachments"),
        &changes.generated_attachment_ids,
        &|attachment| field_string(attachment, "id"),
        None,
    );
    for id in absent_keys(&changes.delivery_ids, &deliveries) {
        transaction
            .execute(
                "DELETE FROM projection_deliveries WHERE delivery_id = ?",
                [id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    for id in &changes.message_ids {
        let kept = messages.get(id);
        let kept_ids: HashSet<String> = kept
            .map(|message| {
                array_values(message, "attachments")
                    .iter()
                    .map(|attachment| field_string(attachment, "id"))
                    .collect()
            })
            .unwrap_or_default();
        for attachment_id in stored_attachment_ids(transaction, id)? {
            if !kept_ids.contains(&attachment_id) {
                transaction
                    .execute(
                        "DELETE FROM projection_attachments WHERE attachment_id = ? AND owner_kind = 'mailbox-message' AND owner_id = ?",
                        params![attachment_id, id],
                    )
                    .map_err(|error| error_parts(&error).0)?;
            }
        }
        if kept.is_none() {
            transaction
                .execute(
                    "DELETE FROM projection_mailbox_messages WHERE message_id = ?",
                    [id],
                )
                .map_err(|error| error_parts(&error).0)?;
        }
    }
    for key in absent_keys(&changes.reaction_keys, &reactions) {
        let parsed = parse_reaction_row_key(key)?;
        transaction
            .execute(
                "DELETE FROM projection_reactions WHERE agent_id = ? AND message_id = ? AND actor_kind = ? AND actor_agent_id = ?",
                params![parsed[0], parsed[1], parsed[2], parsed[3]],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    for id in absent_keys(&changes.draft_ids, &drafts) {
        transaction
            .execute(
                "DELETE FROM projection_attachments WHERE attachment_id = ? AND owner_kind = 'draft' AND owner_id = ?",
                params![id, id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    for id in absent_keys(&changes.generated_attachment_ids, &generated) {
        transaction
            .execute(
                "DELETE FROM projection_attachments WHERE attachment_id = ? AND owner_kind = 'generated' AND owner_id = ?",
                params![id, id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    for (_, message) in &messages.entries {
        write_mailbox_message(transaction, message, sequence)?;
    }
    for (_, delivery) in &deliveries.entries {
        write_mailbox_delivery(transaction, delivery, sequence)?;
    }
    for (_, reaction) in &reactions.entries {
        write_mailbox_reaction(transaction, reaction, sequence)?;
    }
    let mut attachments = Vec::new();
    for (_, message) in &messages.entries {
        attachments.extend(message_attachment_rows(message));
    }
    for (_, draft) in &drafts.entries {
        attachments.push(draft_attachment_row(draft));
    }
    for (_, attachment) in &generated.entries {
        attachments.push(generated_attachment_row(attachment, now));
    }
    for attachment in &attachments {
        upsert_mailbox_attachment(transaction, attachment, sequence)?;
    }
    for key in &changes.idempotency_deletes {
        transaction
            .execute(
                "DELETE FROM projection_mailbox_idempotency WHERE idempotency_key = ?",
                [key],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    for (key, message_id) in &changes.idempotency_upserts {
        transaction
            .execute(MAILBOX_IDEMPOTENCY_UPSERT, params![key, message_id])
            .map_err(|error| error_parts(&error).0)?;
    }
    Ok(())
}

fn mailbox_dispatch(
    transaction: &Transaction,
    input: &MailboxInput,
    apply: bool,
) -> Result<(bool, i64), String> {
    if receipt_exists(transaction, &input.command_id)? {
        return Ok((false, 0));
    }
    let mut payload = Map::new();
    payload.insert(
        "messages".to_string(),
        Value::from(array_values(&input.state, "messages").len() as i64),
    );
    payload.insert(
        "deliveries".to_string(),
        Value::from(array_values(&input.state, "deliveries").len() as i64),
    );
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'mailbox', 'mailbox', ?, ?, ?)",
            params![uuid_v4(), input.command_id, input.event_type, input.now, payload_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();
    let older_command_ids: Vec<String> = {
        let mut statement = transaction
            .prepare(
                "DELETE FROM orchestration_events WHERE aggregate_type = 'mailbox' AND aggregate_id = 'mailbox' AND sequence < ? RETURNING command_id",
            )
            .map_err(|error| error_parts(&error).0)?;
        let rows = statement
            .query_map([sequence], |row| row.get::<_, String>(0))
            .map_err(|error| error_parts(&error).0)?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(|error| error_parts(&error).0)?);
        }
        ids
    };
    for command_id in &older_command_ids {
        transaction
            .execute(
                "DELETE FROM orchestration_command_receipts WHERE command_id = ? AND NOT EXISTS (SELECT 1 FROM orchestration_events WHERE command_id = ?)",
                params![command_id, command_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    if apply {
        let changes = input
            .changes
            .as_ref()
            .ok_or_else(|| "Missing mailbox changes.".to_string())?;
        mailbox_apply_rows(transaction, &input.state, changes, sequence, &input.now)?;
    } else {
        mailbox_replace_rows(transaction, &input.state, sequence, &input.now)?;
    }
    let paused_agent_ids: Vec<String> = array_values(&input.state, "pausedAgentIds")
        .iter()
        .map(|value| js_string(Some(value)))
        .collect();
    let mut queue_keys = vec!["__mailbox__".to_string()];
    queue_keys.extend(paused_agent_ids.iter().cloned());
    transaction
        .execute(
            "DELETE FROM projection_queue_state WHERE agent_id NOT IN (SELECT value FROM json_each(?))",
            [serde_json::to_string(&queue_keys).map_err(|error| error.to_string())?],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            MAILBOX_QUEUE_UPSERT,
            params!["__mailbox__", 0, "{}", sequence],
        )
        .map_err(|error| error_parts(&error).0)?;
    for agent_id in &paused_agent_ids {
        transaction
            .execute(MAILBOX_QUEUE_UPSERT, params![agent_id, 1, "{}", sequence])
            .map_err(|error| error_parts(&error).0)?;
    }
    for path in &input.file_deletions {
        transaction
            .execute(
                "INSERT OR IGNORE INTO file_deletion_outbox (id, path, reason, created_at, attempts, last_error) VALUES (?, ?, ?, ?, 0, NULL)",
                params![uuid_v4(), path, input.event_type, input.now],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    let keeps_event: Option<i64> = transaction
        .query_row(
            "SELECT 1 FROM orchestration_events WHERE command_id = ? LIMIT 1",
            [&input.command_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    if keeps_event.is_some() {
        insert_receipt(
            transaction,
            &input.command_id,
            &input.now,
            sequence,
            &Value::Null,
        )?;
    }
    Ok((true, sequence))
}

fn agent_thread_id(agent: &Value) -> Option<String> {
    text_field(agent, "threadId").filter(|value| !value.is_empty())
}

fn agent_stamp(agent: &Value, now: &str) -> String {
    text_field(agent, "updatedAt").unwrap_or_else(|| now.to_string())
}

fn claim_thread_projection(
    transaction: &Transaction,
    agent: &Value,
    sequence: i64,
    now: &str,
) -> Result<(), String> {
    let Some(thread_id) = agent_thread_id(agent) else {
        return Ok(());
    };
    let stamp = agent_stamp(agent, now);
    transaction
        .execute(
            "INSERT INTO projection_threads (thread_id, agent_id, title, active_turn_id, created_at, updated_at, last_event_sequence) VALUES (?, ?, ?, NULL, ?, ?, ?) ON CONFLICT(thread_id) DO UPDATE SET agent_id = excluded.agent_id, title = excluded.title, updated_at = excluded.updated_at, last_event_sequence = MAX(projection_threads.last_event_sequence, excluded.last_event_sequence) WHERE projection_threads.agent_id IS NOT excluded.agent_id OR projection_threads.title IS NOT excluded.title",
            params![thread_id, text_field(agent, "id"), text_field(agent, "name"), stamp, stamp, sequence],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn insert_agent_row(
    transaction: &Transaction,
    agent: &Value,
    index: i64,
    json: &str,
    sequence: i64,
) -> Result<(), String> {
    transaction
        .execute(
            "INSERT INTO projection_agents (agent_id, thread_id, model, updated_at, sort_order, agent_json, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                text_field(agent, "id"),
                text_field(agent, "threadId"),
                text_field(agent, "model"),
                text_field(agent, "updatedAt"),
                index,
                json,
                sequence
            ],
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn write_changed_agents(
    transaction: &Transaction,
    agents: &[Value],
    sequence: i64,
    now: &str,
) -> Result<(), String> {
    let stored: HashMap<String, (i64, String)> = {
        let mut statement = transaction
            .prepare("SELECT agent_id, sort_order, agent_json FROM projection_agents")
            .map_err(|error| error_parts(&error).0)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| error_parts(&error).0)?;
        let mut map = HashMap::new();
        for row in rows {
            let (agent_id, sort_order, json) = row.map_err(|error| error_parts(&error).0)?;
            map.insert(agent_id, (sort_order, json));
        }
        map
    };
    let kept: HashSet<Option<String>> =
        agents.iter().map(|agent| text_field(agent, "id")).collect();
    for agent_id in stored.keys() {
        if !kept.contains(&Some(agent_id.clone())) {
            transaction
                .execute(
                    "DELETE FROM projection_agents WHERE agent_id = ?",
                    [agent_id],
                )
                .map_err(|error| error_parts(&error).0)?;
        }
    }
    for (index, agent) in agents.iter().enumerate() {
        let json = serde_json::to_string(agent).map_err(|error| error.to_string())?;
        let existing = text_field(agent, "id").and_then(|id| stored.get(&id));
        let changed = match existing {
            Some((sort_order, stored_json)) => *sort_order != index as i64 || stored_json != &json,
            None => true,
        };
        if changed && existing.is_some() {
            transaction
                .execute(
                    "UPDATE projection_agents SET thread_id = ?, model = ?, updated_at = ?, sort_order = ?, agent_json = ?, last_event_sequence = ? WHERE agent_id = ?",
                    params![
                        text_field(agent, "threadId"),
                        text_field(agent, "model"),
                        text_field(agent, "updatedAt"),
                        index as i64,
                        json,
                        sequence,
                        text_field(agent, "id")
                    ],
                )
                .map_err(|error| error_parts(&error).0)?;
        } else if changed {
            insert_agent_row(transaction, agent, index as i64, &json, sequence)?;
        }
        if agent_thread_id(agent).is_some() {
            if changed {
                ensure_thread_projection(transaction, agent, sequence, now)?;
            } else {
                claim_thread_projection(transaction, agent, sequence, now)?;
            }
        }
    }
    Ok(())
}

fn prune_roster_events(transaction: &Transaction, sequence: i64) -> Result<(), String> {
    let retained = "aggregate_type = 'agents' AND aggregate_id = 'agents' AND sequence < ? AND event_type <> 'agent.model-changed'";
    let command_ids: Vec<String> = {
        let sql = format!("SELECT command_id FROM orchestration_events WHERE {retained}");
        let mut statement = transaction
            .prepare(&sql)
            .map_err(|error| error_parts(&error).0)?;
        let rows = statement
            .query_map([sequence], |row| row.get::<_, String>(0))
            .map_err(|error| error_parts(&error).0)?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(|error| error_parts(&error).0)?);
        }
        ids
    };
    if command_ids.is_empty() {
        return Ok(());
    }
    let delete_sql = format!("DELETE FROM orchestration_events WHERE {retained}");
    transaction
        .execute(&delete_sql, [sequence])
        .map_err(|error| error_parts(&error).0)?;
    for command_id in &command_ids {
        transaction
            .execute(
                "DELETE FROM orchestration_command_receipts WHERE command_id = ? AND NOT EXISTS (SELECT 1 FROM orchestration_events WHERE command_id = ?)",
                params![command_id, command_id],
            )
            .map_err(|error| error_parts(&error).0)?;
    }
    Ok(())
}

fn replace_agents(connection: &mut Connection, input: &ReplaceAgentsInput) -> Result<(), String> {
    if receipt_exists(connection, &input.command_id)? {
        return Ok(());
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let mut payload = Map::new();
    payload.insert("agents".to_string(), Value::Array(input.agents.clone()));
    if let Some(model_change) = &input.model_change {
        payload.insert("modelChange".to_string(), model_change.clone());
    }
    let payload_json =
        serde_json::to_string(&Value::Object(payload)).map_err(|error| error.to_string())?;
    transaction
        .execute(
            "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, 'agents', 'agents', ?, ?, ?)",
            params![uuid_v4(), input.command_id, input.event_type, input.now, payload_json],
        )
        .map_err(|error| error_parts(&error).0)?;
    let sequence = transaction.last_insert_rowid();
    let unique: HashSet<Option<String>> = input
        .agents
        .iter()
        .map(|agent| text_field(agent, "id"))
        .collect();
    if unique.len() == input.agents.len() {
        write_changed_agents(&transaction, &input.agents, sequence, &input.now)?;
    } else {
        transaction
            .execute("DELETE FROM projection_agents", [])
            .map_err(|error| error_parts(&error).0)?;
        for (index, agent) in input.agents.iter().enumerate() {
            let json = serde_json::to_string(agent).map_err(|error| error.to_string())?;
            insert_agent_row(&transaction, agent, index as i64, &json, sequence)?;
            if agent_thread_id(agent).is_some() {
                ensure_thread_projection(&transaction, agent, sequence, &input.now)?;
            }
        }
    }
    prune_roster_events(&transaction, sequence)?;
    let keeps_event: Option<i64> = transaction
        .query_row(
            "SELECT 1 FROM orchestration_events WHERE command_id = ? LIMIT 1",
            [&input.command_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    if keeps_event.is_some() {
        insert_receipt(
            &transaction,
            &input.command_id,
            &input.now,
            sequence,
            &Value::Null,
        )?;
    }
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn replace_mailbox(
    connection: &mut Connection,
    input: &MailboxInput,
) -> Result<(bool, i64), String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let result = mailbox_dispatch(&transaction, input, false)?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(result)
}

fn apply_mailbox(connection: &mut Connection, input: &MailboxInput) -> Result<(bool, i64), String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let result = mailbox_dispatch(&transaction, input, true)?;
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(result)
}

fn persist_with_mailbox(
    connection: &mut Connection,
    input: &MailboxComboInput,
    apply: bool,
) -> Result<i64, String> {
    if let Some(snapshot) = &input.snapshot_input
        && let Some(revision) = receipt_revision(connection, &snapshot.command_id)?
    {
        return Ok(revision);
    }
    if let Some(changes) = &input.changes_input
        && let Some(revision) = receipt_revision(connection, &changes.command_id)?
    {
        return Ok(revision);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let (_, mailbox_sequence) = mailbox_dispatch(&transaction, &input.mailbox_input, apply)?;
    let revision = if let Some(snapshot) = &input.snapshot_input {
        let sequence = persist_snapshot_inner(&transaction, snapshot)?;
        let result = serde_json::json!({"revision": sequence});
        insert_receipt(
            &transaction,
            &snapshot.command_id,
            &snapshot.now,
            sequence,
            &result,
        )?;
        sequence
    } else if let Some(changes) = &input.changes_input {
        let sequence = persist_changes_inner(&transaction, changes)?;
        insert_receipt(
            &transaction,
            &changes.command_id,
            &changes.now,
            sequence,
            &serde_json::json!({"revision": sequence}),
        )?;
        sequence
    } else {
        mailbox_sequence
    };
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(revision)
}

impl From<history::HistoryError> for String {
    fn from(error: history::HistoryError) -> String {
        match error {
            history::HistoryError::Sql(error) => error_parts(&error).0,
            history::HistoryError::Text(message) => message,
        }
    }
}

fn committed(
    connection: &mut Connection,
    work: impl FnOnce(&Transaction) -> Result<Value, history::HistoryError>,
) -> Result<Value, String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let result = work(&transaction)?;
    transaction.commit().map_err(|error| error_parts(&error).0)?;
    Ok(result)
}

fn maintained(result: rusqlite::Result<Value>) -> Result<Value, String> {
    result.map_err(|error| error_parts(&error).0)
}

fn run(
    connection: &mut Connection,
    state: &mut WriterState,
    command: Command,
) -> Result<Value, String> {
    let revision = match command {
        Command::PersistConversationChanges(input) => persist_changes(connection, &input),
        Command::AppendConversationMessage(input) => append_message(connection, &input),
        Command::PersistStreamingMessage(input) => stream_single(connection, &input, state),
        Command::PersistConversation(input) => persist_snapshot(connection, &input),
        Command::UpsertProviderHistoryMessage(input) => upsert_message(connection, &input),
        Command::DeleteThreadHistory(input) => delete_thread_history(connection, &input),
        Command::PersistConversationAndMailbox(input) => {
            persist_with_mailbox(connection, &input, false)
        }
        Command::PersistConversationChangesAndMailbox(input) => {
            persist_with_mailbox(connection, &input, true)
        }
        Command::WriteStreamUpdates(mut inputs) => {
            return stream_batch(connection, &mut inputs, state).map(Value::Array);
        }
        Command::StageHistory(StageInput { staged, now }) => {
            let staged = history::Stage::parse(&staged)?;
            return committed(connection, |tx| history::stage(tx, &staged, None, &now));
        }
        Command::CompactHistory(after) => {
            return committed(connection, |tx| Ok(history::compact_batch(tx, after)?));
        }
        Command::IndexMessages(limit) => {
            return maintained(maintenance::index_batch(connection, limit));
        }
        Command::PruneRetention(cursor) => {
            return maintained(retention::prune_batch(connection, cursor));
        }
        Command::SaveSnapshot(input) => return current::save(connection, input),
        Command::ImportProviderHistoryMessages(input) => {
            return import_messages(connection, &input).map(|()| Value::Null);
        }
        Command::ReplaceMailboxState(input) => {
            return replace_mailbox(connection, &input).map(|(written, _)| Value::Bool(written));
        }
        Command::ApplyMailboxChanges(input) => {
            return apply_mailbox(connection, &input).map(|(written, _)| Value::Bool(written));
        }
        Command::ReplaceAgents(input) => {
            return replace_agents(connection, &input).map(|()| Value::Null);
        }
    };
    revision.map(Value::from)
}

pub fn handle_line(connection: &mut Connection, state: &mut WriterState, line: &str) -> Value {
    let (id, outcome) = match serde_json::from_str::<Request>(line) {
        Ok(request) => (request.id, run(connection, state, request.command)),
        Err(error) => (
            serde_json::from_str::<RequestId>(line).map_or(0, |request| request.id),
            Err(error.to_string()),
        ),
    };
    match outcome {
        Ok(result) => serde_json::json!({"id": id, "result": result}),
        Err(message) => serde_json::json!({"id": id, "error": message}),
    }
}
