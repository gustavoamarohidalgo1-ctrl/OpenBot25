use super::Mailbox;
use super::mentions::with_new_files;
use super::persist::Write;
use super::records::{
    filled_text, is_false, is_present, is_truthy, list, optional_text, sender_kind, set_field, text, texts,
};
use super::refusals::draft_gone;
use super::rows::{Removal, Row, Rows};
use super::{lifecycle, requests};
use crate::args::{Args, reply};
use crate::clock::{now_iso, uuid};
use crate::conversation::writer::messages::unavailable;
use crate::failure::{Failure, Outcome};
use crate::js_text::{js_trim, utf16_len, utf16_slice};
use crate::limits::{MESSAGE_TEXT, ROUTINE_NAME};
use indexmap::IndexSet;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const FILES_PER_MESSAGE: usize = 10;
pub const TOO_MANY_FILES: &str = "Attach at most 10 files.";
const RECIPIENTS: usize = 32;
const IDENTIFIER: usize = 128;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct EnqueuePlan {
    message_id: String,
    created_at: String,
    recipients: Vec<String>,
    text: String,
    source_paths: Vec<String>,
    voice_path: Option<String>,
    voice_transfer_id: String,
    gate_versions: Vec<u64>,
    drafts: Vec<Value>,
    voice_draft: Option<Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChannelPlan {
    created_at: String,
    sender: Value,
    source_paths: Vec<String>,
    drafts: Vec<Value>,
}

fn refused<T>(text: &str) -> Outcome<T> {
    Err(Failure::message(text))
}

pub fn has_repeats(ids: &[&str]) -> bool {
    ids.iter().collect::<HashSet<_>>().len() != ids.len()
}

pub fn required_draft<'a>(rows: &'a Rows, id: &str) -> Outcome<&'a Row> {
    rows.draft(id).ok_or_else(|| if id.is_empty() { unavailable() } else { draft_gone(id) })
}

pub fn copies(rows: &[&Row]) -> Vec<Value> {
    rows.iter().map(|row| (***row).clone()).collect()
}

pub fn files_by_draft<'a>(drafts: &'a [Value], files: &'a [Value]) -> HashMap<&'a str, &'a Value> {
    drafts.iter().map(|draft| text(draft, "id")).zip(files).collect()
}

pub fn use_drafts<'a>(mailbox: &mut Mailbox, drafts: impl IntoIterator<Item = &'a Value>) -> Vec<Row> {
    let mut used = Vec::new();
    let mut ids = HashSet::new();
    for draft in drafts {
        let id = text(draft, "id");
        used.push(mailbox.rows.draft(id).cloned().unwrap_or_else(|| Arc::new(draft.clone())));
        ids.insert(id);
        mailbox.changes.drafts.insert(id.to_string());
    }
    mailbox.rows.take_drafts(&ids);
    used
}

fn free_draft<'a>(rows: &'a Rows, id: &str) -> Outcome<&'a Row> {
    let draft = required_draft(rows, id)?;
    if is_truthy(draft, "ownerEditId") {
        return refused("An attachment belongs to a queue edit.");
    }
    Ok(draft)
}

fn source_paths(drafts: &[&Row], input: &Value) -> Vec<String> {
    let of_drafts = drafts.iter().filter_map(|draft| optional_text(draft, "path"));
    of_drafts.chain(texts(input, "sourcePaths")).map(str::to_string).collect()
}

fn recipients_of(input: &Value) -> Outcome<Vec<&str>> {
    let ids = list(input, "recipientAgentIds").map(|id| id.as_str().unwrap_or(""));
    let recipients: Vec<&str> = ids.collect::<IndexSet<_>>().into_iter().collect();
    if recipients.is_empty() {
        return refused("At least one recipient is required.");
    }
    if input.get("taskId").is_some() && recipients.len() != 1 {
        return refused("A task message has one recipient.");
    }
    if recipients.len() > RECIPIENTS {
        return refused("A message can have at most 32 recipients.");
    }
    if recipients.iter().any(|id| id.is_empty() || utf16_len(id) > IDENTIFIER) {
        return refused("A message recipient is invalid.");
    }
    Ok(recipients)
}

