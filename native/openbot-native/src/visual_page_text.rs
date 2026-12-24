use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn tag_end(bytes: &[u8], open: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (index, byte) in bytes.iter().enumerate().skip(open + 1) {
        let ch = *byte;
        match quote {
            Some(active) => {
                if ch == active {
                    quote = None;
                }
            }
            None => {
                if ch == b'"' || ch == b'\'' {
                    quote = Some(ch);
                } else if ch == b'>' {
                    return Option::Some(index);
                }
            }
        }
    }
    None
}

fn tag_name(html: &str, open: usize) -> Option<String> {
    let window_end = (open + 24).min(html.len());
    let window = &html[open..window_end];
    let bytes = window.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let mut index = 1;
    if bytes.get(index) == Some(&b'/') {
        index += 1;
    }
    let first = *bytes.get(index)?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let start = index;
    index += 1;
    while let Some(byte) = bytes.get(index) {
        if byte.is_ascii_alphanumeric() {
            index += 1;
        } else {
            break;
        }
    }
    Option::Some(window[start..index].to_lowercase())
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() || from > haystack.len() - needle.len() {
        if from <= haystack.len() && needle.is_empty() {
            return Option::Some(from);
        }
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| offset + from)
}

fn hidden_end(lower: &[u8], name: &str, from: usize) -> Option<usize> {
    if name == "head" {
        let closing = find_hidden_close(lower, "head", from);
        let body = find_body_open(lower, from);
        return match (closing, body) {
            (Some(close_index), Some(body_index)) => Option::Some(close_index.min(body_index)),
            (Some(close_index), None) => Option::Some(close_index),
            (None, Some(body_index)) => Option::Some(body_index),
            (None, None) => None,
        };
    }
    find_hidden_close(lower, name, from)
}

fn find_hidden_close(lower: &[u8], name: &str, from: usize) -> Option<usize> {
    let needle = format!("</{name}").into_bytes();
    let mut search = from;
    loop {
        let at = find_subslice(lower, &needle, search)?;
        let mut index = at + needle.len();
        while index < lower.len() && is_js_space(lower[index]) {
            index += 1;
        }
        if lower.get(index) == Some(&b'>') {
            return Option::Some(index + 1);
        }
        search = at + 1;
    }
}

fn find_body_open(lower: &[u8], from: usize) -> Option<usize> {
    let needle = b"<body";
    let mut search = from;
    loop {
        let at = find_subslice(lower, needle, search)?;
        let after = at + needle.len();
        let boundary = match lower.get(after) {
            None => true,
            Some(byte) => !(byte.is_ascii_alphanumeric() || *byte == b'_'),
        };
        if boundary {
            return Option::Some(at);
        }
        search = at + 1;
    }
}

fn without_tags(html: &str) -> String {
    let bytes = html.as_bytes();
    let lower: Vec<u8> = html.to_ascii_lowercase().into_bytes();
    let mut parts: Vec<String> = Vec::new();
    let mut index: usize = 0;
    while index < bytes.len() {
        let Some(open_offset) = bytes[index..].iter().position(|byte| *byte == b'<') else {
            break;
        };
        let open = index + open_offset;
        parts.push(html[index..open].to_string());
        index = bytes.len();
        if html[open..].starts_with("<!--") {
            if let Some(end_offset) = html[open + 4..].find("-->") {
                index = open + 4 + end_offset + 3;
            }
            continue;
        }
        let name = tag_name(html, open);
        let next = bytes.get(open + 1).copied();
        if name.is_none() && next != Some(b'!') && next != Some(b'?') {
            parts.push("<".to_string());
            index = open + 1;
            continue;
        }
        let close = match &name {
            Some(_) => tag_end(bytes, open),
            None => bytes[open..].iter().position(|byte| *byte == b'>').map(|offset| offset + open),
        };
        let Some(close) = close else { continue };
        index = close + 1;
        let Some(name) = name else { continue };
        let is_closing = bytes.get(open + 1) == Some(&b'/');
        if !is_closing && matches!(name.as_str(), "script" | "style" | "template" | "head") {
            index = hidden_end(&lower, &name, index).unwrap_or(bytes.len());
        } else if name == "td" || name == "th" {
            parts.push(" ".to_string());
        } else if is_block(&name) {
            parts.push("\n".to_string());
        }
    }
    parts.push(html[index..].to_string());
    parts.join("")
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "br"
            | "hr"
            | "li"
            | "ul"
            | "ol"
            | "dl"
            | "dt"
            | "dd"
            | "tr"
            | "table"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "aside"
            | "nav"
            | "blockquote"
            | "pre"
            | "figure"
            | "figcaption"
            | "details"
            | "summary"
            | "text"
    )
}

