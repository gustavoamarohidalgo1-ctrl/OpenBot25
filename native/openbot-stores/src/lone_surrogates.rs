use serde_json::Value;

fn surrogate_escape(bytes: &[u8], at: usize, kinds: &[u8]) -> bool {
    bytes.get(at..at + 6).is_some_and(|unit| {
        unit.starts_with(b"\\u") && unit[2].eq_ignore_ascii_case(&b'd') && kinds.contains(&unit[3].to_ascii_lowercase())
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
    serde_json::from_str(text).or_else(|_| serde_json::from_str(&without_lone_surrogates(text)))
}
