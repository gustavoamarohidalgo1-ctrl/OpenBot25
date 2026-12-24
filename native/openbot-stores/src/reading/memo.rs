use crate::failure::Outcome;
use crate::reading::reads::ReadState;
use rusqlite::Connection;
use std::cell::RefCell;
use std::collections::HashMap;

const THREAD_LIMIT: usize = 4096;
const CURSOR_LIMIT: usize = 64;

#[derive(PartialEq)]
pub struct LatestReply {
    pub agent_id: String,
    pub revision: i64,
}

#[derive(Default)]
struct Unread {
    sequence: Option<i64>,
    states: HashMap<Option<String>, ReadState>,
}

#[derive(Default)]
struct Memo {
    replies: HashMap<String, (LatestReply, Option<String>)>,
    unread: HashMap<String, Unread>,
}

thread_local! {
    static MEMOS: RefCell<HashMap<usize, Memo>> = RefCell::new(HashMap::new());
}

fn with_memo<T>(db: &Connection, work: impl FnOnce(&mut Memo) -> T) -> T {
    MEMOS.with_borrow_mut(|memos| work(memos.entry(db.handle() as usize).or_default()))
}

pub fn forget(handle: usize) {
    MEMOS.with_borrow_mut(|memos| memos.remove(&handle));
}

pub fn latest_reply(
    db: &Connection,
    thread_id: &str,
    stamp: LatestReply,
    read: impl FnOnce() -> Outcome<Option<String>>,
) -> Outcome<Option<String>> {
    let known = with_memo(db, |memo| {
        memo.replies.get(thread_id).filter(|(known, _)| *known == stamp).map(|(_, message)| message.clone())
    });
    if let Some(message) = known {
        return Ok(message);
    }
    let message = read()?;
    with_memo(db, |memo| memo.replies.insert(thread_id.to_string(), (stamp, message.clone())));
    Ok(message)
}

pub fn unread(
    db: &Connection,
    thread_id: &str,
    sequence: Option<i64>,
    through: Option<&str>,
    read: impl FnOnce() -> Outcome<ReadState>,
) -> Outcome<ReadState> {
    let cursor = through.map(str::to_string);
    let known = with_memo(db, |memo| {
        memo.unread.get(thread_id).filter(|unread| unread.sequence == sequence)?.states.get(&cursor).cloned()
    });
    if let Some(state) = known {
        return Ok(state);
    }
    let state = read()?;
    with_memo(db, |memo| {
        if memo.unread.get(thread_id).is_none_or(|unread| unread.sequence != sequence) {
            if memo.unread.len() >= THREAD_LIMIT {
                memo.unread.clear();
            }
            memo.unread.insert(thread_id.to_string(), Unread { sequence, states: HashMap::new() });
        }
        let states = &mut memo.unread.entry(thread_id.to_string()).or_default().states;
        if states.len() >= CURSOR_LIMIT {
            states.clear();
        }
        states.insert(cursor, state.clone());
    });
    Ok(state)
}
