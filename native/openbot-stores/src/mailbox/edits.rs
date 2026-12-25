use super::Mailbox;
use super::enqueue::{
    FILES_PER_MESSAGE, TOO_MANY_FILES, copies, files_by_draft, has_repeats, required_draft, use_drafts,
};
use super::mentions::with_new_files;
use super::persist::Write;
use super::records::{
    filled_text, insert_in_js_order, is_from_agent, is_queued, is_truthy, list, optional_text, remove_field,
    sender_kind, set_field, text, waits_plan, with_field_last,
};
use super::refusals::queue_edit_rejected;
use super::rows::{Row, Rows};
use crate::args::{Args, reply};
use crate::clock::{now_iso, uuid};
use crate::conversation::writer::messages::unavailable;
use crate::failure::{Failure, Outcome};
use crate::js_text::{js_trim, js_truthy, utf16_len};
use indexmap::IndexMap;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const ACCOUNT_NAME: usize = 120;
const IDENTIFIER: usize = 128;

#[derive(Clone, Copy, PartialEq)]
pub enum EditEnd {
    CancelsDelivery,
    KeepsQueued,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdatePlan {
    message_id: String,
    sender: Value,
    recipients: Vec<String>,
    created_at: String,
    transfer_id: String,
    draft_paths: Vec<String>,
    drafts: Vec<Value>,
}

struct Edit<'a> {
    agent_id: &'a str,
    delivery_id: &'a str,
    text: &'a str,
    keep_ids: Vec<&'a str>,
    draft_ids: Vec<&'a str>,
    edit_id: Option<&'a str>,
}

impl<'a> Edit<'a> {
    fn read(args: &'a Args) -> Outcome<Edit<'a>> {
        Ok(Edit {
            agent_id: args.text(1)?,
            delivery_id: args.text(2)?,
            text: args.text(3)?,
            keep_ids: args.texts(4)?,
            draft_ids: args.texts(5)?,
            edit_id: args.optional_text(6)?,
        })
    }

    fn delivery<'r>(&self, rows: &'r Rows) -> Outcome<&'r Row> {
        let refused = |key| Err(Failure::text(key));
        let Some(delivery) = rows.delivery_to(self.agent_id, self.delivery_id) else {
            return refused("error.backend.queuedMessageNotFound");
        };
        if !is_queued(delivery) {
            return refused("error.backend.editQueuedOnly");
        }
        if optional_text(delivery, "editId") != self.edit_id {
            return refused("error.backend.editedOnOtherDevice");
        }
        Ok(delivery)
    }

    fn keeps(&self, file: &Value) -> bool {
        self.keep_ids.contains(&text(file, "id"))
    }
}

fn refused<T>(text: &str) -> Outcome<T> {
    Err(Failure::message(text))
}

