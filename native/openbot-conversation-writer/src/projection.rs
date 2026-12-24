use super::messages::{CONVERSATION_UPDATED, json_text, optional_text, required, stored_message, text, unavailable};
use crate::catalog::{mutation, query};
use crate::clock::{now_iso, uuid};
use crate::failure::Outcome;
use crate::js_json::{columns, parse};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

const INTERRUPTED: &str = "turn.interrupted-by-restart";

#[derive(Clone, Copy)]
pub struct EventFacts<'a> {
    pub event_type: &'a str,
    pub active_turn: Option<&'a str>,
    pub detail: &'a Value,
}

impl EventFacts<'_> {
    fn ends_turn(&self) -> bool {
        matches!(self.event_type, "turn.completed" | "turn.reconciled-after-restart" | INTERRUPTED)
    }

    pub fn activity_turn(&self) -> Option<&str> {
        text(self.detail, "turnId").filter(|_| self.ends_turn()).or(self.active_turn)
    }
}

pub struct StoredRow {
    pub ordinal: i64,
    pub message: Option<Value>,
}

pub struct Projection<'a> {
    pub db: &'a Connection,
    pub thread: &'a str,
    pub sequence: i64,
}

pub fn find_agent(db: &Connection, agent: &str) -> Outcome<Option<Value>> {
    let stored: Option<String> = db
        .prepare_cached(&query("agentRoster.getAgent", &[]))?
        .query_row([agent], |row| row.get("agent_json"))
        .optional()?;
    Ok(stored.map(|json| parse(&json)).transpose()?)
}

pub fn thread_owner(db: &Connection, thread: &str) -> Outcome<Option<String>> {
    let sql = query("conversationWriter.persistConversationChanges", &[]);
    Ok(db.prepare_cached(&sql)?.query_row([thread], |row| row.get("agent_id")).optional()?)
}

pub fn write_agent_thread(db: &Connection, agent: &Value, sequence: i64, upsert: &str) -> Outcome<()> {
    let Some(thread) = optional_text(agent, "threadId")?.filter(|thread| !thread.is_empty()) else {
        return Ok(());
    };
    let updated_at = optional_text(agent, "updatedAt")?.map_or_else(now_iso, str::to_string);
    db.prepare_cached(&mutation(upsert, &[]))?.execute(columns![
        thread,
        required(agent, "id")?,
        required(agent, "name")?,
        updated_at,
        updated_at,
        sequence,
    ])?;
    Ok(())
}

pub fn ensure_agent_thread(db: &Connection, agent: &Value, sequence: i64) -> Outcome<()> {
    write_agent_thread(db, agent, sequence, "agentRoster.upsertThreads")
}

fn is_counted(message: &Value) -> bool {
    match text(message, "author") {
        Some("user") => true,
        Some("assistant") => {
            text(message, "status") == Some("completed")
                && matches!(text(message, "itemType"), None | Some("" | "agentMessage" | "final_answer"))
        }
        _ => false,
    }
}

pub fn attachments_of(message: &Value) -> Outcome<&[Value]> {
    match message.get("attachments") {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(attachments)) if attachments.iter().all(|attachment| !attachment.is_null()) => Ok(attachments),
        Some(_) => Err(unavailable()),
    }
}

