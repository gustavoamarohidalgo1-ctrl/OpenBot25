use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

const DESCRIPTION_MAX_UTF16: usize = 1024;

#[derive(Clone)]
enum YamlValue {
    Str(String),
    NonStr,
}

enum Parsed {
    Record {
        description: Option<YamlValue>,
        name: Option<YamlValue>,
    },
    NotRecord,
    Uncertain,
}

enum ParsedValue {
    Value(YamlValue),
    Uncertain,
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

fn extract_frontmatter(text: &str) -> Option<String> {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = stripped
        .strip_prefix("---\r\n")
        .or_else(|| stripped.strip_prefix("---\n"))?;
    let bytes = rest.as_bytes();
    let mut search_from = 0usize;
    while search_from + 4 <= bytes.len() {
        let found = find_subslice(&bytes[search_from..], b"\n---")?;
        let at = search_from + found;
        let after = at + 4;
        let closing_ok = after >= bytes.len()
            || bytes[after] == b'\n'
            || (bytes[after] == b'\r' && after + 1 < bytes.len() && bytes[after + 1] == b'\n');
        if closing_ok {
            let mut capture_end = at;
            if capture_end > 0 && bytes[capture_end - 1] == b'\r' {
                capture_end -= 1;
            }
            return Some(rest[..capture_end].to_string());
        }
        search_from = at + 1;
    }
    None
}

fn indent_of(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b' ').count()
}

fn has_tab_indent(line: &str) -> bool {
    line.bytes()
        .take_while(|byte| *byte == b' ' || *byte == b'\t')
        .any(|byte| byte == b'\t')
}

fn strip_comment(value: &str) -> &str {
    let bytes = value.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'#' && (index == 0 || bytes[index - 1] == b' ' || bytes[index - 1] == b'\t') {
            return value[..index].trim_end();
        }
        index += 1;
    }
    value.trim_end()
}

fn classify_plain(value: &str) -> ParsedValue {
    let lowered = value.to_ascii_lowercase();
    if matches!(lowered.as_str(), "null" | "~" | "") || value == "Null" || value == "NULL" {
        return ParsedValue::Value(YamlValue::NonStr);
    }
    if matches!(value, "true" | "True" | "TRUE" | "false" | "False" | "FALSE") {
        return ParsedValue::Value(YamlValue::NonStr);
    }
    if value.contains('_')
        && value
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_digit() || ch == '-' || ch == '+')
    {
        return ParsedValue::Uncertain;
    }
    let numeric_start = value.chars().next().is_some_and(|ch| ch.is_ascii_digit());
    let signed_start = (value.starts_with('-') || value.starts_with('+'))
        && value
            .chars()
            .nth(1)
            .is_some_and(|ch| ch.is_ascii_digit() || ch == '.');
    if numeric_start || signed_start {
        let unsigned = value.trim_start_matches(['-', '+']);
        if let Some(hex) = unsigned.strip_prefix("0x")
            && !hex.is_empty()
            && hex.chars().all(|ch| ch.is_ascii_hexdigit())
        {
            return ParsedValue::Value(YamlValue::NonStr);
        }
        if let Some(oct) = unsigned.strip_prefix("0o")
            && !oct.is_empty()
            && oct.chars().all(|ch| ('0'..='7').contains(&ch))
        {
            return ParsedValue::Value(YamlValue::NonStr);
        }
        if matches!(unsigned, ".inf" | ".Inf" | ".INF") || unsigned.parse::<f64>().is_ok() {
            return ParsedValue::Value(YamlValue::NonStr);
        }
    }
    ParsedValue::Value(YamlValue::Str(value.to_string()))
}

fn fold_lines(segments: &[String]) -> String {
    let mut result = String::new();
    let mut previous_empty = true;
    for segment in segments {
        if segment.is_empty() {
            result.push('\n');
            previous_empty = true;
        } else {
            if !result.is_empty() && !previous_empty {
                result.push(' ');
            }
            result.push_str(segment);
            previous_empty = false;
        }
    }
    result
}

struct Lines<'a> {
    lines: Vec<&'a str>,
    index: usize,
}

impl<'a> Lines<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.lines.get(self.index).copied()
    }
    fn next_line(&mut self) -> Option<&'a str> {
        let line = self.lines.get(self.index).copied();
        if line.is_some() {
            self.index += 1;
        }
        line
    }
}

