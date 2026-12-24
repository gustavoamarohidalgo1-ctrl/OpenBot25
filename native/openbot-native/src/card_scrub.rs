use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const HIDDEN_SECURITY_CODE: &str = "\u{2022}\u{2022}\u{2022}";

struct DocumentSecret<'a> {
    value: &'a str,
    kind: &'a str,
}

fn is_card_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{feff}' | '.' | '-')
}

fn prev_char(text: &str, byte_index: usize) -> Option<char> {
    text[..byte_index].chars().next_back()
}

fn next_char(text: &str, byte_index: usize) -> Option<char> {
    text[byte_index..].chars().next()
}

fn scrub_card_number(text: &str, digits: &str) -> String {
    let digit_bytes = digits.as_bytes();
    if digit_bytes.len() < 12 {
        return text.to_string();
    }
    let replacement = format!("\u{2022}\u{2022}\u{2022}\u{2022} {}", &digits[digits.len() - 4..]);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let bytes = text.as_bytes();

    while cursor < text.len() {
        if bytes[cursor] == digit_bytes[0]
            && !prev_char(text, cursor).is_some_and(|ch| ch.is_ascii_digit())
        {
            let mut matched_end = cursor + 1;
            let mut digit_idx = 1usize;
            while digit_idx < digit_bytes.len() && matched_end < text.len() {
                while let Some(ch) = next_char(text, matched_end) {
                    if is_card_separator(ch) {
                        matched_end += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if matched_end < text.len() && bytes[matched_end] == digit_bytes[digit_idx] {
                    matched_end += 1;
                    digit_idx += 1;
                } else {
                    break;
                }
            }
            if digit_idx == digit_bytes.len()
                && !next_char(text, matched_end).is_some_and(|ch| ch.is_ascii_digit())
            {
                out.push_str(&replacement);
                cursor = matched_end;
                continue;
            }
        }
        let ch = next_char(text, cursor).unwrap();
        out.push(ch);
        cursor += ch.len_utf8();
    }

    out
}

fn scrub_bounded(text: &str, needle: &str, is_boundary_char: fn(char) -> bool) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find(needle) {
        let start = cursor + offset;
        let end = start + needle.len();
        let blocked_before = prev_char(text, start).is_some_and(is_boundary_char);
        let blocked_after = next_char(text, end).is_some_and(is_boundary_char);
        if !blocked_before && !blocked_after {
            out.push_str(&text[cursor..start]);
            out.push_str(HIDDEN_SECURITY_CODE);
            cursor = end;
        } else {
            let step = next_char(text, start).map_or(1, char::len_utf8);
            out.push_str(&text[cursor..start + step]);
            cursor = start + step;
        }
    }
    out.push_str(&text[cursor..]);
    out
}

fn is_ascii_digit_char(ch: char) -> bool {
    ch.is_ascii_digit()
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric()
}

fn scrub_text(text: &str, numbers: &[&str], document_values: &[DocumentSecret<'_>]) -> String {
    let mut result = text.to_string();
    for digits in numbers {
        result = scrub_card_number(&result, digits);
    }
    for secret in document_values {
        result = match secret.kind {
            "digits" => scrub_bounded(&result, secret.value, is_ascii_digit_char),
            "word" => scrub_bounded(&result, secret.value, is_word_char),
            _ => result.replace(secret.value, HIDDEN_SECURITY_CODE),
        };
    }
    result
}

fn scrub_value(value: &Value, numbers: &[&str], document_values: &[DocumentSecret<'_>]) -> Value {
    match value {
        Value::String(text) => Value::String(scrub_text(text, numbers, document_values)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| scrub_value(item, numbers, document_values))
                .collect(),
        ),
        Value::Object(record) => {
            let mut out = Map::with_capacity(record.len());
            for (key, item) in record {
                out.insert(key.clone(), scrub_value(item, numbers, document_values));
            }
            Value::Object(out)
        }
        _ => value.clone(),
    }
}

fn parse_spec<'a>(request: &'a Value) -> Option<(Vec<&'a str>, Vec<DocumentSecret<'a>>)> {
    let numbers: Vec<&str> = request
        .get("numbers")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    let document_values: Vec<DocumentSecret<'_>> = request
        .get("documentValues")?
        .as_array()?
        .iter()
        .map(|entry| {
            let obj = entry.as_object()?;
            Some(DocumentSecret {
                value: obj.get("value")?.as_str()?,
                kind: obj.get("kind")?.as_str()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((numbers, document_values))
}

fn handle(request: &Value) -> Option<Value> {
    let (numbers, document_values) = parse_spec(request)?;
    match request.get("op")?.as_str()? {
        "scrubText" => {
            let text = request.get("text")?.as_str()?;
            Some(json!({ "text": scrub_text(text, &numbers, &document_values) }))
        }
        "scrubValue" => {
            let value = request.get("value")?;
            Some(json!({ "value": scrub_value(value, &numbers, &document_values) }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_card_scrub_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_grouped_card_numbers_keeping_last_four() {
        for form in [
            "4242424242424242",
            "4242 4242 4242 4242",
            "4242-4242-4242-4242",
            "4242.4242.4242.4242",
        ] {
            let res = handle(&json!({
                "op": "scrubText",
                "text": format!("Card {form} saved"),
                "numbers": ["4242424242424242"],
                "documentValues": []
            }))
            .expect("scrubText");
            assert_eq!(res["text"], "Card •••• 4242 saved");
        }
    }

    #[test]
    fn scrubs_digits_and_short_words_only_on_boundaries() {
        let res = handle(&json!({
            "op": "scrubText",
            "text": "CVC 737, order 17370, key a1, see a12 and ba1",
            "numbers": [],
            "documentValues": [
                { "value": "737", "kind": "digits" },
                { "value": "a1", "kind": "word" }
            ]
        }))
        .expect("scrubText");
        assert_eq!(res["text"], "CVC •••, order 17370, key •••, see a12 and ba1");
    }

    #[test]
    fn scrubs_nested_snapshot_strings_and_preserves_numbers() {
        let res = handle(&json!({
            "op": "scrubValue",
            "value": {
                "revision": 737,
                "text": "Card 4242 4242 4242 4242 CVC 737",
                "elements": [{ "value": "737" }]
            },
            "numbers": ["4242424242424242"],
            "documentValues": [{ "value": "737", "kind": "digits" }]
        }))
        .expect("scrubValue");
        assert_eq!(res["value"]["revision"], 737);
        assert_eq!(res["value"]["text"], "Card •••• 4242 CVC •••");
        assert_eq!(res["value"]["elements"][0]["value"], "•••");
    }
}
