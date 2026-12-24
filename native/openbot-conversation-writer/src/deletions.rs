use super::messages::{json_text, scrubbed_payload, text};
use super::order::previous_shown_message;
use crate::catalog::{mutation, query};
use crate::failure::Outcome;
use crate::js_json::{columns, parse};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::HashSet;

pub fn deleted_ids(db: &Connection, thread: &str) -> Outcome<HashSet<String>> {
    let sql = query("deletedThreadMessages.deletedThreadMessageIds", &[]);
    Ok(db.prepare_cached(&sql)?.query_map([thread], |row| row.get("message_id"))?.collect::<rusqlite::Result<_>>()?)
}

pub fn is_deleted(db: &Connection, thread: &str, message: &str) -> Outcome<bool> {
    Ok(db.prepare_cached(&query("deletedThreadMessages.isDeletedThreadMessage", &[]))?.exists(columns![thread, message])?)
}

pub fn thread_revision(db: &Connection, thread: &str) -> Outcome<i64> {
    let revision = db
        .prepare_cached(&query("conversationWriter.threadRevision", &[]))?
        .query_row([thread], |row| row.get("last_event_sequence"))
        .optional()?;
    Ok(revision.unwrap_or(0))
}

pub fn record_message(db: &Connection, thread: &str, message: &str, deleted_at: &str) -> Outcome<()> {
    db.prepare_cached(&mutation("deletedThreadMessages.insertDeletedThreadMessages", &[]))?
        .execute(columns![thread, message, deleted_at])?;
    db.prepare_cached(&mutation("pinnedThreadMessages.deletePinnedThreadMessages", &[]))?.execute(columns![thread, message])?;
    let shown = previous_shown_message(db, thread, message)?;
    for name in ["deletedThreadMessages.updateThreadReads", "deletedThreadMessages.updateThreadReadBaselines"] {
        db.prepare_cached(&mutation(name, &[]))?.execute(columns![shown, thread, message])?;
    }
    let quoted = json_text(&message)?.into_string();
    let needle = &quoted[1..quoted.len() - 1];
    let events: Vec<(i64, String)> = db
        .prepare_cached(&query("deletedThreadMessages.scrubDeletedMessageEvents", &[]))?
        .query_map([thread, needle], |row| Ok((row.get("sequence")?, row.get("payload_json")?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut update = db.prepare_cached(&mutation("channelStore.updateOrchestrationEvents", &[]))?;
    for (sequence, payload) in events {
        if let Some(payload) = scrubbed_payload(parse(&payload)?, |value| text(value, "id") == Some(message)) {
            update.execute(columns![json_text(&payload)?, sequence])?;
        }
    }
    Ok(())
}

pub fn record_history(db: &Connection, thread: &str, deleted_at: &str) -> Outcome<()> {
    db.prepare_cached(&mutation(
        "deletedThreadMessages.insertDeletedThreadMessagesForRecordDeletedThreadHistory",
        &[],
    ))?
    .execute([deleted_at, thread])?;
    for name in [
        "pinnedThreadMessages.deletePinnedThreadMessagesForUnpinThreadHistory",
        "deletedThreadMessages.updateThreadReadsForRecordDeletedThreadHistory",
        "deletedThreadMessages.updateThreadReadBaselinesForRecordDeletedThreadHistory",
    ] {
        db.prepare_cached(&mutation(name, &[]))?.execute([thread])?;
    }
    scrub_all_messages(db, "orchestration_events", "aggregate_type = 'thread' AND aggregate_id = ?", thread)?;
    scrub_all_messages(db, "projection_thread_activities", "thread_id = ?", thread)
}

fn scrub_all_messages(db: &Connection, table: &str, owner: &str, thread: &str) -> Outcome<()> {
    let rows: Vec<i64> = db
        .prepare_cached(&query("deletedThreadMessages.scrubAllMessages", &[table, owner]))?
        .query_map([thread], |row| row.get("row_key"))?
        .collect::<rusqlite::Result<_>>()?;
    let mut read = db.prepare_cached(&query("deletedThreadMessages.scrubAllMessagesWHERE", &[table]))?;
    let mut update = db.prepare_cached(&mutation("deletedThreadMessages.updatePayload", &[table]))?;
    for row_key in rows {
        let payload: Option<String> = read.query_row([row_key], |row| row.get("payload_json")).optional()?;
        let Some(payload) = payload else { continue };
        if let Some(payload) = scrubbed_payload(parse(&payload)?, |value: &Value| value["id"].is_string()) {
            update.execute(columns![json_text(&payload)?, row_key])?;
        }
    }
    Ok(())
}
