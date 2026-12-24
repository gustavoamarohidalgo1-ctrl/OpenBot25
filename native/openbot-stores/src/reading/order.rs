use crate::catalog::query;
use crate::failure::Outcome;
use crate::reading::unavailable;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use serde::{Deserialize, Serialize};

pub const KEYS: &str = "group_start, group_first, group_id, turn_rank, created_at, ordinal, message_id";
pub const KEYS_DESC: &str = "group_start DESC, group_first DESC, group_id DESC, turn_rank DESC, created_at DESC, ordinal DESC, message_id DESC";

pub fn source() -> String {
    query("conversationQueries.orderedThreadMessages", &[])
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderKey {
    pub group_start: String,
    pub group_first: i64,
    pub group_id: String,
    pub turn_rank: i64,
    pub created_at: String,
    pub ordinal: i64,
    pub message_id: String,
}

impl OrderKey {
    pub fn from_row(row: &Row<'_>) -> rusqlite::Result<OrderKey> {
        Ok(OrderKey {
            group_start: row.get("group_start")?,
            group_first: row.get("group_first")?,
            group_id: row.get("group_id")?,
            turn_rank: row.get("turn_rank")?,
            created_at: row.get("created_at")?,
            ordinal: row.get("ordinal")?,
            message_id: row.get("message_id")?,
        })
    }

    pub fn values(&self) -> [SqlValue; 7] {
        [
            SqlValue::Text(self.group_start.clone()),
            SqlValue::Integer(self.group_first),
            SqlValue::Text(self.group_id.clone()),
            SqlValue::Integer(self.turn_rank),
            SqlValue::Text(self.created_at.clone()),
            SqlValue::Integer(self.ordinal),
            SqlValue::Text(self.message_id.clone()),
        ]
    }
}

pub fn bound(texts: &[&str], key: &OrderKey, limit: Option<usize>) -> Vec<SqlValue> {
    texts
        .iter()
        .map(|text| SqlValue::Text(text.to_string()))
        .chain(key.values())
        .chain(limit.map(|limit| SqlValue::Integer(limit as i64)))
        .collect()
}

pub fn keys(db: &Connection, sql: &str, values: Vec<SqlValue>) -> Outcome<Vec<OrderKey>> {
    let mut statement = db.prepare_cached(sql)?;
    let rows = statement.query_map(params_from_iter(values), OrderKey::from_row)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn key_of(db: &Connection, thread_id: &str, message_id: &str) -> Outcome<Option<OrderKey>> {
    let sql = query("conversationQueries.messageOrderRow", &[&source(), KEYS]);
    Ok(db.prepare_cached(&sql)?.query_row([thread_id, message_id], OrderKey::from_row).optional()?)
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    version: u8,
    #[serde(flatten)]
    key: OrderKey,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldCursor {
    version: f64,
    created_at: String,
    ordinal: f64,
    message_id: String,
}

pub fn encoded(key: &OrderKey) -> Outcome<String> {
    Ok(base64url(serde_json::to_string(&Cursor { version: 2, key: key.clone() })?.as_bytes()))
}

pub fn decoded(db: &Connection, thread_id: &str, cursor: &str) -> Outcome<OrderKey> {
    let bytes = bytes_of_base64url(cursor).ok_or_else(unavailable)?;
    let text = String::from_utf8_lossy(&bytes);
    if let Ok(Cursor { version, key }) = serde_json::from_str(&text)
        && version == 2
    {
        return Ok(key);
    }
    let old: OldCursor = serde_json::from_str(&text).map_err(|_| unavailable())?;
    if old.version != 1.0 || old.ordinal.fract() != 0.0 {
        return Err(unavailable());
    }
    let sql = query("conversationQueries.pageCursor", &[&source()]);
    let group = db
        .prepare_cached(&sql)?
        .query_row([thread_id, &old.message_id], |row| {
            Ok((row.get("group_start")?, row.get("group_first")?, row.get("group_id")?, row.get("turn_rank")?))
        })
        .optional()?;
    let ordinal = old.ordinal as i64;
    let (group_start, group_first, group_id, turn_rank) =
        group.unwrap_or_else(|| (old.created_at.clone(), ordinal, format!("message:{}", old.message_id), 0));
    Ok(OrderKey {
        group_start,
        group_first,
        group_id,
        turn_rank,
        created_at: old.created_at,
        ordinal,
        message_id: old.message_id,
    })
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn base64url(data: &[u8]) -> String {
    data.chunks(3)
        .flat_map(|chunk| {
            let bits = chunk.iter().enumerate().fold(0_u32, |bits, (at, byte)| bits | u32::from(*byte) << (16 - 8 * at));
            (0..=chunk.len()).map(move |at| char::from(ALPHABET[(bits >> (18 - 6 * at)) as usize & 63]))
        })
        .collect()
}

pub fn bytes_of_base64url(text: &str) -> Option<Vec<u8>> {
    let (mut bits, mut count, mut out) = (0_u32, 0, Vec::new());
    for byte in text.bytes().filter(|byte| !byte.is_ascii_whitespace() && *byte != b'=') {
        let plain = match byte {
            b'+' => b'-',
            b'/' => b'_',
            other => other,
        };
        bits = bits << 6 | ALPHABET.iter().position(|known| *known == plain)? as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}
