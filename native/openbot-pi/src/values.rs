use serde_json::{Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Record = Map<String, Value>;

const SAFE_INTEGER_LIMIT: f64 = 9_007_199_254_740_992.0;

pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn filled_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    text(value, key).filter(|found| !found.is_empty())
}

pub fn flag(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

pub fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

pub fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

pub fn number_value(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() < SAFE_INTEGER_LIMIT {
        return Value::from(number as i64);
    }
    Value::from(number)
}

pub fn number_text(number: f64) -> String {
    match number_value(number) {
        Value::Null => "0".to_string(),
        value => value.to_string(),
    }
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

pub fn is_blank(text: &str) -> bool {
    text.chars().all(is_js_space)
}

pub fn utf16_length(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

pub fn first_utf16_units(text: &str, limit: usize) -> &str {
    let mut used = 0;
    for (index, ch) in text.char_indices() {
        used += ch.len_utf16();
        if used > limit {
            return &text[..index];
        }
    }
    text
}

pub fn uuid() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        let seed = now_ms() ^ (u64::from(std::process::id()) << 32);
        bytes[..8].copy_from_slice(&seed.to_be_bytes());
        bytes[8..].copy_from_slice(&COUNTER.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &digits[..8],
        &digits[8..12],
        &digits[12..16],
        &digits[16..20],
        &digits[20..]
    )
}

pub fn parse_json(line: &str) -> Option<Value> {
    serde_json::from_str(line)
        .or_else(|_| serde_json::from_str(&without_lone_surrogates(line)))
        .ok()
}

fn escaped_unit(line: &str, at: usize) -> Option<u16> {
    let escape = line.get(at..at + 6)?.strip_prefix("\\u")?;
    u16::from_str_radix(escape, 16).ok()
}

fn without_lone_surrogates(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = 0;
    while let Some(found) = line[rest..].find('\\') {
        let at = rest + found;
        out.push_str(&line[rest..at]);
        let first = escaped_unit(line, at);
        let pair = matches!(first, Some(0xd800..=0xdbff))
            && matches!(escaped_unit(line, at + 6), Some(0xdc00..=0xdfff));
        let length = match first {
            Some(_) if pair => 12,
            Some(_) => 6,
            None => 1 + line[at + 1..].chars().next().map_or(0, char::len_utf8),
        };
        if matches!(first, Some(0xd800..=0xdfff)) && !pair {
            out.push_str("\\ufffd");
        } else {
            out.push_str(&line[at..at + length]);
        }
        rest = at + length;
    }
    out.push_str(&line[rest..]);
    out
}
