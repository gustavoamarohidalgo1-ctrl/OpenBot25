use super::{field_str, invalid, is_turn_end, merge_live, without_queue_positions};
use serde_json::{Value, json};
use std::collections::HashSet;

fn list<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    field_str(value, key).ok_or_else(invalid)
}

fn strings<'a>(value: &'a Value, key: &str) -> Result<Vec<&'a str>, String> {
    list(value, key)?
        .iter()
        .map(|item| item.as_str().ok_or_else(invalid))
        .collect()
}

pub(super) fn prepare_changes(input: &Value) -> Result<Value, String> {
    let deleted = strings(input, "deleted")?;
    let mut hidden: HashSet<_> = strings(input, "hidden")?.into_iter().collect();
    hidden.extend(deleted.iter().copied());
    let mut seen = HashSet::new();
    let removed: Vec<_> = strings(input, "removed")?
        .into_iter()
        .chain(deleted)
        .filter(|id| seen.insert(*id))
        .collect();
    let mut kept = Vec::new();
    let mut written = Vec::new();
    for (index, id) in strings(input, "ids")?.into_iter().enumerate() {
        if !hidden.contains(id) {
            kept.push(index);
            written.push(id);
        }
    }
    written.extend(removed.iter().copied());
    Ok(json!({"kept":kept,"removed":removed,"written":written}))
}

pub(super) fn changed_indices(input: &Value) -> Result<Value, String> {
    let mut changed = Vec::new();
    for (index, pair) in list(input, "pairs")?.iter().enumerate() {
        let Some(previous) = pair.get("existing").filter(|value| !value.is_null()) else {
            changed.push(index);
            continue;
        };
        let merged = merge_live(pair)?;
        if without_queue_positions(&merged)? != without_queue_positions(previous)? {
            changed.push(index);
        }
    }
    Ok(json!({"indices":changed}))
}

struct Projection<'a> {
    thread: &'a str,
    sequence: i64,
    steps: Vec<Value>,
}

impl Projection<'_> {
    fn delete_messages(&mut self, ids: impl Iterator<Item = impl AsRef<str>>) {
        for id in ids {
            let id = id.as_ref();
            self.steps.push(json!([
                "conversationWriter.deleteAttachments",
                format!("{}:{id}", self.thread)
            ]));
            self.steps.push(json!([
                "conversationWriter.deleteThreadMessages",
                self.thread,
                id
            ]));
        }
    }

    fn message(
        &mut self,
        mode: &str,
        message: &Value,
        index: usize,
        ordinal: i64,
        stored: Option<&Value>,
    ) -> Result<(), String> {
        let thread = self.thread;
        let sequence = self.sequence;
        let id = text(message, "id")?;
        let author = text(message, "author")?;
        let status = text(message, "status")?;
        let created = text(message, "createdAt")?;
        let turn = field_str(message, "turnId");
        let item = field_str(message, "itemType");
        let owner = format!("{thread}:{id}");
        let same_key = mode == "stream"
            && stored.is_some_and(|row| {
                field_str(row, "turn_id") == turn
                    && field_str(row, "author") == Some(author)
                    && field_str(row, "item_type") == item
                    && field_str(row, "created_at") == Some(created)
            });
        if mode == "snapshot" {
            self.steps.push(json!(["usage", index]));
        }
        if same_key {
            self.steps.push(json!([
                "conversationWriter.updateThreadMessages",
                status,
                ["message", index],
                sequence,
                thread,
                id
            ]));
        } else {
            let key = match mode {
                "append" => "conversationWriter.insertThreadMessages",
                "import" => {
                    "conversationWriter.upsertThreadMessagesForUpsertProviderHistoryMessage"
                }
                "replay" => "threadReplay.insertThreadMessages",
                "change" | "snapshot" | "stream" => "conversationWriter.upsertThreadMessages",
                _ => return Err(invalid()),
            };
            self.steps.push(json!([
                key,
                thread,
                id,
                turn,
                author,
                status,
                item,
                created,
                ordinal,
                ["message", index],
                sequence
            ]));
        }
        if matches!(mode, "append" | "import" | "stream") {
            self.steps.push(json!(["refreshOrder"]));
        }
        if mode != "snapshot" && mode != "replay" {
            self.steps.push(json!(["usage", index]));
        }
        if mode == "stream" {
            return Ok(());
        }
        if mode == "change" {
            self.steps
                .push(json!(["conversationWriter.deleteAttachments", owner]));
        }
        let key = match mode {
            "append" => "conversationWriter.insertAttachmentsForAppendConversationMessage",
            "import" => "conversationWriter.insertAttachmentsForUpsertProviderHistoryMessage",
            "replay" => "threadReplay.insertAttachments",
            _ => "conversationWriter.insertAttachments",
        };
        for (offset, attachment) in list(message, "attachments")?.iter().enumerate() {
            let attachment_id = text(attachment, "id")?;
            let name = text(attachment, "name")?;
            self.steps.push(json!([
                key,
                format!("{owner}:{attachment_id}"),
                owner,
                name,
                ["attachment", index, offset],
                created,
                sequence
            ]));
        }
        Ok(())
    }

    fn turns(&mut self, event: &Value, changes: bool) -> Result<(), String> {
        let event_type = text(event, "eventType")?;
        let thread = self.thread;
        let sequence = self.sequence;
        if let Some(active) = field_str(event, "activeTurnId").filter(|id| !id.is_empty()) {
            self.steps.push(json!([
                "conversationWriter.upsertTurns",
                active,
                thread,
                thread,
                ["now"],
                sequence
            ]));
        }
        let interrupted = event_type == "turn.interrupted-by-restart";
        if is_turn_end(event_type)
            && let Some(id) = field_str(event, "detailTurnId")
        {
            let status = field_str(event, "detailStatus").unwrap_or(if interrupted {
                "interrupted"
            } else {
                "completed"
            });
            self.steps.push(json!([
                "conversationWriter.updateTurns",
                status,
                ["now"],
                sequence,
                thread,
                id
            ]));
        }
        if changes && interrupted {
            self.steps.push(json!([
                "conversationWriter.updateTurnsForPersistConversationChanges",
                ["now"],
                sequence,
                thread
            ]));
        }
        Ok(())
    }

    fn activity(
        &mut self,
        event: &Value,
        message: Option<&Value>,
        changes: bool,
    ) -> Result<(), String> {
        let event_type = text(event, "eventType")?;
        let active = field_str(event, "activeTurnId");
        let (key, turn, date) = if let Some(message) = message {
            (
                "conversationWriter.insertThreadActivitiesForAppendConversationMessage",
                field_str(message, "turnId").or(active),
                json!(field_str(event, "importedAt").unwrap_or(text(message, "createdAt")?)),
            )
        } else {
            let turn = if is_turn_end(event_type) {
                field_str(event, "detailTurnId").or(active)
            } else {
                active
            };
            (
                "conversationWriter.insertThreadActivities",
                turn,
                json!(["now"]),
            )
        };
        let id = if changes && event_type == "conversation.snapshot-updated" {
            json!(format!("conversation.snapshot-updated:{}", self.sequence))
        } else {
            json!(["uuid"])
        };
        self.steps.push(json!([
            key,
            id,
            self.thread,
            turn,
            event_type,
            ["detail"],
            date,
            self.sequence
        ]));
        Ok(())
    }
}

