use super::Mailbox;
use super::records::{is_queued, optional_text, text};
use crate::args::{Args, reply};
use crate::failure::{Failure, Outcome};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Value, json};
use std::sync::Arc;

pub struct EditHold {
    edit_id: String,
    started_at: f64,
}

#[derive(Default)]
pub struct Gate {
    blocked: IndexSet<String>,
    versions: IndexMap<String, u64>,
}

impl Gate {
    fn version(&self, agent_id: &str) -> u64 {
        self.versions.get(agent_id).copied().unwrap_or(0)
    }

    fn versions_of(&self, agent_ids: &[&str]) -> Vec<u64> {
        agent_ids.iter().map(|agent_id| self.version(agent_id)).collect()
    }

    fn block(&mut self, agent_id: &str) {
        self.blocked.insert(agent_id.to_string());
        *self.versions.entry(agent_id.to_string()).or_default() += 1;
    }

    fn unblock(&mut self, agent_id: &str) {
        self.blocked.shift_remove(agent_id);
    }

    pub fn check(&self, agent_ids: &[&str], versions: &[u64]) -> Outcome<()> {
        let is_open = !agent_ids.iter().any(|agent_id| self.blocked.contains(*agent_id));
        if is_open && self.versions_of(agent_ids) == versions {
            Ok(())
        } else {
            Err(Failure::text("error.backend.recipientDeleting"))
        }
    }
}

impl Mailbox {
    pub fn hold_edit(&mut self, delivery_id: &str, edit_id: &str, started_at: f64) {
        self.edit_holds.insert(delivery_id.to_string(), EditHold { edit_id: edit_id.to_string(), started_at });
    }

    pub fn release_edit(&mut self, delivery_id: &str) {
        self.edit_holds.shift_remove(delivery_id);
    }

    pub fn has_edit(&self, edit_id: &str) -> bool {
        self.edit_holds.values().any(|hold| hold.edit_id == edit_id)
    }

    pub fn is_held_by_edit(&self, delivery: &Value, held_after: f64) -> bool {
        let hold = self.edit_holds.get(text(delivery, "id"));
        optional_text(delivery, "editId")
            .filter(|edit_id| !edit_id.is_empty())
            .zip(hold)
            .is_some_and(|(edit_id, hold)| hold.edit_id == edit_id && hold.started_at > held_after)
    }

    pub fn is_being_updated(&self, delivery_id: &str) -> bool {
        self.queue_updates.contains(delivery_id)
    }

    pub fn may_start(&self, delivery: &Value, held_after: f64) -> bool {
        !is_queued(delivery)
            || (!self.is_held_by_edit(delivery, held_after) && !self.is_being_updated(text(delivery, "id")))
    }

    pub fn require_no_update(&self, delivery_id: &str) -> Outcome<()> {
        if self.is_being_updated(delivery_id) {
            return Err(Failure::text("error.backend.messageBeingSaved"));
        }
        Ok(())
    }

    fn start_update(&mut self, delivery_id: &str) -> Outcome<()> {
        self.require_no_update(delivery_id)?;
        self.queue_updates.insert(delivery_id.to_string());
        Ok(())
    }

    fn hold_drafts(&mut self, ids: &[&str]) {
        for id in ids {
            *self.drafts_in_use.entry(id.to_string()).or_default() += 1;
        }
    }

    fn release_drafts(&mut self, ids: &[&str]) {
        for id in ids {
            let Some(count) = self.drafts_in_use.get_mut(*id) else {
                continue;
            };
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.drafts_in_use.remove(*id);
            }
        }
    }

    pub fn is_draft_in_use(&self, id: &str) -> bool {
        self.drafts_in_use.contains_key(id)
    }

    fn stage(&mut self, files: &[Value]) {
        for file in files {
            self.staged.insert(text(file, "id").to_string(), Arc::new(file.clone()));
        }
    }

    fn take_staged(&mut self, ids: &[&str]) -> Value {
        ids.iter().filter_map(|id| self.staged.shift_remove(*id)).map(|file| (*file).clone()).collect()
    }

    pub fn is_first_report(&mut self, delivery_id: &str) -> bool {
        self.reported_missing.insert(delivery_id.to_string())
    }

    pub fn new_missing_rows<'a>(&mut self, missing: impl IntoIterator<Item = (&'a str, &'a str)>) -> Value {
        let mut rows = Vec::new();
        for (delivery_id, message_id) in missing {
            if self.is_first_report(delivery_id) {
                rows.push(json!({ "deliveryId": delivery_id, "messageId": message_id }));
            }
        }
        Value::Array(rows)
    }
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "isInitialized" => return Ok(json!(mailbox.initialized)),
        "savedStateGeneration" => return Ok(json!(mailbox.saved_generation())),
        "gateVersions" => return Ok(json!(mailbox.gate.versions_of(&args.texts(1)?))),
        "checkStaged" => {
            mailbox.required_staged(&args.texts(1)?)?;
        }
        "takeStaged" => return Ok(mailbox.take_staged(&args.texts(1)?)),
        "checkGate" => {
            let versions: Vec<u64> = args.parse(2)?;
            mailbox.gate.check(&args.texts(1)?, &versions)?;
        }
        "markInitialized" => mailbox.initialized = true,
        "blockAgent" => mailbox.gate.block(args.text(1)?),
        "unblockAgent" => mailbox.gate.unblock(args.text(1)?),
        "holdDrafts" => mailbox.hold_drafts(&args.texts(1)?),
        "releaseDrafts" => mailbox.release_drafts(&args.texts(1)?),
        "startQueuedUpdate" => mailbox.start_update(args.text(1)?)?,
        "endQueuedUpdate" => {
            mailbox.queue_updates.shift_remove(args.text(1)?);
        }
        "stageFiles" => mailbox.stage(args.list(1)?),
        _ => return Err(Failure::unknown(name)),
    }
    reply(())
}
