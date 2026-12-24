use super::{
    MailboxInput, SnapshotInput, StreamInput, insert_receipt, keep_new_messages_after_stored,
    mailbox_dispatch, persist_snapshot_inner, receipt_revision, text_field,
};
use openbot_sql::error_parts;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

#[derive(Deserialize)]
pub(super) struct Save {
    #[serde(flatten)]
    input: SnapshotInput,
    mailbox: Option<MailboxInput>,
}

fn recovery(
    transaction: &Transaction,
    thread: &str,
    active: Option<&str>,
) -> Result<Value, String> {
    let mut statement = transaction
        .prepare_cached(
            "SELECT turn_id, provider_session_id FROM projection_turns WHERE thread_id = ?",
        )
        .map_err(|error| error_parts(&error).0)?;
    let sessions = statement
        .query_map([thread], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|error| error_parts(&error).0)?;
    let mut by_turn = Map::new();
    for item in sessions {
        let (turn, session) = item.map_err(|error| error_parts(&error).0)?;
        by_turn.insert(turn, json!(session));
    }
    if let Some(turn) = active.filter(|id| !id.is_empty() && !by_turn.contains_key(*id)) {
        let session: Option<String> = transaction.query_row(
            "SELECT id FROM projection_provider_sessions WHERE thread_id = ? AND state = 'active'
             ORDER BY created_at DESC, last_event_sequence DESC LIMIT 1",
            [thread], |row| row.get(0),
        ).optional().map_err(|error| error_parts(&error).0)?;
        by_turn.insert(turn.to_owned(), json!(session));
    }
    Ok(json!({"turnProviderSessionIds":by_turn}))
}

fn filter_snapshot(
    transaction: &Transaction,
    thread: &str,
    snapshot: &mut Value,
) -> Result<Vec<usize>, String> {
    let messages = snapshot
        .get_mut("messages")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| "Missing conversation messages.".to_string())?;
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = transaction
        .prepare_cached(
            "SELECT message_id FROM projection_deleted_thread_messages WHERE thread_id = ?",
        )
        .map_err(|error| error_parts(&error).0)?;
    let deleted = statement
        .query_map([thread], |row| row.get::<_, String>(0))
        .and_then(|rows| rows.collect::<Result<HashSet<_>, _>>())
        .map_err(|error| error_parts(&error).0)?;
    let mut omitted = Vec::new();
    if !deleted.is_empty() {
        let mut index = 0;
        messages.retain(|message| {
            let hidden = message["id"]
                .as_str()
                .is_some_and(|id| deleted.contains(id));
            if hidden {
                omitted.push(index);
            }
            index += 1;
            !hidden
        });
    }
    Ok(omitted)
}

pub(super) fn save(connection: &mut Connection, request: Save) -> Result<Value, String> {
    let Save { mut input, mailbox } = request;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let thread = text_field(&input.snapshot, "threadId").filter(|thread| !thread.is_empty());
    let mut omitted = Vec::new();
    let previous = if let Some(thread) = &thread {
        omitted = filter_snapshot(&transaction, thread, &mut input.snapshot)?;
        receipt_revision(&transaction, &input.command_id)?
    } else {
        None
    };
    let revision = if let Some(revision) = previous {
        revision
    } else {
        if let Some(mailbox) = mailbox {
            mailbox_dispatch(&transaction, &mailbox, false)?;
        }
        if let Some(thread) = thread {
            input.recovery = recovery(
                &transaction,
                &thread,
                input.snapshot["activeTurnId"].as_str(),
            )?;
            let sequence = persist_snapshot_inner(&transaction, &input)?;
            insert_receipt(
                &transaction,
                &input.command_id,
                &input.now,
                sequence,
                &json!({"revision":sequence}),
            )?;
            sequence
        } else {
            input.snapshot["revision"].as_i64().unwrap_or_default()
        }
    };
    transaction
        .commit()
        .map_err(|error| error_parts(&error).0)?;
    Ok(json!({"revision":revision,"omitted":omitted}))
}

pub(super) enum Stream {
    Skip(i64),
    Write(Option<String>),
}

pub(super) fn prepare_stream(
    transaction: &Transaction,
    input: &mut StreamInput,
) -> Result<Stream, String> {
    let Some(revision) = input.snapshot_revision else {
        return Ok(Stream::Write(None));
    };
    if input.thread_id.is_empty() {
        return Ok(Stream::Skip(revision));
    }
    let message_id = input.message["id"].as_str();
    let deleted = message_id.is_none() || transaction.prepare_cached(
        "SELECT 1 FROM projection_deleted_thread_messages WHERE thread_id = ? AND message_id = ?",
    ).and_then(|mut statement|statement.exists(params![input.thread_id,message_id]))
        .map_err(|error|error_parts(&error).0)?;
    if deleted {
        let revision = transaction
            .query_row(
                "SELECT last_event_sequence FROM projection_threads WHERE thread_id = ?",
                [&input.thread_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error_parts(&error).0)?
            .unwrap_or_default();
        return Ok(Stream::Skip(revision));
    }
    let original = text_field(&input.message, "createdAt");
    keep_new_messages_after_stored(
        transaction,
        &input.thread_id,
        std::slice::from_mut(&mut input.message),
    )?;
    let updated = text_field(&input.message, "createdAt");
    Ok(Stream::Write(if original != updated {
        updated
    } else {
        None
    }))
}