fn save_hash(text: &str, keep_ids: &[&str], draft_ids: &[&str]) -> String {
    let saved = json!([text, keep_ids, draft_ids]).to_string();
    Sha256::digest(saved).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn record_finished_edit(delivery: &mut Value, edit_id: &str, outcome: Value) {
    let mut outcomes = delivery["finishedEditOutcomes"].as_object().cloned().unwrap_or_default();
    insert_in_js_order(&mut outcomes, edit_id, outcome);
    set_field(delivery, "finishedEditOutcomes", Value::Object(outcomes));
}

fn drafts_of_edit(rows: &Rows, edit_id: Option<&str>) -> Vec<Row> {
    let owned = |draft: &&Row| edit_id.is_some() && optional_text(draft, "ownerEditId") == edit_id;
    rows.drafts().iter().filter(owned).cloned().collect()
}

fn change_draft(mailbox: &mut Mailbox, draft: Value) {
    mailbox.changes.drafts.insert(text(&draft, "id").to_string());
    mailbox.rows.put_draft(draft);
}

fn return_to_edit(mailbox: &mut Mailbox, drafts: &[Row]) {
    for draft in drafts {
        mailbox.rows.put_draft(with_field_last(draft, "ownerEditId"));
    }
}

pub fn end_edit(mailbox: &mut Mailbox, db: &Connection, delivery: &Value, end: EditEnd) -> Outcome<()> {
    let edit_id = filled_text(delivery, "editId");
    let is_cancelled = end == EditEnd::CancelsDelivery;
    let mut ended = delivery.clone();
    if is_cancelled {
        set_field(&mut ended, "status", json!("cancelled"));
    }
    if let Some(edit_id) = edit_id {
        record_finished_edit(&mut ended, edit_id, json!({ "action": "cancel" }));
    }
    remove_field(&mut ended, "editId");
    let drafts = drafts_of_edit(&mailbox.rows, edit_id);
    for draft in &drafts {
        let mut draft = (**draft).clone();
        remove_field(&mut draft, "ownerEditId");
        set_field(&mut draft, "preserveOnRestart", json!(true));
        change_draft(mailbox, draft);
    }
    mailbox.change_delivery(ended);
    let event = if is_cancelled { "delivery.cancelled" } else { "delivery.edit-finished" };
    let written = mailbox.persist(db, Write::new(event));
    if written.is_ok() {
        mailbox.release_edit(text(delivery, "id"));
    } else {
        mailbox.rows.put_delivery(with_field_last(delivery, "editId"));
        return_to_edit(mailbox, &drafts);
    }
    written
}

fn move_to_task(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let (agent_id, delivery_id, task_id) = (args.text(1)?, args.text(2)?, args.text(3)?);
    let rows = &mailbox.rows;
    let delivery = rows
        .delivery_to(agent_id, delivery_id)
        .filter(|delivery| is_queued(delivery) && !is_truthy(delivery, "editId"))
        .filter(|_| !mailbox.is_being_updated(delivery_id))
        .ok_or_else(|| Failure::text("error.backend.queuedMessageUnavailable"))?;
    let message = rows.required_message_of(delivery)?;
    let has_place = ["channelId", "messaging", "taskId"].iter().any(|key| is_truthy(message, key));
    let is_sent_to_one = rows.deliveries_of_message(text(message, "id")).count() == 1;
    if sender_kind(message) != "user" || has_place || !is_sent_to_one {
        return Err(Failure::text("error.backend.threadMoveRefused"));
    }
    let mut moved = (**message).clone();
    set_field(&mut moved, "taskId", json!(task_id));
    let before = mailbox.change_message(moved);
    let command = format!("mailbox:task-assigned:{delivery_id}");
    let written = mailbox.persist(db, Write::new("mailbox.task-assigned").command(command));
    if written.is_err() {
        mailbox.undo_messages([before]);
    }
    written.map(|()| Value::Null)
}

fn without_task(answer: &Value) -> Value {
    let mut answer = answer.clone();
    if let Some(answer) = answer.as_object_mut() {
        answer.remove("taskId");
    }
    answer
}

fn queued_task_answers(rows: &Rows, agent_id: &str, task_id: &str) -> Outcome<Vec<Value>> {
    let mut answers = IndexMap::new();
    for delivery in rows.queued_for(agent_id) {
        let message = rows.required_message_of(delivery)?;
        let is_reply = message.get("replyToMessageId") != Some(&Value::Null);
        if optional_text(message, "taskId") == Some(task_id)
            && sender_kind(message) == "agent"
            && (is_reply || !is_from_agent(message, agent_id))
        {
            answers.entry(text(message, "id")).or_insert_with(|| without_task(message));
        }
    }
    Ok(answers.into_values().collect())
}

fn return_task_answers(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let (agent_id, task_id) = (args.text(1)?, args.text(2)?);
    let answers = queued_task_answers(&mailbox.rows, agent_id, task_id)?;
    let count = answers.len();
    if count == 0 {
        return Ok(json!(0));
    }
    let before: Vec<_> = answers.into_iter().map(|answer| mailbox.change_message(answer)).collect();
    let command = format!("mailbox:task-answers-returned:{task_id}:{}", uuid());
    let written = mailbox.persist(db, Write::new("mailbox.task-answers-returned").command(command));
    if written.is_err() {
        mailbox.undo_messages(before);
    }
    written.map(|()| json!(count))
}

fn cancel_queued(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let (agent_id, delivery_id) = (args.text(1)?, args.text(2)?);
    mailbox.require_no_update(delivery_id)?;
    let Some(delivery) = mailbox.rows.delivery_to(agent_id, delivery_id).cloned() else {
        return Err(Failure::text("error.backend.queuedMessageNotFound"));
    };
    if !is_queued(&delivery) {
        return Err(Failure::text("error.backend.cancelQueuedOnly"));
    }
    end_edit(mailbox, db, &delivery, EditEnd::CancelsDelivery)?;
    Ok(Value::Null)
}

fn begin_edit(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let (agent_id, delivery_id, edit_id) = (args.text(1)?, args.text(2)?, args.text(3)?);
    let now = args.number(4)?;
    mailbox.require_no_update(delivery_id)?;
    let Some(delivery) = mailbox.rows.delivery_to(agent_id, delivery_id).filter(|delivery| is_queued(delivery)) else {
        return Err(queue_edit_rejected("error.backend.queuedMessageUnavailable"));
    };
    if optional_text(delivery, "editId").is_some_and(|known| known != edit_id) {
        return Err(queue_edit_rejected("error.backend.editedOnOtherDevice"));
    }
    let mut edited = (**delivery).clone();
    set_field(&mut edited, "editId", json!(edit_id));
    let before = mailbox.change_delivery(edited);
    if let Err(failure) = mailbox.persist(db, Write::new("delivery.edit-started")) {
        mailbox.undo_deliveries([before]);
        return Err(failure);
    }
    mailbox.hold_edit(delivery_id, edit_id, now);
    Ok(Value::Null)
}

fn draft_for_edit<'a>(rows: &'a Rows, draft_id: &str, edit_id: Option<&str>) -> Outcome<&'a Row> {
    let draft = required_draft(rows, draft_id)?;
    if filled_text(draft, "ownerEditId").is_some_and(|owner| edit_id != Some(owner)) {
        return refused("An attachment belongs to another edit.");
    }
    Ok(draft)
}