fn check_texts(input: &Value, message_text: &str) -> Outcome<()> {
    if utf16_len(text(input, "idempotencyKey")) > IDENTIFIER {
        return refused("The idempotency key is too long.");
    }
    if utf16_len(message_text) > MESSAGE_TEXT {
        return refused("Message is too long.");
    }
    Ok(())
}

fn voice_draft<'a>(rows: &'a Rows, input: &Value, draft_ids: &[&str]) -> Outcome<Option<&'a Row>> {
    let Some(id) = input.get("voiceRecordingDraftId") else {
        return Ok(None);
    };
    let id = id.as_str().unwrap_or("");
    let draft = rows.draft(id).filter(|draft| {
        !is_truthy(draft, "ownerEditId")
            && sender_kind(input) == "user"
            && !draft_ids.contains(&id)
            && text(draft, "mimeType").starts_with("audio/")
    });
    draft.map(Some).ok_or_else(|| Failure::message("Invalid voice recording draft."))
}

fn gate_versions(mailbox: &mut Mailbox, recipients: &[&str]) -> Outcome<Vec<u64>> {
    let versions = lifecycle::run(mailbox, "gateVersions", &Args::new(json!([null, recipients])))?;
    let versions: Vec<u64> = serde_json::from_value(versions)?;
    mailbox.gate.check(recipients, &versions)?;
    Ok(versions)
}

fn new_plan(mailbox: &mut Mailbox, input: &Value) -> Outcome<EnqueuePlan> {
    let recipients = recipients_of(input)?;
    let message_text = js_trim(text(input, "text"));
    check_texts(input, message_text)?;
    let draft_ids: Vec<&str> = list(input, "draftIds").map(|id| id.as_str().unwrap_or("")).collect();
    let drafts = draft_ids.iter().map(|id| free_draft(&mailbox.rows, id)).collect::<Outcome<Vec<_>>>()?;
    if has_repeats(&draft_ids) {
        return refused("Duplicate attachment draft.");
    }
    let voice = voice_draft(&mailbox.rows, input, &draft_ids)?;
    let source_paths = source_paths(&drafts, input);
    if message_text.is_empty() && source_paths.is_empty() {
        return refused("Message cannot be empty.");
    }
    if source_paths.len() > FILES_PER_MESSAGE {
        return refused(TOO_MANY_FILES);
    }
    let message_id = uuid();
    let mut plan = EnqueuePlan {
        voice_transfer_id: format!("voice-{message_id}"),
        message_id,
        created_at: now_iso(),
        recipients: recipients.iter().map(|id| id.to_string()).collect(),
        text: message_text.to_string(),
        source_paths,
        voice_path: voice.map(|draft| text(draft, "path").to_string()),
        gate_versions: Vec::new(),
        drafts: copies(&drafts),
        voice_draft: voice.map(|draft| (**draft).clone()),
    };
    plan.gate_versions = gate_versions(mailbox, &recipients)?;
    Ok(plan)
}

fn plan_enqueue(mailbox: &mut Mailbox, input: &Value) -> Outcome {
    let known = filled_text(input, "idempotencyKey").and_then(|key| mailbox.rows.message_id_of_key(key));
    if let Some(message_id) = known {
        return Ok(json!({ "receipt": mailbox.rows.receipt(message_id)?, "plan": null }));
    }
    Ok(json!({ "receipt": null, "plan": new_plan(mailbox, input)? }))
}

fn messaging_of(mailbox: &mut Mailbox, input: &Value, recipients: &[&str]) -> Outcome {
    if is_present(input, "messaging") {
        return Ok(input["messaging"].clone());
    }
    match filled_text(input, "replyToMessageId").filter(|_| sender_kind(input) == "agent") {
        Some(request_id) => requests::run(mailbox, "answerReturn", &Args::new(json!([null, [request_id], recipients]))),
        None => Ok(Value::Null),
    }
}

