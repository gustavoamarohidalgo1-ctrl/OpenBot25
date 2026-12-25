use super::Mailbox;
use super::media::attachment_summary;
use super::persist::Write;
use super::records::{
    date_millis, files_of, is_truthy, list, optional_text, sender_agent_id, sender_kind, set_field, text,
};
use super::removal::{ManagedPaths, is_deleted};
use super::rows::{Row, Rows};
use crate::args::{Args, reply};
use crate::clock::{now_iso, uuid};
use crate::failure::{Failure, Outcome};
use indexmap::{IndexMap, IndexSet};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const MAX_ATTACHMENTS: i64 = 10;
const MAX_DRAFTS: i64 = 50;
const KEPT_DRAFT_MILLIS: f64 = 86_400_000.0;

pub fn is_expired_draft(draft: &Value, now: f64) -> bool {
    date_millis(text(draft, "createdAt")).is_some_and(|created| now - created as f64 > KEPT_DRAFT_MILLIS)
}

fn records(rows: &Rows) -> impl Iterator<Item = &Value> {
    rows.message_files().map(|(_, file)| file).chain(rows.generated().iter().map(|file| &**file))
}

fn stored_records(rows: &Rows) -> impl Iterator<Item = &Value> {
    records(rows).filter(|file| !is_deleted(file))
}

fn has_id(file: &Value, id: &str) -> bool {
    text(file, "id") == id
}

fn check_new_drafts(rows: &Rows, count: i64) -> Outcome {
    if count > MAX_ATTACHMENTS {
        return Err(Failure::text_with("error.attachment.tooMany", json!({ "limit": MAX_ATTACHMENTS })));
    }
    if rows.drafts().len() as i64 + count > MAX_DRAFTS {
        return Err(Failure::text_with("error.backend.draftAttachmentLimit", json!({ "limit": MAX_DRAFTS })));
    }
    Ok(Value::Null)
}

fn draft(rows: &Rows, id: &str) -> Value {
    rows.draft(id).map_or(Value::Null, |draft| (**draft).clone())
}

fn expired_draft_ids(rows: &Rows, now: f64) -> Value {
    let is_expired = |draft: &&Row| is_truthy(draft, "preserveOnRestart") && is_expired_draft(draft, now);
    rows.drafts().iter().filter(is_expired).map(|draft| text(draft, "id")).collect()
}

fn is_draft_free(mailbox: &Mailbox, id: &str) -> bool {
    let is_owned = mailbox.rows.draft(id).is_some_and(|draft| is_truthy(draft, "ownerEditId"));
    !is_owned && !mailbox.is_draft_in_use(id)
}

fn locate_attachment(rows: &Rows, id: &str) -> Value {
    if let Some(draft) = rows.draft(id) {
        return json!({ "kind": "draft", "draft": **draft });
    }
    match records(rows).find(|file| has_id(file, id)) {
        Some(file) if !is_deleted(file) => json!({ "kind": "transfer", "attachment": file }),
        _ => Value::Null,
    }
}

fn first_recipients(rows: &Rows) -> HashMap<&str, &str> {
    let mut recipients = HashMap::new();
    for delivery in rows.deliveries() {
        recipients.entry(text(delivery, "messageId")).or_insert_with(|| text(delivery, "recipientAgentId"));
    }
    recipients
}

fn list_stored_files(rows: &Rows) -> Value {
    let recipients = first_recipients(rows);
    let mut files = Vec::new();
    for message in rows.messages() {
        let id = text(message, "id");
        let agent_id = match sender_kind(message) {
            "agent" => sender_agent_id(message),
            _ => recipients.get(id).copied(),
        };
        let created_at = rows.created_millis(message).unwrap_or(0);
        for file in files_of(message).filter(|file| !is_deleted(file)) {
            files.push(json!({
                "attachment": attachment_summary(file),
                "path": text(file, "path"),
                "source": "attachment",
                "messageId": id,
                "agentId": agent_id,
                "createdAt": created_at,
            }));
        }
    }
    for file in rows.generated().iter().filter(|file| !is_deleted(file)) {
        files.push(json!({
            "attachment": attachment_summary(file),
            "path": text(file, "path"),
            "source": "generated",
            "messageId": null,
            "agentId": optional_text(file, "ownerAgentId"),
            "createdAt": null,
        }));
    }
    Value::Array(files)
}