fn retain_drafts(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let (agent_id, delivery_id, edit_id) = (args.text(1)?, args.text(2)?, args.text(3)?);
    let draft_ids = args.texts(4)?;
    mailbox.require_no_update(delivery_id)?;
    let is_editable = |delivery: &&Row| is_queued(delivery) && optional_text(delivery, "editId") == Some(edit_id);
    if mailbox.rows.delivery_to(agent_id, delivery_id).filter(is_editable).is_none() {
        return Err(queue_edit_rejected("error.backend.editUnavailable"));
    }
    if draft_ids.len() > FILES_PER_MESSAGE || has_repeats(&draft_ids) {
        return refused("Invalid edit attachment count.");
    }
    let before = draft_ids
        .iter()
        .map(|id| draft_for_edit(&mailbox.rows, id, Some(edit_id)).cloned())
        .collect::<Outcome<Vec<Row>>>()?;
    for draft in &before {
        let mut draft = (**draft).clone();
        set_field(&mut draft, "ownerEditId", json!(edit_id));
        change_draft(mailbox, draft);
    }
    let written = mailbox.persist(db, Write::new("delivery.edit-attachments-retained"));
    if written.is_err() {
        for draft in before {
            mailbox.rows.undo_draft(draft);
        }
    }
    written.map(|()| Value::Null)
}

fn finish_edit(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let (agent_id, delivery_id, edit_id) = (args.text(1)?, args.text(2)?, args.text(3)?);
    mailbox.require_no_update(delivery_id)?;
    let is_edited = |delivery: &&Row| optional_text(delivery, "editId") == Some(edit_id);
    let Some(delivery) = mailbox.rows.delivery_to(agent_id, delivery_id).filter(is_edited).cloned() else {
        return Err(queue_edit_rejected("error.backend.editUnavailable"));
    };
    end_edit(mailbox, db, &delivery, EditEnd::KeepsQueued)?;
    Ok(Value::Null)
}

fn has_fixed_place(delivery: &Value) -> bool {
    is_truthy(delivery, "editId") || waits_plan(delivery)
}

fn new_queue_order<'a>(queued: &[&'a Row], delivery_ids: &[&'a str]) -> Outcome<Vec<&'a str>> {
    let ids_of = |has_place: bool| -> HashSet<&str> {
        let rows = queued.iter().filter(|delivery| has_fixed_place(delivery) == has_place);
        rows.map(|delivery| text(delivery, "id")).collect()
    };
    let (fixed, free) = (ids_of(true), ids_of(false));
    let wanted: Vec<&str> = delivery_ids.iter().copied().filter(|id| !fixed.contains(id)).collect();
    if wanted.len() != free.len() || wanted.iter().copied().collect::<HashSet<_>>() != free {
        return Err(Failure::text("error.backend.queueOrderStale"));
    }
    let mut wanted = wanted.into_iter();
    let next = |delivery: &&'a Row| {
        if has_fixed_place(delivery) { Some(text(delivery, "id")) } else { wanted.next() }
    };
    Ok(queued.iter().filter_map(next).collect())
}

