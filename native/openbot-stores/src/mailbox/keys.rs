use super::Mailbox;
use super::records::optional_text;
use super::rows::Rows;
use crate::args::Args;
use crate::failure::{Failure, Outcome};
use serde_json::{Value, json};
use std::collections::HashSet;

impl Mailbox {
    pub fn remember_key(&mut self, key: &str, message_id: &str) {
        self.rows.put_key(key, message_id);
        self.changes.save_key(key, message_id);
        self.generation += 1;
    }

    pub fn forget_key(&mut self, key: &str) {
        self.rows.drop_key(key);
        self.changes.delete_key(key);
        self.generation += 1;
    }

    fn forget_keys(&mut self, prefix: &str, created_before: f64) {
        let is_new = |message_id: &str| {
            let created = self.rows.message(message_id).and_then(|message| self.rows.created_millis(message));
            created.is_some_and(|created| created as f64 >= created_before)
        };
        let old: HashSet<String> = self
            .rows
            .keys()
            .filter(|(key, message_id)| key.starts_with(prefix) && !is_new(message_id))
            .map(|(key, _)| key.to_string())
            .collect();
        if old.is_empty() {
            return;
        }
        self.rows.drop_keys(&old);
        for key in &old {
            self.changes.delete_key(key);
        }
        self.generation += 1;
    }
}

fn receipt_for_key(rows: &Rows, key: &str) -> Outcome {
    rows.message_id_of_key(key).map_or(Ok(Value::Null), |message_id| rows.receipt(message_id))
}

fn task_id_for_key(rows: &Rows, key: &str) -> Value {
    let message = rows.message_id_of_key(key).and_then(|message_id| rows.message(message_id));
    json!(message.and_then(|message| optional_text(message, "taskId")))
}

fn delivery_for_key(rows: &Rows, key: &str) -> Outcome {
    let message_id = rows.message_id_of_key(key);
    rows.optional_context(message_id.and_then(|message_id| rows.deliveries_of_message(message_id).next()))
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "receiptForKey" => receipt_for_key(&mailbox.rows, args.text(1)?),
        "taskIdForKey" => Ok(task_id_for_key(&mailbox.rows, args.text(1)?)),
        "deliveryForKey" => delivery_for_key(&mailbox.rows, args.text(1)?),
        "forgetIdempotencyKeys" => {
            mailbox.forget_keys(args.text(1)?, args.number(2)?);
            Ok(Value::Null)
        }
        "forgetIdempotencyKey" => {
            mailbox.forget_key(args.text(1)?);
            Ok(Value::Null)
        }
        _ => Err(Failure::unknown(name)),
    }
}
