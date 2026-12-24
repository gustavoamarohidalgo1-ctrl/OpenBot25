use crate::failure::Outcome;
use crate::reading::dates::date_millis;
use crate::reading::json::{Record, is_true};
use crate::reading::message::decode;
use rusqlite::Connection;
use std::collections::HashMap;

const NO_TIME: i64 = 9_007_199_254_740_991;

struct Entry {
    turn: Option<String>,
    time: i64,
    rank: u8,
    steered: bool,
    asks: bool,
}

#[derive(Default)]
struct Turn {
    first: Option<i64>,
    question: Option<i64>,
    users: Vec<i64>,
}

fn rank(message: &Record<'_>) -> u8 {
    let direction = message.get("exchange").and_then(|exchange| exchange.record()?.text("direction"));
    match (direction.as_deref(), message.text("author").as_deref(), message.text("itemType").as_deref()) {
        (Some("incoming"), ..) | (_, Some("user"), _) => 0,
        (_, Some("assistant"), Some("commentary" | "plan")) => 1,
        (Some("outgoing"), ..) => 2,
        (_, Some("assistant"), _) => 3,
        _ => 2,
    }
}

fn entry(db: &Connection, message: &Record<'_>) -> Outcome<Entry> {
    let created_at = message.text("createdAt").unwrap_or_default();
    Ok(Entry {
        turn: message.text("turnId").map(|turn| turn.into_owned()),
        time: date_millis(db, &created_at)?.unwrap_or(NO_TIME),
        rank: rank(message),
        steered: message.has("steered", is_true),
        asks: message.get("questionPrompt").is_some(),
    })
}

fn earliest(known: &mut Option<i64>, time: i64) {
    *known = Some(known.map_or(time, |known| known.min(time)));
}

fn steer_times(entries: &[Entry]) -> HashMap<&str, i64> {
    let mut turns: HashMap<&str, Turn> = HashMap::new();
    for entry in entries {
        let Some(turn) = entry.turn.as_deref().map(|turn| turns.entry(turn).or_default()) else { continue };
        earliest(&mut turn.first, entry.time);
        if entry.asks {
            earliest(&mut turn.question, entry.time);
        }
        if entry.rank == 0 {
            turn.users.push(entry.time);
        }
    }
    let mut steered = HashMap::new();
    for (id, turn) in &mut turns {
        turn.users.sort_unstable();
        if let Some(second) = turn.users.get(1) {
            steered.insert(*id, *second);
        }
    }
    for entry in entries.iter().filter(|entry| entry.rank == 0) {
        let Some(id) = entry.turn.as_deref() else { continue };
        let starts_after = if entry.steered { turns[id].first } else { turns[id].question };
        if starts_after.is_some_and(|after| entry.time > after)
            && steered.get(id).is_none_or(|steered_at| entry.time < *steered_at)
        {
            steered.insert(id, entry.time);
        }
    }
    steered
}

pub fn sorted(db: &Connection, texts: Vec<String>) -> Outcome<Vec<String>> {
    let decoded: Vec<(String, Entry)> =
        texts.into_iter().map(|text| decode(db, text, |message| entry(db, message))).collect::<Outcome<_>>()?;
    let (messages, entries): (Vec<String>, Vec<Entry>) = decoded.into_iter().unzip();
    let steered = steer_times(&entries);
    let mut starts: HashMap<&str, (i64, usize)> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if let Some(turn) = entry.turn.as_deref() {
            let start = starts.entry(turn).or_insert((entry.time, index));
            start.0 = start.0.min(entry.time);
        }
    }
    let mut order: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let group = entry.turn.as_deref().map_or((entry.time, index), |turn| starts[turn]);
            let after_steer =
                entry.turn.as_deref().and_then(|turn| steered.get(turn)).is_some_and(|steered_at| entry.time >= *steered_at);
            let rank = if after_steer || entry.turn.is_none() { 0 } else { entry.rank };
            (group, after_steer, rank, entry.time, index)
        })
        .collect();
    order.sort_unstable();
    let mut slots: Vec<Option<String>> = messages.into_iter().map(Some).collect();
    Ok(order.into_iter().filter_map(|(.., index)| slots[index].take()).collect())
}