fn parse_block_scalar(lines: &mut Lines, header: &str, key_indent: usize) -> ParsedValue {
    let style = header.chars().next().unwrap_or('|');
    let mut chomping = ' ';
    let mut explicit_indent: Option<usize> = None;
    for ch in header[1..].chars() {
        match ch {
            '+' | '-' => chomping = ch,
            '1'..='9' => explicit_indent = Some(ch as usize - '0' as usize),
            ' ' | '\t' | '#' => break,
            _ => return ParsedValue::Uncertain,
        }
    }
    let tail = header[1..].trim_start_matches(['+', '-', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
    if !tail.is_empty() && !tail.starts_with('#') {
        return ParsedValue::Uncertain;
    }
    let mut collected: Vec<(usize, String)> = Vec::new();
    let mut block_indent = explicit_indent.map(|extra| key_indent + extra);
    while let Some(line) = lines.peek() {
        if line.trim().is_empty() {
            collected.push((usize::MAX, String::new()));
            lines.next_line();
            continue;
        }
        if has_tab_indent(line) {
            return ParsedValue::Uncertain;
        }
        let indent = indent_of(line);
        let current = *block_indent.get_or_insert(indent);
        if indent < current {
            break;
        }
        collected.push((indent, line[current.min(line.len())..].to_string()));
        lines.next_line();
    }
    let mut trailing_blanks = 0usize;
    while matches!(collected.last(), Some((indent, _)) if *indent == usize::MAX) {
        collected.pop();
        trailing_blanks += 1;
    }
    if collected.is_empty() {
        return ParsedValue::Value(YamlValue::Str(String::new()));
    }
    let body = if style == '|' {
        let mut text = String::new();
        for (position, (_, content)) in collected.iter().enumerate() {
            if position > 0 {
                text.push('\n');
            }
            text.push_str(content);
        }
        text
    } else {
        let mut text = String::new();
        let mut previous_empty = true;
        let mut previous_more_indented = false;
        for (indent, content) in &collected {
            if content.is_empty() {
                text.push('\n');
                previous_empty = true;
                previous_more_indented = false;
                continue;
            }
            let base = block_indent.unwrap_or(0);
            let more_indented = *indent > base;
            if !text.is_empty() && !previous_empty {
                text.push(if more_indented || previous_more_indented {
                    '\n'
                } else {
                    ' '
                });
            }
            text.push_str(content);
            previous_empty = false;
            previous_more_indented = more_indented;
        }
        text
    };
    let mut result = body;
    match chomping {
        '-' => {}
        '+' => {
            result.push('\n');
            for _ in 0..trailing_blanks {
                result.push('\n');
            }
        }
        _ => result.push('\n'),
    }
    ParsedValue::Value(YamlValue::Str(result))
}

fn parse_single_quoted(value: &str) -> ParsedValue {
    let chars: Vec<char> = value[1..].chars().collect();
    let mut result = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '\'' {
            if index + 1 < chars.len() && chars[index + 1] == '\'' {
                result.push('\'');
                index += 2;
                continue;
            }
            let rest: String = chars[index + 1..].iter().collect();
            let rest = rest.trim_start();
            if rest.is_empty() || rest.starts_with('#') {
                return ParsedValue::Value(YamlValue::Str(result));
            }
            return ParsedValue::Uncertain;
        }
        result.push(chars[index]);
        index += 1;
    }
    ParsedValue::Uncertain
}

fn take_hex(chars: &mut std::iter::Peekable<std::str::Chars>, count: usize) -> Option<u32> {
    let mut value: u32 = 0;
    for _ in 0..count {
        let digit = chars.next()?.to_digit(16)?;
        value = value * 16 + digit;
    }
    Some(value)
}

fn parse_double_quoted(value: &str) -> ParsedValue {
    let mut result = String::new();
    let mut chars = value[1..].chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                let rest: String = chars.collect();
                let rest = rest.trim_start();
                if rest.is_empty() || rest.starts_with('#') {
                    return ParsedValue::Value(YamlValue::Str(result));
                }
                return ParsedValue::Uncertain;
            }
            '\\' => {
                let Some(escaped) = chars.next() else {
                    return ParsedValue::Uncertain;
                };
                match escaped {
                    'n' => result.push('\n'),
                    't' => result.push('\t'),
                    'r' => result.push('\r'),
                    '0' => result.push('\0'),
                    'a' => result.push('\u{7}'),
                    'b' => result.push('\u{8}'),
                    'v' => result.push('\u{b}'),
                    'f' => result.push('\u{c}'),
                    'e' => result.push('\u{1b}'),
                    '"' => result.push('"'),
                    '\\' => result.push('\\'),
                    '/' => result.push('/'),
                    ' ' => result.push(' '),
                    '_' => result.push('\u{a0}'),
                    'N' => result.push('\u{85}'),
                    'L' => result.push('\u{2028}'),
                    'P' => result.push('\u{2029}'),
                    'x' => match take_hex(&mut chars, 2) {
                        Some(code) => result.push(char::from_u32(code).unwrap_or('\u{fffd}')),
                        None => return ParsedValue::Uncertain,
                    },
                    'u' => match take_hex(&mut chars, 4) {
                        Some(code) => result.push(char::from_u32(code).unwrap_or('\u{fffd}')),
                        None => return ParsedValue::Uncertain,
                    },
                    'U' => match take_hex(&mut chars, 8) {
                        Some(code) => result.push(char::from_u32(code).unwrap_or('\u{fffd}')),
                        None => return ParsedValue::Uncertain,
                    },
                    _ => return ParsedValue::Uncertain,
                }
            }
            _ => result.push(ch),
        }
    }
    ParsedValue::Uncertain
}

