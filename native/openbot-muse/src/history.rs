use crate::connection::Connection;
use crate::failure::{Failure, Outcome};
use crate::muse::Muse;
use crate::schema::{Item, Page, Terminal, session_history, text};
use crate::{ids, lock};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

const PAGE_LIMIT: u32 = 100;

pub type Reads = HashMap<String, VecDeque<Value>>;

pub struct History {
    pub items: Vec<Value>,
    ends: IndexMap<String, &'static str>,
}

impl History {
    fn turns(&self, full: bool) -> VecDeque<Value> {
        let mut turns: IndexMap<&str, Vec<Value>> = IndexMap::new();
        for item in self.items.iter().filter_map(|item| Item::decode(item).ok()) {
            if let Some(turn_id) = item.turn_id() {
                let items = turns.entry(turn_id).or_default();
                if full {
                    items.push(item.shown());
                }
            }
        }
        for turn_id in self.ends.keys() {
            turns.entry(turn_id).or_default();
        }
        turns
            .into_iter()
            .rev()
            .map(|(turn_id, items)| {
                json!({ "turnId": turn_id, "status": self.ends.get(turn_id), "items": items })
            })
            .collect()
    }
}

impl Connection {
    pub async fn read_session(&self, id: &str) -> Outcome {
        self.read(
            "session/read",
            json!({ "sessionId": id, "excludeItems": false }),
        )
        .await
    }

    pub async fn read_page(&self, id: &str, cursor: Option<&str>) -> Outcome {
        let mut params = json!({ "sessionId": id, "limit": PAGE_LIMIT, "direction": "forward" });
        if let Some(cursor) = cursor {
            params["cursor"] = Value::from(cursor);
        }
        self.read("view/page", params).await
    }

    pub async fn read_pages(&self, id: &str, with_ends: bool) -> Result<History, Failure> {
        let mut items: IndexMap<String, (i64, Value)> = IndexMap::new();
        let mut ends = IndexMap::new();
        let mut cursors = HashSet::new();
        let mut cursor: Option<String> = None;
        loop {
            let answer = self.read_page(id, cursor.as_deref()).await?;
            let page = Page::decode(&answer)?;
            for event in &page.events {
                if text(event.params, "sessionId") != Some(id) {
                    return Err(Failure::known("museHistoryMismatch"));
                }
                match event.method {
                    "turn/completed" if with_ends => {
                        let end = Terminal::decode(event.params)?;
                        ends.insert(end.turn_id, end.status);
                    }
                    "item/started" | "item/updated" | "item/completed" => {
                        let item = Item::in_event(event.params)?;
                        let known = items.get(item.id).map(|(revision, _)| *revision);
                        if known.is_none_or(|known| item.revision > known) {
                            items.insert(item.id.to_owned(), (item.revision, item.value.clone()));
                        }
                    }
                    _ => {}
                }
            }
            let Some(next) = page.next_cursor else { break };
            if !cursors.insert(next.to_owned()) {
                return Err(Failure::known("museHistoryStalled"));
            }
            cursor = Some(next.to_owned());
        }
        Ok(History {
            items: items.into_values().map(|(_, item)| item).collect(),
            ends,
        })
    }
}

impl Muse {
    pub async fn open_history(&self, request: &Value) -> Outcome {
        let id = text(request, "threadId").unwrap_or_default();
        let connection = self.connection()?;
        let answer = connection.read_session(id).await?;
        session_history(&answer, id, "museHistoryOwner")?
            .ok_or_else(|| Failure::known("museHistoryMissing"))?;
        let history = connection.read_pages(id, true).await?;
        let turns = history.turns(text(request, "items") == Some("full"));
        let read = ids::mint();
        lock(&self.reads).insert(read.clone(), turns);
        Ok(json!({ "read": read }))
    }

    pub fn next_history(&self, request: &Value) -> Value {
        let read = text(request, "read").unwrap_or_default();
        let mut reads = lock(&self.reads);
        let turn = reads.get_mut(read).and_then(VecDeque::pop_front);
        if turn.is_none() {
            reads.remove(read);
        }
        json!({ "turn": turn })
    }

    pub fn close_history(&self, request: &Value) {
        lock(&self.reads).remove(text(request, "read").unwrap_or_default());
    }
}
