use super::messages::{text, unavailable};
use crate::catalog::query;
use crate::clock::{iso_from_millis, millis_from_iso, now_millis};
use crate::failure::Outcome;
use crate::js_json::columns;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const ORDERED_THREAD_MESSAGES: &str = "WITH ordered AS (
  SELECT created_at, ordinal, message_id, author, item_type, group_start, group_first, group_id, turn_rank
  FROM projection_thread_messages WHERE thread_id = ?
)";
const ORDER_KEY_COLUMNS: &str = "group_start, group_first, group_id, turn_rank, created_at, ordinal, message_id";
const ORDER_KEY_DESC: &str =
    "group_start DESC, group_first DESC, group_id DESC, turn_rank DESC, created_at DESC, ordinal DESC, message_id DESC";
const ROLE_RANK_SQL: &str = "CASE
      WHEN author = 'user' THEN 0
      WHEN author = 'assistant' THEN CASE WHEN item_type IN ('commentary', 'plan') THEN 1 ELSE 3 END
      WHEN json_extract(message_json, '$.exchange.direction') = 'incoming' THEN 0
      ELSE 2
    END";
const STEERED_SQL: &str = "json_extract(message_json, '$.steered') IS 1";

pub fn refresh_order_sql(filter: &str) -> String {
    format!(
        "WITH ranked AS (
  SELECT message_id, created_at, ordinal, NULLIF(turn_id, '') AS turn, {ROLE_RANK_SQL} AS role_rank,
    {STEERED_SQL} AS steered, item_type = 'question_prompt' AS question
  FROM projection_thread_messages WHERE thread_id = ? {filter}
), steers AS (
  SELECT *, role_rank = 0 AND created_at > CASE WHEN steered THEN MIN(created_at) OVER (PARTITION BY turn)
    ELSE MIN(CASE WHEN question THEN created_at END) OVER (PARTITION BY turn) END AS late_steer
  FROM ranked
), keyed AS (
  SELECT message_id,
    CASE WHEN turn IS NULL THEN created_at ELSE MIN(created_at) OVER turn_by_time END AS group_start,
    CASE WHEN turn IS NULL THEN ordinal ELSE FIRST_VALUE(ordinal) OVER turn_by_time END AS group_first,
    CASE WHEN turn IS NULL THEN 'message:' || message_id ELSE 'turn:' || turn END AS group_id,
    CASE WHEN turn IS NULL THEN 0
      WHEN SUM(role_rank = 0) OVER turn_by_time >= 2 OR SUM(late_steer) OVER turn_by_time >= 1 THEN 4
      ELSE role_rank END AS turn_rank
  FROM steers
  WINDOW turn_by_time AS (PARTITION BY turn ORDER BY created_at, ordinal)
)
UPDATE projection_thread_messages AS message
SET group_start = keyed.group_start, group_first = keyed.group_first,
  group_id = keyed.group_id, turn_rank = keyed.turn_rank
FROM keyed
WHERE message.thread_id = ? AND message.message_id = keyed.message_id
  AND (message.group_start, message.group_first, message.group_id, message.turn_rank)
    IS NOT (keyed.group_start, keyed.group_first, keyed.group_id, keyed.turn_rank)"
    )
}

struct OrderInputs {
    turn: Option<String>,
    inputs: String,
    keyed: bool,
}

pub struct ThreadOrder<'a> {
    db: &'a Connection,
    thread: &'a str,
    ids: Vec<&'a str>,
    before: HashMap<&'a str, OrderInputs>,
}

impl<'a> ThreadOrder<'a> {
    pub fn read(
        db: &'a Connection,
        thread: &'a str,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Outcome<ThreadOrder<'a>> {
        let mut order = ThreadOrder::of_new_messages(db, thread, ids);
        order.before = order.inputs()?;
        Ok(order)
    }

    pub fn of_new_messages(
        db: &'a Connection,
        thread: &'a str,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> ThreadOrder<'a> {
        ThreadOrder { db, thread, ids: unique(ids), before: HashMap::new() }
    }

    fn inputs(&self) -> Outcome<HashMap<&'a str, OrderInputs>> {
        let sql = query("threadMessageOrder.readOrderInputs", &[ROLE_RANK_SQL, STEERED_SQL]);
        let mut statement = self.db.prepare_cached(&sql)?;
        let mut found = HashMap::new();
        for id in &self.ids {
            let inputs = statement
                .query_row(columns![self.thread, id], |row| {
                    Ok(OrderInputs {
                        turn: row.get("turn")?,
                        inputs: row.get("inputs")?,
                        keyed: row.get::<_, i64>("keyed")? != 0,
                    })
                })
                .optional()?;
            if let Some(inputs) = inputs {
                found.insert(*id, inputs);
            }
        }
        Ok(found)
    }

    pub fn refresh(&self) -> Outcome<()> {
        let after = self.inputs()?;
        let (mut turns, mut singles): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
        for id in &self.ids {
            let (previous, current) = (self.before.get(id), after.get(id));
            if current.is_some_and(|inputs| inputs.keyed)
                && previous.zip(current).is_some_and(|(old, new)| old.inputs == new.inputs && old.turn == new.turn)
            {
                continue;
            }
            turns.extend(previous.and_then(|inputs| inputs.turn.as_deref()));
            match current {
                Some(OrderInputs { turn: Some(turn), .. }) => turns.push(turn),
                Some(_) => singles.push(id),
                None => {}
            }
        }
        for (column, keys) in [("turn_id", turns), ("message_id", singles)] {
            if keys.is_empty() {
                continue;
            }
            let mut statement = self.db.prepare_cached(&refresh_order_sql(&format!("AND {column} = ?")))?;
            for key in unique(keys) {
                statement.execute(columns![self.thread, key, self.thread])?;
            }
        }
        Ok(())
    }
}

fn unique<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    ids.into_iter().filter(|id| seen.insert(*id)).collect()
}