fn paths_of_file<'a>(rows: &'a Rows, id: &str) -> Outcome<IndexSet<&'a str>> {
    let paths: IndexSet<&str> =
        stored_records(rows).filter(|file| has_id(file, id)).map(|file| text(file, "path")).collect();
    if paths.is_empty() {
        return Err(Failure::text("error.backend.fileGone"));
    }
    Ok(paths)
}

fn files_of_delivery(rows: &Rows, id: &str) -> Outcome {
    let message = rows.required_message_of(rows.required_delivery(id)?)?;
    reply(list(message, "attachments").collect::<Vec<_>>())
}

fn text_of_file(mailbox: &Mailbox, id: &str, key: &str) -> Value {
    let staged = mailbox.staged.get(id).map(|file| &**file);
    let file = staged.or_else(|| stored_records(&mailbox.rows).find(|file| has_id(file, id)));
    json!(file.and_then(|file| optional_text(file, key)))
}

fn attachment_paths(mailbox: &Mailbox, ids: &[&str]) -> Outcome {
    let wanted: HashSet<&str> = ids.iter().copied().collect();
    let mut paths: IndexMap<&str, &str> = IndexMap::new();
    for id in ids {
        if let Some(file) = mailbox.staged.get(*id) {
            paths.entry(id).or_insert_with(|| text(file, "path"));
        }
    }
    let drafts = mailbox.rows.drafts().iter().map(|draft| &**draft).filter(|draft| !is_deleted(draft));
    for file in drafts.chain(stored_records(&mailbox.rows)) {
        let id = text(file, "id");
        if wanted.contains(id) {
            paths.entry(id).or_insert_with(|| text(file, "path"));
        }
    }
    reply(paths.into_iter().collect::<Vec<_>>())
}

fn export_rows(rows: &Rows) -> Value {
    let mut files = Vec::new();
    for (index, message) in rows.messages().enumerate() {
        for file in files_of(message).filter(|file| !is_deleted(file)) {
            files.push(json!({ "file": file, "message": { "id": text(message, "id"), "index": index } }));
        }
    }
    for file in rows.generated().iter().filter(|file| !is_deleted(file)) {
        files.push(json!({ "file": **file, "message": null }));
    }
    Value::Array(files)
}

fn add_drafts(mailbox: &mut Mailbox, db: &Connection, drafts: &[Value]) -> Outcome {
    for draft in drafts {
        mailbox.changes.drafts.insert(text(draft, "id").to_string());
        mailbox.rows.add_draft(draft.clone());
    }
    let written = mailbox.persist(db, Write::new("attachments.prepared"));
    if written.is_err() {
        mailbox.rows.take_drafts(&drafts.iter().map(|draft| text(draft, "id")).collect());
    }
    written.map(|()| Value::Null)
}

fn discard_draft(mailbox: &mut Mailbox, db: &Connection, id: &str) -> Outcome {
    let taken = mailbox.rows.take_drafts(&HashSet::from([id]));
    let Some(path) = taken.first().map(|(_, draft)| json!(text(draft, "path"))) else {
        return Ok(Value::Null);
    };
    mailbox.changes.drafts.insert(id.to_string());
    if let Err(failure) = mailbox.persist(db, Write::new("attachment-draft.discarded")) {
        mailbox.rows.undo_take_drafts(taken);
        return Err(failure);
    }
    Ok(path)
}

fn add_generated(mailbox: &mut Mailbox, db: &Connection, file: &Value) -> Outcome {
    let id = text(file, "id");
    mailbox.rows.add_generated(Arc::new(file.clone()));
    mailbox.changes.generated.insert(id.to_string());
    let written = mailbox.persist(db, Write::new("attachment.generated"));
    if written.is_err() {
        mailbox.rows.drop_generated(id);
    }
    written.map(|()| Value::Null)
}