fn sender_of(input: &Value) -> Value {
    let mut sender = input["sender"].clone();
    let name = optional_text(&sender, "routineName").map(|name| utf16_slice(name, 0, ROUTINE_NAME));
    if let Some(name) = name.filter(|_| text(&sender, "kind") == "routine") {
        set_field(&mut sender, "routineName", json!(name));
    }
    sender
}

fn voice_recording(plan: &EnqueuePlan, file: &Value) -> Option<Value> {
    let mut recording = file.as_object().map(|file| Value::Object(file.clone()))?;
    if let Some(mime) = plan.voice_draft.as_ref().and_then(|draft| draft.get("mimeType")) {
        set_field(&mut recording, "mimeType", mime.clone());
    }
    Some(recording)
}

fn new_message(input: &Value, plan: &EnqueuePlan, messaging: Value, files: &[Value], voice: &Value) -> Value {
    let given = |key: &str| is_truthy(input, key).then(|| input[key].clone());
    let filled = |key: &str| given(key).filter(|items| items.as_array().is_some_and(|items| !items.is_empty()));
    let flag = |is_set: bool, value: bool| is_set.then(|| json!(value));
    let is_task_message = is_truthy(input, "taskId") || is_truthy(input, "senderTaskId");
    let kind = sender_kind(input);
    let fields = [
        ("channelId", input.get("channelId").cloned()),
        ("messaging", Some(messaging).filter(|messaging| !messaging.is_null())),
        ("messagingReturn", given("messagingReturn")),
        ("taskId", given("taskId")),
        ("senderTaskId", given("senderTaskId")),
        ("heldRequestIds", filled("heldRequestIds").filter(|_| is_task_message)),
        ("id", Some(json!(plan.message_id))),
        ("sender", Some(sender_of(input))),
        ("senderMember", given("senderMember").filter(|_| kind == "user")),
        ("requesterIds", filled("requesterIds").filter(|_| kind == "agent")),
        ("text", Some(json!(with_new_files(&plan.text, &files_by_draft(&plan.drafts, files))))),
        ("attachments", Some(json!(files))),
        ("voiceRecording", voice_recording(plan, voice)),
        ("replyToMessageId", Some(input["replyToMessageId"].clone())),
        ("expectsReply", flag(is_false(input, "expectsReply"), false)),
        ("welcome", flag(is_truthy(input, "welcome"), true)),
        ("agentSetup", flag(is_truthy(input, "agentSetup"), true)),
        ("createdAt", Some(json!(plan.created_at))),
    ];
    let fields = fields.into_iter().filter_map(|(key, value)| Some((key.to_string(), value?)));
    Value::Object(fields.collect())
}

fn new_delivery(rows: &Rows, plan: &EnqueuePlan, recipient: &str) -> Value {
    json!({
        "id": uuid(),
        "messageId": plan.message_id,
        "recipientAgentId": recipient,
        "queueOrder": rows.next_queue_order(recipient),
        "status": "queued",
        "turnId": null,
        "error": null,
        "createdAt": plan.created_at,
    })
}

