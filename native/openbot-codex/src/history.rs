use crate::codex::Codex;
use crate::failure::{Failure, Outcome};
use crate::lock;
use crate::schema::{nested_text, text};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

const PAGE_SIZE: usize = 50;
const TURN_CONTEXT_BLOCKS: [&str; 12] = [
    "<openbot_saved_memories>\n",
    "<openbot_saved_memories_update>\n",
    "<openbot_section_teammates>\n",
    "<openbot_agent_instructions>\n",
    "<openbot_saved_logins>\n",
    "<openbot_agent_context>\n",
    "<openbot_turn_style>\n",
    "<openbot_reply_language>\n",
    "<openbot_steer>\n",
    "<openbot_background_wake>\n",
    "<openbot_session_reload>\n",
    "<openbot_stop>\n",
];

#[derive(Default)]
struct Pages {
    seen: HashSet<String>,
    cursor: Option<String>,
    ended: bool,
}

impl Pages {
    fn advance(&mut self, next: Option<String>) {
        self.ended = next.is_none();
        self.cursor = next;
    }

    fn cursor(&mut self, kind: &str) -> Result<Option<String>, Failure> {
        match &self.cursor {
            Some(cursor) if !self.seen.insert(cursor.clone()) => Err(Failure::plain(format!(
                "Codex returned a repeated {kind} history cursor."
            ))),
            cursor => Ok(cursor.clone()),
        }
    }
}

struct Turn {
    id: String,
    fragment: Map<String, Value>,
    pages: Pages,
    offset: usize,
}

impl Turn {
    fn decode(entry: &Value) -> Result<Self, Failure> {
        let id = text(entry, "id").ok_or_else(|| Failure::plain("Invalid Codex history turn."))?;
        let mut fragment = Map::new();
        fragment.insert("turnId".to_owned(), Value::from(id));
        if let Some(status) = entry.get("status").filter(|status| status.is_string()) {
            fragment.insert("status".to_owned(), status.clone());
        }
        if let Some(started) = entry.get("startedAt").filter(|started| started.is_number()) {
            fragment.insert("startedAt".to_owned(), started.clone());
        }
        Ok(Turn {
            id: id.to_owned(),
            fragment,
            pages: Pages::default(),
            offset: 0,
        })
    }

    fn fragment(&self, offset: Option<usize>, items: Vec<Value>, complete: bool) -> Value {
        let mut fragment = self.fragment.clone();
        if let Some(offset) = offset {
            fragment.insert("itemOffset".to_owned(), Value::from(offset));
        }
        fragment.insert("items".to_owned(), Value::Array(items));
        fragment.insert("complete".to_owned(), Value::Bool(complete));
        Value::Object(fragment)
    }
}

struct History {
    thread: String,
    with_items: bool,
    pages: Pages,
    turns: VecDeque<Turn>,
}

impl History {
    async fn next(&mut self, codex: &Codex) -> Result<Option<Value>, Failure> {
        while self.turns.is_empty() {
            if self.pages.ended {
                return Ok(None);
            }
            let cursor = self.pages.cursor("turn")?;
            let (turns, next) = read_turns(codex, &self.thread, PAGE_SIZE, cursor).await?;
            self.turns = turns.into();
            self.pages.advance(next);
        }
        let Some(turn) = self.turns.front_mut() else {
            return Ok(None);
        };
        if !self.with_items {
            let fragment = turn.fragment(None, Vec::new(), true);
            self.turns.pop_front();
            return Ok(Some(fragment));
        }
        let cursor = turn.pages.cursor("item")?;
        let (items, next) = read_items(codex, &self.thread, &turn.id, cursor).await?;
        let (offset, complete) = (turn.offset, next.is_none());
        turn.offset += items.len();
        turn.pages.advance(next);
        let fragment = turn.fragment(Some(offset), items, complete);
        if complete {
            self.turns.pop_front();
        }
        Ok(Some(fragment))
    }
}

type Page<Entry> = (Vec<Entry>, Option<String>);

fn entries(answer: &mut Value, kind: &str) -> Result<Vec<Value>, Failure> {
    match answer.get_mut("data").map(Value::take) {
        Some(Value::Array(entries)) => Ok(entries),
        _ => Err(Failure::plain(format!(
            "Invalid Codex {kind} history page."
        ))),
    }
}