fn is_target(file: &Value, id: &str) -> bool {
    has_id(file, id) && !is_deleted(file)
}

fn mark_deleted(file: &mut Value, id: &str, deleted_at: &str) {
    if is_target(file, id) {
        set_field(file, "deletedAt", json!(deleted_at));
    }
}

fn message_without_file(message: &Value, id: &str, deleted_at: &str) -> Option<Value> {
    if !files_of(message).any(|file| is_target(file, id)) {
        return None;
    }
    let mut message = message.clone();
    for file in message.get_mut("attachments").and_then(Value::as_array_mut).into_iter().flatten() {
        mark_deleted(file, id, deleted_at);
    }
    if let Some(voice) = message.get_mut("voiceRecording") {
        mark_deleted(voice, id, deleted_at);
    }
    Some(message)
}

fn commit_file_deletion(mailbox: &mut Mailbox, db: &Connection, id: &str, managed: &ManagedPaths) -> Outcome {
    let rows = &mailbox.rows;
    let mut paths = paths_of_file(rows, id)?;
    for file in stored_records(rows).filter(|file| !has_id(file, id)) {
        paths.shift_remove(text(file, "path"));
    }
    let deletions = managed.of(paths);
    let deleted_at = now_iso();
    let messages: Vec<Value> =
        rows.messages().filter_map(|message| message_without_file(message, id, &deleted_at)).collect();
    let targets = rows.generated().iter().enumerate().filter(|(_, file)| is_target(file, id));
    let generated: Vec<(usize, Row)> = targets
        .map(|(index, file)| {
            let mut file = (**file).clone();
            mark_deleted(&mut file, id, &deleted_at);
            (index, Arc::new(file))
        })
        .collect();
    let changes = mailbox.changes.clone();
    let old_messages: Vec<_> = messages.into_iter().map(|message| mailbox.change_message(message)).collect();
    let mut old_generated = Vec::new();
    for (index, file) in generated {
        mailbox.changes.generated.insert(id.to_string());
        old_generated.extend(mailbox.rows.put_generated(index, file).map(|old| (index, old)));
    }
    let command = format!("mailbox:file-deleted:{}", uuid());
    let write = Write::new("mailbox.file-deleted").command(command).deleting(&deletions);
    if let Err(failure) = mailbox.persist(db, write) {
        mailbox.undo_messages(old_messages);
        for (index, file) in old_generated {
            mailbox.rows.put_generated(index, file);
        }
        mailbox.changes = changes;
        return Err(failure);
    }
    Ok(Value::Null)
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    let rows = &mailbox.rows;
    match name {
        "checkNewDrafts" => check_new_drafts(rows, args.integer(1)?),
        "draft" => Ok(draft(rows, args.text(1)?)),
        "draftName" => Ok(json!(rows.draft(args.text(1)?).map(|draft| text(draft, "name")))),
        "expiredDraftIds" => Ok(expired_draft_ids(rows, args.number(1)?)),
        "isDraftFree" => Ok(json!(is_draft_free(mailbox, args.text(1)?))),
        "locateAttachment" => Ok(locate_attachment(rows, args.text(1)?)),
        "listStoredFiles" => Ok(list_stored_files(rows)),
        "planFileDeletion" => reply(paths_of_file(rows, args.text(1)?)?),
        "filesOfDelivery" => files_of_delivery(rows, args.text(1)?),
        "attachmentSha256" => Ok(text_of_file(mailbox, args.text(1)?, "sha256")),
        "attachmentPath" => Ok(text_of_file(mailbox, args.text(1)?, "path")),
        "attachmentPaths" => attachment_paths(mailbox, &args.texts(1)?),
        "exportRows" => Ok(export_rows(rows)),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "addDrafts" => add_drafts(mailbox, db, args.list(1)?),
        "discardDraft" => discard_draft(mailbox, db, args.text(1)?),
        "commitFileDeletion" => commit_file_deletion(mailbox, db, args.text(1)?, &ManagedPaths::read(args, 2)?),
        "addGenerated" => add_generated(mailbox, db, args.value(1)),
        _ => Err(Failure::unknown(name)),
    }
}
