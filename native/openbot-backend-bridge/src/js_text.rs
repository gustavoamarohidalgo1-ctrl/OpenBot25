use serde_json::{Map, Value};
use std::cmp::Ordering;

pub fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

pub fn js_trim_start(text: &str) -> &str {
    text.trim_start_matches(is_js_space)
}

pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

pub fn utf16_slice(text: &str, start: usize, end: usize) -> String {
    let mut at = 0;
    let mut out = String::new();
    for ch in text.chars() {
        let next = at + ch.len_utf16();
        if at >= start && next <= end {
            out.push(ch);
        }
        if next >= end {
            break;
        }
        at = next;
    }
    out
}

pub fn utf16_compare(left: &str, right: &str) -> Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

pub fn js_number_text(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let shortest = format!("{:e}", value.abs());
    let (mantissa, exponent) = shortest.split_once('e').unwrap_or((&shortest, "0"));
    let digits: String = mantissa.chars().filter(|ch| *ch != '.').collect();
    let point = exponent.parse::<i32>().unwrap_or(0) + 1;
    let count = digits.len() as i32;
    let body = if count <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - count) as usize))
    } else if 0 < point && point <= 21 {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let power = point - 1;
        let mark = if power < 0 { "-" } else { "+" };
        let tail = if count == 1 {
            String::new()
        } else {
            format!(".{}", &digits[1..])
        };
        format!("{}{tail}e{mark}{}", &digits[..1], power.abs())
    };
    format!("{sign}{body}")
}

pub fn number_value(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        return Value::from(value as i64);
    }
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

pub fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|item| item != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

pub fn input_fields(request: &Value) -> Result<&Map<String, Value>, String> {
    request
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(|| "missingInput".to_string())
}

pub fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("invalidField:{key}"))
}

pub fn optional_text<'a>(
    input: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(format!("invalidField:{key}")),
    }
}

pub fn number_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("invalidField:{key}"))
}

pub fn flag_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("invalidField:{key}"))
}

pub fn list_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a [Value], String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("invalidField:{key}"))
}

pub fn record_field<'a>(
    input: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Map<String, Value>, String> {
    input
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| format!("invalidField:{key}"))
}

pub fn reply(value: Value) -> Value {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Value::Object(result)
}

fn surrogate_escape(bytes: &[u8], at: usize, kinds: &[u8]) -> bool {
    bytes.get(at..at + 6).is_some_and(|unit| {
        unit.starts_with(b"\\u")
            && unit[2].eq_ignore_ascii_case(&b'd')
            && kinds.contains(&unit[3].to_ascii_lowercase())
    })
}

pub fn replace_lone_surrogates(text: &str, change: impl Fn(&str) -> String) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut at, mut kept) = (0, 0);
    while let Some(offset) = text.get(at..).and_then(|rest| rest.find('\\')) {
        at += offset;
        let high = surrogate_escape(bytes, at, b"89ab");
        if high && surrogate_escape(bytes, at + 6, b"cdef") {
            at += 12;
        } else if high || surrogate_escape(bytes, at, b"cdef") {
            out.push_str(&text[kept..at]);
            out.push_str(&change(&text[at + 2..at + 6]));
            at += 6;
            kept = at;
        } else {
            at += 2;
        }
    }
    out.push_str(&text[kept..]);
    out
}

pub fn without_lone_surrogates(text: &str) -> String {
    replace_lone_surrogates(text, |_| "\\ufffd".to_string())
}

pub fn stored_json(text: &str) -> serde_json::Result<Value> {
    serde_json::from_str(text).or_else(|_| {
        serde_json::from_str(&replace_lone_surrogates(text, |_| "\\ufffd".to_string()))
    })
}