fn reorder(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let queued = mailbox.rows.queued_for(args.text(1)?);
    let mut reordered = Vec::with_capacity(queued.len());
    for (place, id) in new_queue_order(&queued, &args.texts(2)?)?.into_iter().enumerate() {
        let mut delivery = (**mailbox.rows.required_delivery(id)?).clone();
        set_field(&mut delivery, "queueOrder", json!(place));
        reordered.push(delivery);
    }
    let before: Vec<_> = reordered.into_iter().map(|delivery| mailbox.change_delivery(delivery)).collect();
    let written = mailbox.persist(db, Write::new("queue.reordered"));
    if written.is_err() {
        mailbox.undo_deliveries_and_changes(before);
    }
    written.map(|()| Value::Null)
}

fn finished_edit<'a>(rows: &'a Rows, args: &Args) -> Outcome<&'a Value> {
    let delivery = rows.delivery_to(args.text(1)?, args.text(2)?);
    let outcome = delivery.and_then(|delivery| delivery.get("finishedEditOutcomes")?.get(args.text(3).ok()?));
    Ok(outcome.unwrap_or(&Value::Null))
}

fn matches_finished_save(rows: &Rows, args: &Args) -> Outcome<bool> {
    let outcome = finished_edit(rows, args)?;
    if text(outcome, "action") != "save" {
        return Ok(false);
    }
    Ok(text(outcome, "saveHash") == save_hash(args.text(4)?, &args.texts(5)?, &args.texts(6)?))
}

fn check_kept_files(edit: &Edit, message: &Value) -> Outcome<()> {
    if has_repeats(&edit.keep_ids) {
        return refused("Duplicate attachments.");
    }
    let files: HashSet<&str> = list(message, "attachments").map(|file| text(file, "id")).collect();
    if edit.keep_ids.iter().any(|id| !files.contains(id)) {
        return refused("An attachment does not belong to the queued message.");
    }
    Ok(())
}

fn plan_update(rows: &Rows, args: &Args) -> Outcome {
    let edit = Edit::read(args)?;
    let message = rows.required_message_of(edit.delivery(rows)?)?;
    check_kept_files(&edit, message)?;
    if has_repeats(&edit.draft_ids) {
        return refused("Duplicate attachment drafts.");
    }
    let drafts = edit.draft_ids.iter().map(|id| draft_for_edit(rows, id, edit.edit_id)).collect::<Outcome<Vec<_>>>()?;
    let file_count = edit.keep_ids.len() + drafts.len();
    if file_count > FILES_PER_MESSAGE {
        return refused(TOO_MANY_FILES);
    }
    if js_trim(edit.text).is_empty() && file_count == 0 {
        return refused("Message cannot be empty.");
    }
    let message_id = text(message, "id").to_string();
    let recipients = rows.deliveries_of_message(&message_id).map(|sent| text(sent, "recipientAgentId").to_string());
    reply(UpdatePlan {
        sender: message["sender"].clone(),
        recipients: recipients.collect(),
        created_at: now_iso(),
        transfer_id: format!("{message_id}-edit-{}", uuid()),
        draft_paths: drafts.iter().map(|draft| text(draft, "path").to_string()).collect(),
        drafts: copies(&drafts),
        message_id,
    })
}

fn is_member(member: &Value) -> bool {
    filled_text(member, "id").is_some_and(|id| utf16_len(id) <= IDENTIFIER)
        && optional_text(member, "name").is_some_and(|name| utf16_len(name) <= ACCOUNT_NAME)
}

fn set_member(message: &mut Value, member: &Value) -> Outcome<()> {
    if sender_kind(message) != "user" {
        return Ok(());
    }
    if !js_truthy(Some(member)) {
        remove_field(message, "senderMember");
        return Ok(());
    }
    if !is_member(member) {
        return Err(unavailable());
    }
    set_field(message, "senderMember", member.clone());
    Ok(())
}