fn named_entity(lower: &str) -> Option<char> {
    match lower {
        "amp" => Option::Some('&'),
        "lt" => Option::Some('<'),
        "gt" => Option::Some('>'),
        "quot" => Option::Some('"'),
        "apos" => Option::Some('\''),
        "nbsp" => Option::Some(' '),
        "ndash" => Option::Some('\u{2013}'),
        "mdash" => Option::Some('\u{2014}'),
        "hellip" => Option::Some('\u{2026}'),
        _ => None,
    }
}

fn decode_entities(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'&' {
            let next = bytes[index..]
                .iter()
                .position(|byte| *byte == b'&')
                .map(|offset| index + offset)
                .unwrap_or(bytes.len());
            out.push_str(&text[index..next]);
            index = next;
            continue;
        }
        match parse_entity(&text[index..])? {
            Some((replacement, consumed)) => {
                out.push_str(&replacement);
                index += consumed;
            }
            None => {
                out.push('&');
                index += 1;
            }
        }
    }
    Ok(out)
}

fn parse_entity(text: &str) -> Result<Option<(String, usize)>, String> {
    let bytes = text.as_bytes();
    let mut cursor = 1;
    if bytes.get(cursor) == Some(&b'#') {
        cursor += 1;
        let hex = matches!(bytes.get(cursor), Some(b'x') | Some(b'X'));
        if hex {
            cursor += 1;
        }
        let start = cursor;
        let cap = if hex { 6 } else { 7 };
        while cursor < bytes.len()
            && cursor - start < cap
            && if hex {
                bytes[cursor].is_ascii_hexdigit()
            } else {
                bytes[cursor].is_ascii_digit()
            }
        {
            cursor += 1;
        }
        if cursor == start || bytes.get(cursor) != Some(&b';') {
            return Ok(None);
        }
        let digits = &text[start..cursor];
        let code = if hex {
            u32::from_str_radix(digits, 16).map_err(|_| invalid())?
        } else {
            digits.parse::<u32>().map_err(|_| invalid())?
        };
        if (0xd800..=0xdfff).contains(&code) {
            return Ok(Option::Some(surrogate_entity(text, cursor + 1, code)));
        }
        if code == 0 || code > 0x10ffff {
            return Ok(Option::Some((text[..=cursor].to_string(), cursor + 1)));
        }
        let ch = char::from_u32(code).ok_or_else(invalid)?;
        return Ok(Option::Some((ch.to_string(), cursor + 1)));
    }
    let start = cursor;
    while cursor < bytes.len() && bytes[cursor].is_ascii_alphabetic() && cursor - start < 8 {
        cursor += 1;
    }
    if cursor - start < 2 || bytes.get(cursor) != Some(&b';') {
        return Ok(None);
    }
    let name = text[start..cursor].to_lowercase();
    Ok(match named_entity(&name) {
        Some(ch) => Option::Some((ch.to_string(), cursor + 1)),
        None => Option::Some((text[..=cursor].to_string(), cursor + 1)),
    })
}

fn surrogate_entity(text: &str, end: usize, code: u32) -> (String, usize) {
    let low = text[end..]
        .strip_prefix("&#")
        .and_then(|rest| rest.split_once(';'))
        .and_then(|(digits, _)| {
            let hex = digits.strip_prefix(['x', 'X']);
            let value = match hex {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse::<u32>().ok()?,
            };
            Some((value, digits.len()))
        })
        .filter(|(value, length)| (0xdc00..=0xdfff).contains(value) && *length <= 7);
    match low {
        Some((low, length)) if code < 0xdc00 => {
            let joined = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
            (char::from_u32(joined).unwrap_or('\u{fffd}').to_string(), end + length + 3)
        }
        _ => ("\u{fffd}".to_string(), end),
    }
}

fn collapse_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut pending_space = false;
    for ch in line.chars() {
        if crate::utf16_text::is_js_space(ch) {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out
}

fn visual_page_text(html: &str) -> Result<String, String> {
    let decoded = decode_entities(&without_tags(html))?;
    let lines: Vec<String> = decoded
        .split('\n')
        .map(collapse_line)
        .filter(|line| !line.is_empty())
        .collect();
    let text = lines.join("\n");
    if text.is_empty() {
        Ok(html.trim().to_string())
    } else {
        Ok(text)
    }
}

fn visual_page_text_op(request: &Value) -> Result<Value, String> {
    let html = match request.get("html") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let text = visual_page_text(&html)?;
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn without_tags_op(request: &Value) -> Result<Value, String> {
    let html = request.get("html").and_then(Value::as_str).ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(without_tags(html)));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
                "visualPageText" => visual_page_text_op(&request),
        "withoutTags" => without_tags_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_visual_page_text_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
