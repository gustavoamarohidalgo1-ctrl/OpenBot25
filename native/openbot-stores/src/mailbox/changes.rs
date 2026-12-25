use super::records::text;
use super::rows::{Row, Rows};
use super::saving::{ChangedKeys, Rows as RowsToWrite, reaction_key};
use crate::failure::Outcome;
use indexmap::{IndexMap, IndexSet};
use serde::Deserialize;
use serde_json::Value;

type Ids = IndexSet<String>;

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    pub messages: Ids,
    pub deliveries: Ids,
    pub drafts: Ids,
    pub generated: Ids,
    pub reactions: Ids,
    saved_keys: IndexMap<String, String>,
    deleted_keys: Ids,
}

fn wanted<'a>(rows: &'a [Row], ids: &Ids) -> Vec<&'a Value> {
    rows.iter().filter(|row| ids.contains(text(row, "id"))).map(|row| &**row).collect()
}

fn texts(ids: &Ids) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
            && self.deliveries.is_empty()
            && self.drafts.is_empty()
            && self.generated.is_empty()
            && self.reactions.is_empty()
            && self.saved_keys.is_empty()
            && self.deleted_keys.is_empty()
    }

    pub fn save_key(&mut self, key: &str, message_id: &str) {
        self.deleted_keys.shift_remove(key);
        self.saved_keys.insert(key.to_string(), message_id.to_string());
    }

    pub fn delete_key(&mut self, key: &str) {
        self.saved_keys.shift_remove(key);
        self.deleted_keys.insert(key.to_string());
    }

    pub fn add_reaction(&mut self, reaction: &Value) -> Outcome<String> {
        let key = reaction_key(reaction)?;
        self.reactions.insert(key.clone());
        Ok(key)
    }

    fn changed_reactions<'a>(&self, rows: &'a Rows) -> Outcome<Vec<&'a Value>> {
        let mut changed = Vec::new();
        if self.reactions.is_empty() {
            return Ok(changed);
        }
        for reaction in rows.reactions() {
            if self.reactions.contains(&reaction_key(reaction)?) {
                changed.push(&**reaction);
            }
        }
        Ok(changed)
    }

    pub fn rows<'a>(&self, rows: &'a Rows) -> Outcome<RowsToWrite<'a>> {
        Ok(RowsToWrite {
            messages: rows.messages_with_ids(&self.messages).into_iter().map(|row| &**row).collect(),
            deliveries: rows.deliveries_with_ids(&self.deliveries).into_iter().map(|row| &**row).collect(),
            reactions: self.changed_reactions(rows)?,
            drafts: wanted(rows.drafts(), &self.drafts),
            generated: wanted(rows.generated(), &self.generated),
        })
    }

    pub fn keys(&self) -> ChangedKeys<'_> {
        ChangedKeys {
            messages: texts(&self.messages),
            deliveries: texts(&self.deliveries),
            drafts: texts(&self.drafts),
            generated: texts(&self.generated),
            reactions: texts(&self.reactions),
            saved_keys: self.saved_keys.iter().map(|(key, message)| (key.as_str(), message.as_str())).collect(),
            deleted_keys: texts(&self.deleted_keys),
        }
    }
}
