use crate::js_text::{js_number_text, replace_lone_surrogates};
use rusqlite::ToSql;
use rusqlite::types::{ToSqlOutput, Value as SqlValue, ValueRef};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use serde_json::ser::{Formatter, Serializer};
use std::cell::Cell;
use std::io::{self, Write};

const HALF_MARK: char = '\u{10ffff}';
const PLAIN_MARK: &str = "\u{10ffff}\u{f000}";
const PLAIN_MARK_END: char = '\u{f000}';
const REPLACEMENT: char = '\u{fffd}';
const FIRST_HALF: u32 = 0xD800;
const LAST_HALF: u32 = 0xDFFF;
const STAND_IN_OFFSET: u32 = 0x800;
const MAX_DEPTH: usize = 2_000;

thread_local! {
    static HAS_MARKS: Cell<bool> = const { Cell::new(false) };
}

struct JsNumbers;

impl Formatter for JsNumbers {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(js_number_text(value).as_bytes())
    }
}

pub fn forget_marks() {
    HAS_MARKS.set(false);
}

fn marked_half(hex: &str) -> String {
    HAS_MARKS.set(true);
    let stand_in = u32::from_str_radix(hex, 16).ok().and_then(|unit| char::from_u32(unit + STAND_IN_OFFSET));
    String::from_iter([HALF_MARK, stand_in.unwrap_or(REPLACEMENT)])
}

fn half_of(stand_in: char) -> Option<u32> {
    let unit = u32::from(stand_in).checked_sub(STAND_IN_OFFSET)?;
    (FIRST_HALF..=LAST_HALF).contains(&unit).then_some(unit)
}

fn change_marks(text: String, plain_end: Option<char>, change: impl Fn(u32) -> String) -> String {
    if !HAS_MARKS.get() || !text.contains(HALF_MARK) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut after_mark = false;
    for character in text.chars() {
        match half_of(character).filter(|_| after_mark) {
            Some(unit) => {
                out.pop();
                out.push_str(&change(unit));
            }
            None if after_mark && character == PLAIN_MARK_END => out.extend(plain_end),
            None => out.push(character),
        }
        after_mark = character == HALF_MARK;
    }
    out
}

fn depth(text: &str) -> usize {
    let (mut open, mut deepest, mut quoted, mut escaped) = (0_usize, 0, false, false);
    for byte in text.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = quoted,
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => {
                open += 1;
                deepest = deepest.max(open);
            }
            b']' | b'}' if !quoted => open = open.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

fn parse_unusual<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    if text.contains(HALF_MARK) {
        HAS_MARKS.set(true);
    }
    let text = replace_lone_surrogates(&text.replace(HALF_MARK, PLAIN_MARK), marked_half);
    let mut reader = serde_json::Deserializer::from_str(&text);
    if depth(&text) <= MAX_DEPTH {
        reader.disable_recursion_limit();
    }
    let value = T::deserialize(&mut reader)?;
    reader.end()?;
    Ok(value)
}

pub fn parse<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    if text.contains(HALF_MARK) {
        return parse_unusual(text);
    }
    serde_json::from_str(text).or_else(|_| parse_unusual(text))
}

pub fn with_halves(text: String) -> String {
    change_marks(text, None, |unit| format!("\\u{unit:04x}"))
}

pub fn well_formed(text: String) -> String {
    change_marks(text, None, |_| REPLACEMENT.to_string())
}

fn without_halves(text: String) -> String {
    change_marks(text, Some(PLAIN_MARK_END), |_| REPLACEMENT.to_string())
}

fn change_texts(value: Value, change: fn(String) -> String) -> Value {
    if !HAS_MARKS.get() {
        return value;
    }
    match value {
        Value::String(text) => Value::String(change(text)),
        Value::Array(items) => items.into_iter().map(|item| change_texts(item, change)).collect(),
        Value::Object(fields) => {
            fields.into_iter().map(|(key, field)| (change(key), change_texts(field, change))).collect()
        }
        other => other,
    }
}

pub fn repaired(value: Value) -> Value {
    change_texts(value, without_halves)
}

fn changed_input<'de, T: DeserializeOwned, D: Deserializer<'de>>(
    input: D,
    change: fn(String) -> String,
) -> Result<T, D::Error> {
    if !HAS_MARKS.get() {
        return T::deserialize(input);
    }
    serde_json::from_value(change_texts(Value::deserialize(input)?, change)).map_err(serde::de::Error::custom)
}

pub fn repaired_input<'de, T: DeserializeOwned, D: Deserializer<'de>>(input: D) -> Result<T, D::Error> {
    changed_input(input, without_halves)
}

pub fn plain_input<'de, T: DeserializeOwned, D: Deserializer<'de>>(input: D) -> Result<T, D::Error> {
    changed_input(input, well_formed)
}

#[derive(PartialEq)]
pub struct JsonText(String);

impl JsonText {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl ToSql for JsonText {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(if HAS_MARKS.get() {
            ToSqlOutput::Owned(SqlValue::Text(self.0.clone()))
        } else {
            ToSqlOutput::Borrowed(ValueRef::Text(self.0.as_bytes()))
        })
    }
}

pub fn marked_text(value: &impl Serialize) -> serde_json::Result<String> {
    let mut bytes = Vec::new();
    value.serialize(&mut Serializer::with_formatter(&mut bytes, JsNumbers))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn plain_text(value: &impl Serialize) -> serde_json::Result<JsonText> {
    marked_text(value).map(JsonText)
}

pub fn text(value: &impl Serialize) -> serde_json::Result<JsonText> {
    marked_text(value).map(|text| JsonText(with_halves(text)))
}

pub struct Column<'a, T: ?Sized>(pub &'a T);

impl<T: ToSql + ?Sized> ToSql for Column<'_, T> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self.0.to_sql()? {
            ToSqlOutput::Borrowed(ValueRef::Text(bytes)) if HAS_MARKS.get() => {
                ToSqlOutput::Owned(SqlValue::Text(well_formed(String::from_utf8_lossy(bytes).into_owned())))
            }
            value => value,
        })
    }
}

macro_rules! columns {
    ($($value:expr),* $(,)?) => {
        [$(&$crate::js_json::Column(&$value) as &dyn rusqlite::ToSql),*].as_slice()
    };
}

pub(crate) use columns;