impl Projection<'_> {
    pub fn stored_row(&self, message: &str) -> Outcome<Option<StoredRow>> {
        let sql = query("conversationWriter.persistConversationChangesProjectionThreadMessages", &[]);
        let stored: Option<(i64, String)> = self
            .db
            .prepare_cached(&sql)?
            .query_row(columns![self.thread, message], |row| Ok((row.get("ordinal")?, row.get("message_json")?)))
            .optional()?;
        stored.map(|(ordinal, json)| Ok(StoredRow { ordinal, message: stored_message(self.db, &json)? })).transpose()
    }

    pub fn write_message(&self, name: &str, message: &Value, ordinal: i64) -> Outcome<()> {
        self.db.prepare_cached(&mutation(name, &[]))?.execute(columns![
            self.thread,
            required(message, "id")?,
            optional_text(message, "turnId")?,
            required(message, "author")?,
            required(message, "status")?,
            optional_text(message, "itemType")?,
            required(message, "createdAt")?,
            ordinal,
            json_text(message)?,
            self.sequence,
        ])?;
        Ok(())
    }

    pub fn update_message(&self, message: &Value) -> Outcome<()> {
        self.db.prepare_cached(&mutation("conversationWriter.updateThreadMessages", &[]))?.execute(columns![
            required(message, "status")?,
            json_text(message)?,
            self.sequence,
            self.thread,
            required(message, "id")?,
        ])?;
        Ok(())
    }

    pub fn count_message(&self, agent: &Value, message: &Value) -> Outcome<()> {
        if !is_counted(message) {
            return Ok(());
        }
        let created_at = required(message, "createdAt")?;
        let sql = mutation("agentUsage.insertAgentUsageActivityForRecordUsageMessage", &[]);
        self.db.prepare_cached(&sql)?.execute(columns![
            required(agent, "id")?,
            format!("message:{}", required(message, "id")?),
            text(message, "turnId").unwrap_or_default(),
            required(agent, "provider")?,
            required(agent, "model")?,
            required(message, "author")?,
            created_at,
            created_at,
        ])?;
        Ok(())
    }

    fn message_key(&self, message: &str) -> String {
        format!("{}:{message}", self.thread)
    }

    pub fn write_attachments(&self, name: &str, message: &Value) -> Outcome<()> {
        let attachments = attachments_of(message)?;
        if attachments.is_empty() {
            return Ok(());
        }
        let owner = self.message_key(required(message, "id")?);
        let mut statement = self.db.prepare_cached(&mutation(name, &[]))?;
        for attachment in attachments {
            statement.execute(columns![
                format!("{owner}:{}", required(attachment, "id")?),
                owner,
                required(attachment, "name")?,
                json_text(attachment)?,
                required(message, "createdAt")?,
                self.sequence,
            ])?;
        }
        Ok(())
    }

    pub fn delete_attachments(&self, message: &str) -> Outcome<()> {
        let sql = mutation("conversationWriter.deleteAttachments", &[]);
        self.db.prepare_cached(&sql)?.execute(columns![self.message_key(message)])?;
        Ok(())
    }

    pub fn delete_message(&self, message: &str) -> Outcome<()> {
        self.delete_attachments(message)?;
        let sql = mutation("conversationWriter.deleteThreadMessages", &[]);
        self.db.prepare_cached(&sql)?.execute(columns![self.thread, message])?;
        Ok(())
    }

    pub fn update_thread(&self, active_turn: Option<&str>, updated_at: &str) -> Outcome<()> {
        let sql = mutation("conversationWriter.updateThreads", &[]);
        self.db.prepare_cached(&sql)?.execute(columns![active_turn, updated_at, self.sequence, self.thread])?;
        Ok(())
    }

    pub fn touch_thread(&self) -> Outcome<()> {
        let sql = mutation("conversationWriter.updateThreadsForDeleteThreadHistory", &[]);
        self.db.prepare_cached(&sql)?.execute(columns![now_iso(), self.sequence, self.thread])?;
        Ok(())
    }

    pub fn write_turns(&self, facts: &EventFacts) -> Outcome<()> {
        if let Some(turn) = facts.active_turn.filter(|turn| !turn.is_empty()) {
            let sql = mutation("conversationWriter.upsertTurns", &[]);
            self.db.prepare_cached(&sql)?.execute(columns![turn, self.thread, self.thread, now_iso(), self.sequence])?;
        }
        if let Some(turn) = text(facts.detail, "turnId").filter(|_| facts.ends_turn()) {
            let ended = if facts.event_type == INTERRUPTED { "interrupted" } else { "completed" };
            let status = text(facts.detail, "status").unwrap_or(ended);
            let sql = mutation("conversationWriter.updateTurns", &[]);
            self.db.prepare_cached(&sql)?.execute(columns![status, now_iso(), self.sequence, self.thread, turn])?;
        }
        Ok(())
    }

    pub fn interrupt_running_turns(&self, facts: &EventFacts) -> Outcome<()> {
        if facts.event_type == INTERRUPTED {
            let sql = mutation("conversationWriter.updateTurnsForPersistConversationChanges", &[]);
            self.db.prepare_cached(&sql)?.execute(columns![now_iso(), self.sequence, self.thread])?;
        }
        Ok(())
    }

    fn write_activity(&self, id: &str, turn: Option<&str>, facts: &EventFacts, created_at: &str) -> Outcome<()> {
        self.db.prepare_cached(&mutation("conversationWriter.insertThreadActivities", &[]))?.execute(columns![
            id,
            self.thread,
            turn,
            facts.event_type,
            json_text(facts.detail)?,
            created_at,
            self.sequence,
        ])?;
        Ok(())
    }

    pub fn write_snapshot_activity(&self, facts: &EventFacts) -> Outcome<()> {
        self.write_activity(&uuid(), facts.activity_turn(), facts, &now_iso())
    }

    pub fn write_changes_activity(&self, facts: &EventFacts) -> Outcome<()> {
        let id = if facts.event_type == CONVERSATION_UPDATED { update_activity(self.sequence) } else { uuid() };
        self.write_activity(&id, facts.activity_turn(), facts, &now_iso())
    }

    pub fn write_message_activity(&self, message: &Value, facts: &EventFacts, created_at: &str) -> Outcome<()> {
        self.write_activity(&uuid(), text(message, "turnId").or(facts.active_turn), facts, created_at)
    }
}

pub fn update_activity(sequence: i64) -> String {
    format!("{CONVERSATION_UPDATED}:{sequence}")
}
