use crate::js_text::is_js_space;
use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value;
use rusqlite::{Connection, Result};

fn collapse_whitespace(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut in_run = false;
    for character in text.chars() {
        if is_js_space(character) {
            if !in_run {
                result.push(' ');
            }
            in_run = true;
        } else {
            result.push(character);
            in_run = false;
        }
    }
    result
}

fn register_text(connection: &Connection, name: &str, change: fn(&str) -> String) -> Result<()> {
    connection.create_scalar_function(
        name,
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        move |context| {
            Ok(match Value::from(context.get_raw(0)) {
                Value::Text(text) => Value::Text(change(&text)),
                other => other,
            })
        },
    )
}

pub fn register(connection: &Connection) -> Result<()> {
    register_text(connection, "openbot_collapse_whitespace", collapse_whitespace)?;
    register_text(connection, "openbot_lowercase", str::to_lowercase)
}