fn edited_message(edit: &Edit, message: &Value, drafts: &[Value], files: &[Value], member: &Value) -> Outcome {
    let files_with_id = |id| list(message, "attachments").filter(move |file| optional_text(file, "id") == Some(id));
    let kept: Vec<&Value> = edit.keep_ids.iter().copied().flat_map(files_with_id).collect();
    let mut files_by_reference: HashMap<&str, &Value> = kept.iter().map(|file| (text(file, "id"), *file)).collect();
    files_by_reference.extend(files_by_draft(drafts, files));
    let mut edited = message.clone();
    set_field(&mut edited, "text", json!(with_new_files(js_trim(edit.text), &files_by_reference)));
    set_field(&mut edited, "attachments", kept.into_iter().chain(files).cloned().collect());
    set_member(&mut edited, member)?;
    Ok(edited)
}

fn edited_delivery(edit: &Edit, delivery: &Value) -> Value {
    let mut edited = delivery.clone();
    if let Some(edit_id) = edit.edit_id.filter(|edit_id| !edit_id.is_empty()) {
        remove_field(&mut edited, "editId");
        let hash = save_hash(edit.text, &edit.keep_ids, &edit.draft_ids);
        record_finished_edit(&mut edited, edit_id, json!({ "action": "save", "saveHash": hash }));
    }
    edited
}

fn before_edit(old: &Value, edited: &Value, removed_field: &str) -> Value {
    if edited.get(removed_field).is_none() { with_field_last(old, removed_field) } else { old.clone() }
}

fn commit_update(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let edit = Edit::read(args)?;
    let plan: UpdatePlan = args.parse(8)?;
    let gone = || Failure::text("error.backend.queuedMessageNotFound");
    let delivery = mailbox.rows.delivery_to(edit.agent_id, edit.delivery_id).cloned().ok_or_else(gone)?;
    let message = mailbox.rows.message_of(&delivery).cloned().ok_or_else(gone)?;
    let edited = edited_message(&edit, &message, &plan.drafts, args.list(9)?, args.value(7))?;
    let old_message = before_edit(&message, &edited, "senderMember");
    let new_delivery = edited_delivery(&edit, &delivery);
    let old_delivery = before_edit(&delivery, &new_delivery, "editId");
    let dropped_files = list(&message, "attachments").filter(|file| !edit.keeps(file));
    let deletions: Vec<String> =
        dropped_files.filter_map(|file| optional_text(file, "path")).map(str::to_string).collect();
    mailbox.change_message(edited);
    mailbox.change_delivery(new_delivery);
    let used = use_drafts(mailbox, &plan.drafts);
    let released = drafts_of_edit(&mailbox.rows, edit.edit_id.filter(|edit_id| !edit_id.is_empty()));
    for draft in &released {
        let mut draft = (**draft).clone();
        remove_field(&mut draft, "ownerEditId");
        change_draft(mailbox, draft);
    }
    let command = format!("mailbox:message-updated:{}:{}", edit.delivery_id, uuid());
    let written = mailbox.persist(db, Write::new("message.updated").command(command).deleting(&deletions));
    if written.is_err() {
        mailbox.rows.put_message(old_message);
        mailbox.rows.put_delivery(old_delivery);
        return_to_edit(mailbox, &released);
        mailbox.rows.return_drafts_at_end(used);
    }
    written.map(|()| Value::Null)
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    let rows = &mailbox.rows;
    match name {
        "finishedQueueEditAction" => Ok(finished_edit(rows, args)?["action"].clone()),
        "matchesFinishedQueueSave" => Ok(json!(matches_finished_save(rows, args)?)),
        "planQueuedUpdate" => plan_update(rows, args),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "moveToTask" => move_to_task(mailbox, db, args),
        "returnTaskAnswers" => return_task_answers(mailbox, db, args),
        "cancelQueued" => cancel_queued(mailbox, db, args),
        "beginQueueEdit" => begin_edit(mailbox, db, args),
        "retainQueueEditAttachments" => retain_drafts(mailbox, db, args),
        "finishQueueEdit" => finish_edit(mailbox, db, args),
        "reorderQueue" => reorder(mailbox, db, args),
        "commitQueuedUpdate" => commit_update(mailbox, db, args),
        _ => Err(Failure::unknown(name)),
    }
}