fn flow_balanced(value: &str) -> bool {
    let mut depth: i64 = 0;
    let mut quote: Option<char> = None;
    let mut previous = '\0';
    for ch in value.chars() {
        match quote {
            Some(q) => {
                if ch == q && previous != '\\' {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                _ => {}
            },
        }
        previous = ch;
    }
    depth == 0 && quote.is_none()
}

fn skip_nested(lines: &mut Lines, key_indent: usize) {
    while let Some(line) = lines.peek() {
        if line.trim().is_empty() || indent_of(line) > key_indent {
            lines.next_line();
            continue;
        }
        break;
    }
}

fn parse_plain(lines: &mut Lines, first: &str, key_indent: usize) -> ParsedValue {
    let first_trimmed = strip_comment(first).trim();
    if first_trimmed.contains(": ") || first_trimmed.ends_with(':') {
        return ParsedValue::Uncertain;
    }
    let mut segments: Vec<String> = vec![first_trimmed.to_string()];
    loop {
        let saved = lines.index;
        let mut blank_count = 0usize;
        while matches!(lines.peek(), Some(line) if line.trim().is_empty()) {
            lines.next_line();
            blank_count += 1;
        }
        let Some(line) = lines.peek() else {
            lines.index = saved;
            break;
        };
        if has_tab_indent(line) {
            return ParsedValue::Uncertain;
        }
        if indent_of(line) <= key_indent {
            lines.index = saved;
            break;
        }
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            lines.next_line();
            continue;
        }
        if trimmed.contains(": ") || trimmed.ends_with(':') {
            return ParsedValue::Uncertain;
        }
        for _ in 0..blank_count {
            segments.push(String::new());
        }
        segments.push(strip_comment(trimmed).trim().to_string());
        lines.next_line();
    }
    classify_plain(&fold_lines(&segments))
}

fn parse_value(lines: &mut Lines, rest: &str, key_indent: usize) -> ParsedValue {
    let value = rest.trim_start_matches(' ');
    if value.is_empty() || value.starts_with('#') {
        if let Some(line) = lines.peek()
            && !line.trim().is_empty()
            && indent_of(line) > key_indent
        {
            skip_nested(lines, key_indent);
        }
        return ParsedValue::Value(YamlValue::NonStr);
    }
    match value.chars().next().unwrap_or(' ') {
        '|' | '>' => parse_block_scalar(lines, value, key_indent),
        '\'' => parse_single_quoted(value),
        '"' => parse_double_quoted(value),
        '[' | '{' => {
            if flow_balanced(value) {
                ParsedValue::Value(YamlValue::NonStr)
            } else {
                ParsedValue::Uncertain
            }
        }
        '&' | '*' | '!' => ParsedValue::Uncertain,
        _ => parse_plain(lines, value, key_indent),
    }
}