pub fn refresh_thread(db: &Connection, thread: &str) -> Outcome<usize> {
    Ok(db.prepare_cached(&refresh_order_sql(""))?.execute([thread, thread])?)
}

pub fn previous_shown_message(db: &Connection, thread: &str, message: &str) -> Outcome<Option<String>> {
    let sql = query(
        "deletedThreadMessages.previousShownMessageId",
        &[ORDERED_THREAD_MESSAGES, ORDER_KEY_COLUMNS, ORDER_KEY_COLUMNS, ORDER_KEY_DESC],
    );
    Ok(db.prepare_cached(&sql)?.query_row(columns![thread, message], |row| row.get("message_id")).optional()?)
}

pub fn next_ordinal(db: &Connection, thread: &str) -> Outcome<i64> {
    let sql = query("conversationWriter.appendConversationMessage", &[]);
    Ok(db.prepare_cached(&sql)?.query_row([thread], |row| row.get("ordinal"))?)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTime {
    pub index: usize,
    pub created_at: String,
}

pub fn keep_new_after_stored(db: &Connection, thread: &str, messages: &mut [Value]) -> Outcome<Vec<NewTime>> {
    let newest: Option<String> = db
        .prepare_cached(&query("threadMessageOrder.newestStoredTime", &[]))?
        .query_row([thread], |row| row.get("created_at"))?;
    let newest = newest.map(|text| date_millis(db, &text)).transpose()?.flatten();
    let Some(mut floor) = newest.filter(|newest| *newest > now_millis()) else {
        return Ok(Vec::new());
    };
    let mut stored = db.prepare_cached(&query("threadMessageOrder.keepNewMessagesAfterStored", &[]))?;
    let (mut times, mut unstored) = (Vec::new(), Vec::new());
    for (index, message) in messages.iter().enumerate() {
        let written = text(message, "createdAt").map(|text| date_millis(db, text)).transpose()?.flatten();
        let saved: Option<String> =
            stored.query_row(columns![thread, text(message, "id")], |row| row.get("created_at")).optional()?;
        match (saved, written) {
            (Some(created_at), Some(written)) => {
                if date_millis(db, &created_at)?.ok_or_else(unavailable)? > written {
                    times.push(NewTime { index, created_at });
                }
            }
            (Some(_), None) => return Err(unavailable()),
            (None, Some(written)) => unstored.push((index, written)),
            (None, None) => {}
        }
    }
    unstored.sort_by_key(|(_, written)| *written);
    for (index, written) in unstored {
        if written > floor {
            floor = written;
        } else {
            floor += 1;
            times.push(NewTime { index, created_at: iso_from_millis(floor) });
        }
    }
    for time in &times {
        messages[time.index]["createdAt"] = Value::String(time.created_at.clone());
    }
    Ok(times)
}

fn offset_millis(zone: &str) -> Option<i64> {
    let (sign, digits) = match zone.split_at_checked(1)? {
        ("Z", "") => return Some(0),
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    let digits = digits.replacen(':', "", 1);
    if digits.len() != 4 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (hours, minutes): (i64, i64) = (digits[..2].parse().ok()?, digits[2..].parse().ok()?);
    (hours < 24 && minutes < 60).then_some(sign * (hours * 60 + minutes) * 60_000)
}

fn zoned_millis(text: &str) -> Option<i64> {
    let (local, rest) = text.split_at_checked(19)?;
    let (fraction, zone) = rest.split_at(rest.find(['Z', '+', '-'])?);
    let digits = match fraction.strip_prefix('.') {
        Some(digits) if !digits.is_empty() => digits,
        None if fraction.is_empty() => "",
        _ => return None,
    };
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(millis_from_iso(&format!("{local}.{digits:0<3.3}Z"))? - offset_millis(zone)?)
}

fn date_millis(db: &Connection, text: &str) -> Outcome<Option<i64>> {
    if let Some(millis) = millis_from_iso(text).or_else(|| zoned_millis(text)) {
        return Ok(Some(millis));
    }
    let millis: Option<f64> =
        db.prepare_cached("SELECT openbot_date_millis(?)")?.query_row(columns![text], |row| row.get(0))?;
    Ok(millis.map(|millis| millis as i64))
}