fn next_cursor(answer: &Value, kind: &str) -> Result<Option<String>, Failure> {
    match answer.get("nextCursor") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(cursor)) => Ok(Some(cursor.clone())),
        Some(_) => Err(Failure::plain(format!("Invalid {kind} history cursor."))),
    }
}

async fn read_turns(
    codex: &Codex,
    thread: &str,
    limit: usize,
    cursor: Option<String>,
) -> Result<Page<Turn>, Failure> {
    let mut params = json!({
        "threadId": thread,
        "limit": limit,
        "sortDirection": "desc",
        "itemsView": "notLoaded",
    });
    if let Some(cursor) = cursor {
        params["cursor"] = Value::from(cursor);
    }
    let mut answer = codex.read("thread/turns/list", params).await?;
    let turns = entries(&mut answer, "turn")?;
    let turns = turns.iter().map(Turn::decode).collect::<Result<_, _>>()?;
    Ok((turns, next_cursor(&answer, "turn")?))
}

async fn read_items(
    codex: &Codex,
    thread: &str,
    turn: &str,
    cursor: Option<String>,
) -> Result<Page<Value>, Failure> {
    let mut params = json!({
        "threadId": thread,
        "turnId": turn,
        "limit": PAGE_SIZE,
        "sortDirection": "asc",
    });
    if let Some(cursor) = cursor {
        params["cursor"] = Value::from(cursor);
    }
    let mut answer = codex.read("thread/items/list", params).await?;
    let mut items = Vec::new();
    let mut of_turn = true;
    for mut entry in entries(&mut answer, "item")? {
        let (Some(id), Some(_)) = (text(&entry, "turnId"), nested_text(&entry, "item", "type"))
        else {
            return Err(Failure::plain("Invalid Codex history item."));
        };
        of_turn &= id == turn;
        items.push(without_turn_context(entry["item"].take()));
    }
    let next = next_cursor(&answer, "item")?;
    if !of_turn {
        return Err(Failure::plain("Codex returned an item for the wrong turn."));
    }
    Ok((items, next))
}

fn without_turn_context(mut item: Value) -> Value {
    if text(&item, "type") == Some("userMessage")
        && let Some(content) = item.get_mut("content").and_then(Value::as_array_mut)
    {
        let last = content.len().saturating_sub(1);
        let mut index = 0;
        content.retain(|part| {
            let kept = index == last || !is_turn_context(part);
            index += 1;
            kept
        });
    }
    item
}

fn is_turn_context(part: &Value) -> bool {
    text(part, "type") == Some("text")
        && text(part, "text").is_some_and(|text| {
            TURN_CONTEXT_BLOCKS
                .iter()
                .any(|start| text.starts_with(start))
        })
}

#[derive(Default)]
struct Open {
    last_id: u64,
    histories: HashMap<u64, History>,
}

#[derive(Default)]
pub struct Histories(Mutex<Open>);

fn read_id(params: &Value) -> u64 {
    params.get("read").and_then(Value::as_u64).unwrap_or(0)
}

impl Histories {
    pub fn open(&self, params: &Value) -> Outcome {
        let mut open = lock(&self.0);
        open.last_id += 1;
        let id = open.last_id;
        let history = History {
            thread: text(params, "threadId").unwrap_or_default().to_owned(),
            with_items: text(params, "items") != Some("none"),
            pages: Pages::default(),
            turns: VecDeque::new(),
        };
        open.histories.insert(id, history);
        Ok(Some(json!({ "read": id })))
    }

    pub async fn next(&self, codex: &Codex, params: &Value) -> Outcome {
        let id = read_id(params);
        let history = lock(&self.0).histories.remove(&id);
        let Some(mut history) = history else {
            return Ok(None);
        };
        let fragment = history.next(codex).await?;
        if fragment.is_some() {
            lock(&self.0).histories.insert(id, history);
        }
        Ok(fragment)
    }

    pub fn close(&self, params: &Value) -> Outcome {
        lock(&self.0).histories.remove(&read_id(params));
        Ok(None)
    }
}

pub async fn newest_turn(codex: &Codex, params: &Value) -> Outcome {
    let thread = text(params, "threadId").unwrap_or_default();
    let (turns, _) = read_turns(codex, thread, 1, None).await?;
    Ok(turns.first().map(|turn| Value::from(turn.id.as_str())))
}
