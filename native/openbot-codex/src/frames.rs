use serde_json::{Deserializer, Value};

const DEEPEST_FRAME: usize = 512;
const REPLACEMENT_ESCAPE: &[u8] = b"\\ufffd";
const ESCAPE_BYTES: usize = 6;

pub fn to_line(value: &Value) -> String {
    let mut line = value.to_string();
    for (separator, escape) in [('\u{2028}', "\\u2028"), ('\u{2029}', "\\u2029")] {
        if line.contains(separator) {
            line = line.replace(separator, escape);
        }
    }
    line.push('\n');
    line
}

pub fn read(line: &[u8]) -> Option<Value> {
    serde_json::from_slice(line)
        .ok()
        .or_else(|| read_unusual(line))
}

fn read_unusual(line: &[u8]) -> Option<Value> {
    if depth(line) > DEEPEST_FRAME {
        return None;
    }
    let line = without_half_characters(line);
    let mut reader = Deserializer::from_slice(&line);
    reader.disable_recursion_limit();
    reader.into_iter().next()?.ok()
}

fn depth(line: &[u8]) -> usize {
    let (mut deepest, mut open) = (0usize, 0usize);
    let mut in_text = false;
    let mut bytes = line.iter();
    while let Some(byte) = bytes.next() {
        match byte {
            b'"' => in_text = !in_text,
            b'\\' if in_text => {
                bytes.next();
            }
            b'[' | b'{' if !in_text => {
                open += 1;
                deepest = deepest.max(open);
            }
            b']' | b'}' if !in_text => open = open.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

fn without_half_characters(line: &[u8]) -> Vec<u8> {
    let mut whole = Vec::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.iter().position(|byte| *byte == b'\\') {
        whole.extend_from_slice(&rest[..start]);
        rest = &rest[start..];
        let used = match (escaped_unit(rest), rest.get(ESCAPE_BYTES..)) {
            (Some(0xd800..=0xdbff), Some(next))
                if matches!(escaped_unit(next), Some(0xdc00..=0xdfff)) =>
            {
                2 * ESCAPE_BYTES
            }
            (Some(0xd800..=0xdfff), _) => {
                whole.extend_from_slice(REPLACEMENT_ESCAPE);
                rest = &rest[ESCAPE_BYTES..];
                continue;
            }
            _ => rest.len().min(2),
        };
        whole.extend_from_slice(&rest[..used]);
        rest = &rest[used..];
    }
    whole.extend_from_slice(rest);
    whole
}

fn escaped_unit(escape: &[u8]) -> Option<u16> {
    let digits = escape.strip_prefix(b"\\u")?.get(..4)?;
    u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
}
