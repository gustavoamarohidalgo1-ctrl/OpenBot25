use crate::clock::millis_from_iso;
use crate::failure::Outcome;
use crate::reading::contracts;
use rusqlite::Connection;

pub fn date_millis(db: &Connection, text: &str) -> Outcome<Option<i64>> {
    match millis_from_iso(text) {
        Some(millis) => Ok(Some(millis)),
        None => contracts::date_millis(db, text),
    }
}
