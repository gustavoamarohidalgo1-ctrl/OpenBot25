use super::Mailbox;
use super::records::text;
use super::rows::{Replaced, Row, Rows};
use super::saving::{Counts, MailboxWrite, Rows as RowsToWrite, Scope, write_mailbox};
use crate::args::{Args, reply};
use crate::clock::uuid;
use crate::conversation::writer::writes::{ChangesInput, persist_changes};
use crate::failure::{Failure, Outcome};
use crate::orchestration::{require_transaction, transaction};
use rusqlite::Connection;
use serde_json::Value;

pub struct Write<'a> {
    event: &'a str,
    command: String,
    file_deletions: &'a [String],
    added_files: &'a [Row],
    writes_everything: bool,
}

impl<'a> Write<'a> {
    pub fn new(event: &'a str) -> Write<'a> {
        let command = format!("mailbox:{event}:{}", uuid());
        Write { event, command, file_deletions: &[], added_files: &[], writes_everything: false }
    }

    pub fn command(self, command: String) -> Write<'a> {
        Write { command, ..self }
    }

    pub fn deleting(self, file_deletions: &'a [String]) -> Write<'a> {
        Write { file_deletions, ..self }
    }

    pub fn adding(self, added_files: &'a [Row]) -> Write<'a> {
        Write { added_files, ..self }
    }

    pub fn everything(self) -> Write<'a> {
        Write { writes_everything: true, ..self }
    }
}

fn values<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Vec<&'a Value> {
    rows.into_iter().map(|row| &**row).collect()
}

fn all_rows(rows: &Rows) -> RowsToWrite<'_> {
    RowsToWrite {
        messages: values(rows.messages()),
        deliveries: values(rows.deliveries()),
        reactions: values(rows.reactions()),
        drafts: values(rows.drafts()),
        generated: values(rows.generated()),
    }
}

impl Mailbox {
    fn write(&self, db: &Connection, write: &Write) -> Outcome<bool> {
        let (mut rows, scope) = if write.writes_everything {
            (all_rows(&self.rows), Scope::Everything(self.rows.keys().collect()))
        } else {
            (self.changes.rows(&self.rows)?, Scope::Changed(self.changes.keys()))
        };
        rows.generated.extend(values(write.added_files));
        write_mailbox(
            db,
            &MailboxWrite {
                command_id: &write.command,
                event_type: write.event,
                counts: Counts { messages: self.rows.message_count(), deliveries: self.rows.delivery_count() },
                rows,
                scope,
                paused_agent_ids: self.rows.paused(),
                file_deletions: write.file_deletions,
            },
        )
    }

    pub fn persist(&mut self, db: &Connection, write: Write) -> Outcome<()> {
        self.generation += 1;
        let owns_transaction = db.is_autocommit();
        if self.write(db, &write)? && owns_transaction {
            self.forget_changes();
        }
        Ok(())
    }

    pub fn forget_changes(&mut self) {
        self.changes = Default::default();
        self.generation += 1;
    }

    pub fn change_message(&mut self, message: Value) -> Replaced {
        let replaced = self.rows.put_message(message);
        self.changes.messages.insert(replaced.id().to_string());
        replaced
    }

    pub fn change_delivery(&mut self, delivery: Value) -> Replaced {
        let replaced = self.rows.put_delivery(delivery);
        self.changes.deliveries.insert(replaced.id().to_string());
        replaced
    }

    pub fn undo_messages(&mut self, replaced: impl IntoIterator<Item = Replaced>) {
        for message in replaced {
            self.rows.undo_message(message);
        }
    }

    pub fn undo_deliveries(&mut self, replaced: impl IntoIterator<Item = Replaced>) {
        for delivery in replaced {
            self.rows.undo_delivery(delivery);
        }
    }

    pub fn undo_deliveries_and_changes(&mut self, replaced: impl IntoIterator<Item = Replaced>) {
        for delivery in replaced {
            self.changes.deliveries.shift_remove(delivery.id());
            self.rows.undo_delivery(delivery);
        }
    }

    pub fn required_staged(&self, ids: &[&str]) -> Outcome<Vec<Row>> {
        let missing = |id: &str| Failure::message(format!("Staged generated attachment is missing: {id}"));
        ids.iter().map(|id| self.staged.get(*id).cloned().ok_or_else(|| missing(id))).collect()
    }

    pub fn note_generated(&mut self, files: &[Row]) {
        self.changes.generated.extend(files.iter().map(|file| text(file, "id").to_string()));
    }

    pub fn accept_staged(&mut self, files: Vec<Row>) {
        for file in files {
            self.staged.shift_remove(text(&file, "id"));
            self.rows.add_generated(file);
        }
        self.forget_changes();
    }

    pub fn saved_generation(&mut self) -> Option<u64> {
        if !self.changes.is_empty() {
            return None;
        }
        let version = self.rows.version();
        if self.saved_version != Some(version) {
            self.saved_version = Some(version);
            self.generation += 1;
        }
        Some(self.generation)
    }
}

fn persist_with_conversation(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    let files = mailbox.required_staged(&args.texts(1)?)?;
    let changes: Option<ChangesInput> = if args.is_missing(2) { None } else { Some(args.parse(2)?) };
    mailbox.note_generated(&files);
    let written = transaction(db, |db| {
        mailbox.write(db, &Write::new("attachment.generated-batch").adding(&files))?;
        changes.map(|changes| persist_changes(db, changes)).transpose()
    })?;
    mailbox.accept_staged(files);
    reply(written)
}

pub fn save_rows(db: &Connection, args: &Args) -> Outcome {
    let mut mailbox = Mailbox { rows: Rows::from_state(args.value(2).clone())?, ..Mailbox::default() };
    let file_deletions: Vec<String> = args.parse(4)?;
    let write = Write::new(args.text(1)?).command(args.text(0)?.to_string()).deleting(&file_deletions);
    if args.is_missing(3) {
        return reply(mailbox.write(db, &write.everything())?);
    }
    mailbox.changes = args.parse(3)?;
    reply(mailbox.write(db, &write)?)
}

fn begin_batch(mailbox: &mut Mailbox, db: &Connection, args: &Args) -> Outcome {
    require_transaction(db)?;
    let files = mailbox.required_staged(&args.texts(1)?)?;
    mailbox.note_generated(&files);
    mailbox.write(db, &Write::new(args.text(2)?).adding(&files))?;
    Ok(Value::Null)
}

fn accept_batch(mailbox: &mut Mailbox, args: &Args) -> Outcome {
    let files = mailbox.required_staged(&args.texts(1)?)?;
    mailbox.accept_staged(files);
    Ok(Value::Null)
}

fn revert_batch(mailbox: &mut Mailbox, args: &Args) -> Outcome {
    for id in args.texts(1)? {
        mailbox.changes.generated.shift_remove(id);
    }
    Ok(Value::Null)
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "acceptBatch" => accept_batch(mailbox, args),
        "revertBatch" => revert_batch(mailbox, args),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "persistWithConversation" => persist_with_conversation(mailbox, db, args),
        "beginBatch" => begin_batch(mailbox, db, args),
        _ => Err(Failure::unknown(name)),
    }
}