fn find_separator(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b':' && (index + 1 >= bytes.len() || bytes[index + 1] == b' ') {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn parse_frontmatter(frontmatter: &str) -> Parsed {
    let owned: Vec<&str> = frontmatter.lines().collect();
    let mut lines = Lines { lines: owned, index: 0 };
    let mut seen_keys = BTreeSet::new();
    let mut description: Option<YamlValue> = None;
    let mut name: Option<YamlValue> = None;
    let mut any_key = false;
    while let Some(line) = lines.next_line() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if has_tab_indent(line) {
            return Parsed::Uncertain;
        }
        let indent = indent_of(line);
        if indent > 0 {
            return Parsed::Uncertain;
        }
        if trimmed == "-" || trimmed.starts_with("- ") {
            return if any_key {
                Parsed::Uncertain
            } else {
                Parsed::NotRecord
            };
        }
        if trimmed.starts_with(['"', '\'', '[', '{', '%']) {
            return Parsed::Uncertain;
        }
        let Some(colon) = find_separator(line) else {
            return Parsed::Uncertain;
        };
        let key = line[..colon].trim();
        if key.is_empty() || key.contains(['[', ']', '{', '}', ',']) {
            return Parsed::Uncertain;
        }
        if !seen_keys.insert(key.to_string()) {
            return Parsed::Uncertain;
        }
        any_key = true;
        let rest = &line[colon + 1..];
        match parse_value(&mut lines, rest, indent) {
            ParsedValue::Uncertain => return Parsed::Uncertain,
            ParsedValue::Value(value) => {
                if key == "description" {
                    description = Some(value);
                } else if key == "name" {
                    name = Some(value);
                }
            }
        }
    }
    if any_key {
        Parsed::Record { description, name }
    } else {
        Parsed::NotRecord
    }
}

fn js_trim(value: &str) -> &str {
    value.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn check_item(text: &str, slug: &str) -> Value {
    let mut entry = Map::new();
    let Some(frontmatter) = extract_frontmatter(text) else {
        entry.insert("problem".to_string(), Value::String("frontmatterMissing".to_string()));
        return Value::Object(entry);
    };
    match parse_frontmatter(&frontmatter) {
        Parsed::Uncertain => {
            entry.insert("fallback".to_string(), Value::Bool(true));
            Value::Object(entry)
        }
        Parsed::NotRecord => {
            entry.insert("problem".to_string(), Value::String("frontmatterInvalid".to_string()));
            Value::Object(entry)
        }
        Parsed::Record { description, name } => {
            let description_text = match &description {
                Some(YamlValue::Str(value)) => js_trim(value).to_string(),
                _ => String::new(),
            };
            let utf16_len = description_text.encode_utf16().count();
            if description_text.is_empty() || utf16_len > DESCRIPTION_MAX_UTF16 {
                entry.insert("problem".to_string(), Value::String("descriptionLength".to_string()));
                return Value::Object(entry);
            }
            let name_matches = matches!(&name, Some(YamlValue::Str(value)) if value == slug);
            entry.insert("description".to_string(), Value::String(description_text));
            if !name_matches {
                entry.insert("problem".to_string(), Value::String("nameMismatch".to_string()));
            }
            Value::Object(entry)
        }
    }
}

fn dispatch(request: &Value) -> Option<Value> {
    let items = request.get("items")?.as_array()?;
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        let text = item.get("text")?.as_str()?;
        let slug = item.get("slug")?.as_str()?;
        results.push(check_item(text, slug));
    }
    let mut result = Map::new();
    result.insert("results".to_string(), Value::Array(results));
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_skill_frontmatter_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_utf8_frontmatter_name_mismatch_and_missing() {
        let resp = dispatch(&serde_json::json!({
            "items": [
                {
                    "text": "---\nname: café\ndescription: \"Descripción en español ñ\"\n---\nBody",
                    "slug": "café"
                },
                {
                    "text": "---\nname: other\ndescription: >-\n  Multi-line\n  description\n---\n",
                    "slug": "expected"
                },
                {
                    "text": "No frontmatter here",
                    "slug": "none"
                }
            ]
        }))
        .unwrap();
        let arr = resp["results"].as_array().unwrap();
        assert_eq!(arr[0]["description"], "Descripción en español ñ");
        assert!(arr[0].get("problem").is_none());
        assert_eq!(arr[1]["description"], "Multi-line description");
        assert_eq!(arr[1]["problem"], "nameMismatch");
        assert_eq!(arr[2]["problem"], "frontmatterMissing");
    }
}
