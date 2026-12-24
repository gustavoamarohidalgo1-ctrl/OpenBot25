use crate::failure::Outcome;
use crate::reading::json::Record;
use rusqlite::{Connection, FromSql};

fn answer<T: FromSql>(db: &Connection, rule: &str, value: &str) -> Outcome<T> {
    Ok(db.prepare_cached(&format!("SELECT {rule}(?) AS answer"))?.query_row([value], |row| row.get("answer"))?)
}

fn follows(db: &Connection, rule: &str, value: &str) -> Outcome<bool> {
    Ok(answer::<f64>(db, rule, value)? == 1.0)
}

pub fn date_millis(db: &Connection, text: &str) -> Outcome<Option<i64>> {
    Ok(answer::<Option<f64>>(db, "openbot_date_millis", text)?.map(|millis| millis as i64))
}

pub fn has_valid_blocks(db: &Connection, message: &Record<'_>) -> Outcome<bool> {
    let reactions = message.get("reactions").and_then(|list| list.items()).unwrap_or_default();
    let others = reactions.iter().filter_map(|reaction| reaction.record()?.text("emoji"));
    for emoji in message.text("reaction").into_iter().chain(others) {
        if !follows(db, "openbot_is_message_reaction", &emoji)? {
            return Ok(false);
        }
    }
    message.get("uiBlock").map_or(Ok(true), |block| follows(db, "openbot_is_ui_block", block.get()))
}