pub(super) fn write_plan(input: &Value) -> Result<Value, String> {
    let thread = text(input, "threadId")?;
    let sequence = input
        .get("sequence")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let mode = text(input, "mode")?;
    let active = field_str(input, "activeTurnId");
    let mut plan = Projection {
        thread,
        sequence,
        steps: Vec::new(),
    };
    match mode {
        "snapshot" | "replay" => {
            let messages = list(input, "messages")?;
            if mode == "snapshot" {
                plan.steps.push(json!([
                    "conversationWriter.updateThreads",
                    active,
                    ["now"],
                    sequence,
                    thread
                ]));
                let ids = messages
                    .iter()
                    .map(|m| text(m, "id"))
                    .collect::<Result<HashSet<_>, _>>()?;
                plan.delete_messages(
                    strings(input, "storedIds")?
                        .into_iter()
                        .filter(|id| !ids.contains(id)),
                );
            }
            for (index, message) in messages.iter().enumerate() {
                plan.message(mode, message, index, index as i64, None)?;
            }
            if mode == "snapshot" {
                plan.activity(input, None, false)?;
                plan.turns(input, false)?;
            }
        }
        "append" | "change" | "import" | "stream" => {
            let [message] = list(input, "messages")? else {
                return Err(invalid());
            };
            let ordinal = input
                .get("ordinal")
                .and_then(Value::as_i64)
                .ok_or_else(invalid)?;
            plan.message(mode, message, 0, ordinal, input.get("stored"))?;
            match mode {
                "append" => {
                    plan.steps.push(json!([
                        "conversationWriter.updateThreads",
                        active,
                        text(message, "createdAt")?,
                        sequence,
                        thread
                    ]));
                }
                "import" if input.get("activeTurnId").is_none() => {
                    plan.steps.push(json!([
                        "conversationWriter.updateThreadsForDeleteThreadHistory",
                        ["now"],
                        sequence,
                        thread
                    ]));
                }
                "import" | "stream" => {
                    plan.steps.push(json!([
                        "conversationWriter.updateThreadsForPersistStreamingMessage",
                        active,
                        ["now"],
                        sequence,
                        thread
                    ]));
                }
                _ => {}
            }
            if matches!(mode, "append" | "import") {
                plan.activity(input, Some(message), false)?;
            }
        }
        "finishChanges" => {
            plan.delete_messages(strings(input, "removed")?.into_iter());
            plan.steps.push(json!(["refreshOrder"]));
            plan.steps.push(json!([
                "conversationWriter.updateThreads",
                active,
                ["now"],
                sequence,
                thread
            ]));
            plan.turns(input, true)?;
            plan.activity(input, None, true)?;
        }
        "deleteHistory" => {
            plan.steps.push(json!([
                "conversationWriter.deleteThreadMessagesForDeleteThreadHistory",
                thread
            ]));
            plan.steps
                .push(json!(["conversationWriter.deleteThreadSummaries", thread]));
            plan.steps.push(json!([
                "conversationWriter.deleteThreadActivities",
                thread,
                thread
            ]));
            plan.steps
                .push(json!(["conversationWriter.deleteSummaryEvents", thread]));
            plan.steps.push(json!([
                "conversationWriter.updateThreadsForDeleteThreadHistory",
                ["now"],
                sequence,
                thread
            ]));
        }
        _ => return Err(invalid()),
    }
    Ok(json!({"steps":plan.steps}))
}