fn commit_enqueue(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let input = args.value(1);
    let plan: EnqueuePlan = args.parse(2)?;
    let recipients: Vec<&str> = plan.recipients.iter().map(String::as_str).collect();
    mailbox.gate.check(&recipients, &plan.gate_versions)?;
    let messaging = messaging_of(mailbox, input, &recipients)?;
    let message = new_message(input, &plan, messaging, args.list(3)?, args.value(4));
    let deliveries: Vec<Value> = recipients.iter().map(|id| new_delivery(&mailbox.rows, &plan, id)).collect();
    let key = filled_text(input, "idempotencyKey");
    let sent_message = mailbox.change_message(message);
    let sent_deliveries: Vec<_> = deliveries.into_iter().map(|row| mailbox.change_delivery(row)).collect();
    if let Some(key) = key {
        mailbox.remember_key(key, &plan.message_id);
    }
    let used = use_drafts(mailbox, plan.drafts.iter().chain(&plan.voice_draft));
    if let Err(failure) = mailbox.persist(db, Write::new("mailbox.updated")) {
        mailbox.undo_messages([sent_message]);
        mailbox.undo_deliveries(sent_deliveries);
        if let Some(key) = key.filter(|key| mailbox.rows.key(key) == Some(&plan.message_id)) {
            mailbox.forget_key(key);
        }
        mailbox.rows.return_drafts_at_end(used);
        return Err(failure);
    }
    mailbox.rows.receipt(&plan.message_id)
}

fn plan_channel(rows: &Rows, input: &Value) -> Outcome {
    let draft_ids: Vec<&str> = list(input, "draftIds").map(|id| id.as_str().unwrap_or("")).collect();
    if has_repeats(&draft_ids) {
        return refused("Duplicate attachment drafts.");
    }
    let drafts = draft_ids.iter().map(|id| free_draft(rows, id)).collect::<Outcome<Vec<_>>>()?;
    let source_paths = source_paths(&drafts, input);
    if source_paths.len() > FILES_PER_MESSAGE {
        return refused(TOO_MANY_FILES);
    }
    let sender = if is_present(input, "sender") { input["sender"].clone() } else { json!({ "kind": "user" }) };
    reply(ChannelPlan { created_at: now_iso(), sender, source_paths, drafts: copies(&drafts) })
}

fn commit_channel(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let input = args.value(1);
    let plan: ChannelPlan = args.parse(2)?;
    let files = args.list(3)?;
    let message_text = with_new_files(text(input, "text"), &files_by_draft(&plan.drafts, files));
    let new_message = mailbox.change_message(json!({
        "channelId": input["channelId"],
        "id": input["messageId"],
        "sender": plan.sender,
        "text": message_text,
        "attachments": files,
        "replyToMessageId": null,
        "createdAt": plan.created_at,
    }));
    let used = use_drafts(mailbox, &plan.drafts);
    let command = format!("mailbox:channel-attachments:{}", text(input, "messageId"));
    let written = mailbox.persist(db, Write::new("channel.attachments-committed").command(command));
    if written.is_err() {
        mailbox.undo_messages([new_message]);
        mailbox.rows.return_drafts_at_end(used);
    }
    written.map(|()| json!({ "text": message_text }))
}

fn revert_channel(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let (message_id, drafts) = (args.text(1)?, args.list(2)?);
    let messages = HashSet::from([message_id.to_string()]);
    let removed = mailbox.rows.remove(&Removal { messages, ..Removal::default() });
    let ids = drafts.iter().map(|draft| text(draft, "id"));
    let returned: HashSet<&str> = ids.clone().filter(|id| mailbox.rows.draft(id).is_none()).collect();
    mailbox.rows.return_drafts_at_end(drafts.iter().cloned().map(Arc::new));
    mailbox.changes.messages.insert(message_id.to_string());
    mailbox.changes.drafts.extend(ids.map(str::to_string));
    let command = format!("mailbox:channel-attachments-reverted:{message_id}");
    let written = mailbox.persist(db, Write::new("channel.attachments-reverted").command(command));
    if written.is_err() {
        mailbox.rows.take_drafts(&returned);
        mailbox.rows.undo_remove(removed);
    }
    written.map(|()| Value::Null)
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "planEnqueue" => plan_enqueue(mailbox, args.value(1)),
        "planChannelAttachments" => plan_channel(&mailbox.rows, args.value(1)),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "commitEnqueue" => commit_enqueue(mailbox, db, args),
        "commitChannelAttachments" => commit_channel(mailbox, db, args),
        "revertChannelAttachments" => revert_channel(mailbox, db, args),
        _ => Err(Failure::unknown(name)),
    }
}
