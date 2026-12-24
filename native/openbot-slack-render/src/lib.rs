use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn escape_value(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_slack(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(escape_value(&text)));
    Ok(Value::Object(result))
}

fn trim_start_count(text: &str) -> usize {
    text.chars().take_while(|ch| *ch == ' ').count()
}

fn block_value(line: &str) -> String {
    let stripped_spaces = trim_start_count(line);
    if stripped_spaces <= 3 {
        let after: String = line.chars().skip(stripped_spaces).collect();
        if let Some(rest) = after.strip_prefix("&gt;") {
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            return format!("> {rest}");
        }
    }
    let heading = heading_match(line);
    if let Some(inner) = heading {
        return format!("**{inner}**");
    }
    if let Some((indent, rest)) = bullet_match(line) {
        return format!("{indent}• {rest}");
    }
    line.to_string()
}

fn heading_match(line: &str) -> Option<String> {
    let bytes: Vec<char> = line.chars().collect();
    let mut index = 0usize;
    while index < bytes.len() && bytes[index] == '#' {
        index += 1;
    }
    if index == 0 || index > 6 || index >= bytes.len() || !bytes[index].is_whitespace() {
        return None;
    }
    let mut rest_start = index;
    while rest_start < bytes.len() && bytes[rest_start].is_whitespace() {
        rest_start += 1;
    }
    if rest_start >= bytes.len() {
        return None;
    }
    Some(bytes[rest_start..].iter().collect())
}
fn bullet_match(line: &str) -> Option<(String, String)> {
    let bytes: Vec<char> = line.chars().collect();
    let mut index = 0usize;
    while index < bytes.len() && bytes[index].is_whitespace() {
        index += 1;
    }
    if index >= bytes.len() || !matches!(bytes[index], '-' | '*' | '+') {
        return None;
    }
    let marker_end = index + 1;
    if marker_end >= bytes.len() || !bytes[marker_end].is_whitespace() {
        return None;
    }
    let mut rest_start = marker_end;
    while rest_start < bytes.len() && bytes[rest_start].is_whitespace() {
        rest_start += 1;
    }
    if rest_start >= bytes.len() {
        return None;
    }
    let indent: String = bytes[..index].iter().collect();
    let rest: String = bytes[rest_start..].iter().collect();
    Some((indent, rest))
}

fn block_mrkdwn(request: &Value) -> Result<Value, String> {
    let line = string_field(request, "line")?;
    let mut result = Map::new();
    result.insert("line".to_string(), Value::String(block_value(&line)));
    Ok(Value::Object(result))
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn replace_bold_once(text: &str, bold: &mut Vec<String>) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let double_star = bytes[index] == '*'
            && index + 1 < bytes.len()
            && bytes[index + 1] == '*';
        let double_under = bytes[index] == '_'
            && index + 1 < bytes.len()
            && bytes[index + 1] == '_';
        if double_star || double_under {
            let marker = bytes[index];
            let mut scan = index + 2;
            let mut found: Option<usize> = None;
            while scan + 1 < bytes.len() {
                let end_double = bytes[scan] == marker && bytes[scan + 1] == marker;
                if end_double && scan > index + 2 {
                    found = Some(scan);
                    break;
                }
                scan += 1;
            }
            if let Some(end) = found {
                let inner: String = bytes[index + 2..end].iter().collect();
                bold.push(inner);
                out.push('\u{e001}');
                out.push_str(&(bold.len() - 1).to_string());
                out.push('\u{e001}');
                index = end + 2;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn replace_single_italic(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '*' {
            let prev_blocked = index > 0 && (is_word_char(bytes[index - 1]) || bytes[index - 1] == '*');
            let next = bytes.get(index + 1);
            let next_blocked = next.is_none_or(|ch| ch.is_whitespace());
            if !prev_blocked && !next_blocked {
                let mut scan = index + 1;
                let mut found: Option<usize> = None;
                while scan < bytes.len() {
                    if bytes[scan] == '*' {
                        let prev_ok = !bytes[scan - 1].is_whitespace();
                        let next_ok = bytes.get(scan + 1).is_none_or(|ch| !is_word_char(*ch) && *ch != '*');
                        if prev_ok && next_ok && scan > index + 1 {
                            found = Some(scan);
                            break;
                        }
                    }
                    scan += 1;
                }
                if let Some(end) = found {
                    let inner: String = bytes[index + 1..end].iter().collect();
                    out.push('_');
                    out.push_str(&inner);
                    out.push('_');
                    index = end + 1;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn replace_underscore_italic(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    let is_wordish = |ch: char| ch.is_alphanumeric() || ch == '_';
    while index < bytes.len() {
        if bytes[index] == '_' {
            let prev_blocked = index > 0 && is_wordish(bytes[index - 1]);
            let next = bytes.get(index + 1);
            let next_blocked = next.is_none_or(|ch| ch.is_whitespace());
            if !prev_blocked && !next_blocked {
                let mut scan = index + 1;
                let mut found: Option<usize> = None;
                while scan < bytes.len() {
                    if bytes[scan] == '_' {
                        let prev_ok = !bytes[scan - 1].is_whitespace();
                        let next_ok = bytes.get(scan + 1).is_none_or(|ch| !is_wordish(*ch));
                        if prev_ok && next_ok && scan > index + 1 {
                            found = Some(scan);
                            break;
                        }
                    }
                    scan += 1;
                }
                if let Some(end) = found {
                    let inner: String = bytes[index + 1..end].iter().collect();
                    out.push('_');
                    out.push_str(&inner);
                    out.push('_');
                    index = end + 1;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn replace_strike(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '~' && index + 1 < bytes.len() && bytes[index + 1] == '~' {
            let mut scan = index + 2;
            let mut found: Option<usize> = None;
            while scan + 1 < bytes.len() {
                if bytes[scan] == '~' && bytes[scan + 1] == '~' && scan > index + 2 {
                    found = Some(scan);
                    break;
                }
                scan += 1;
            }
            if let Some(end) = found {
                let inner: String = bytes[index + 2..end].iter().collect();
                out.push('~');
                out.push_str(&inner);
                out.push('~');
                index = end + 2;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn replace_links(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '[' {
            let mut scan = index + 1;
            while scan < bytes.len() && bytes[scan] != ']' {
                scan += 1;
            }
            if scan > index + 1
                && scan + 1 < bytes.len()
                && bytes[scan + 1] == '('
            {
                let url_start = scan + 2;
                let rest: String = bytes[url_start..].iter().take(8).collect();
                if rest.starts_with("http://") || rest.starts_with("https://") {
                    let mut url_end = url_start;
                    while url_end < bytes.len() && bytes[url_end] != ')' && !bytes[url_end].is_whitespace() {
                        url_end += 1;
                    }
                    if url_end < bytes.len() && bytes[url_end] == ')' && url_end > url_start {
                        let label: String = bytes[index + 1..scan].iter().collect();
                        let url: String = bytes[url_start..url_end].iter().collect();
                        out.push_str(&format!("<{url}|{label}>"));
                        index = url_end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn restore_bold(text: &str, bold: &[String]) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '\u{e001}' {
            let mut scan = index + 1;
            while scan < bytes.len() && bytes[scan].is_ascii_digit() {
                scan += 1;
            }
            if scan > index + 1
                && scan < bytes.len()
                && bytes[scan] == '\u{e001}'
            {
                let digits: String = bytes[index + 1..scan].iter().collect();
                if let Ok(position) = digits.parse::<usize>()
                    && let Some(value) = bold.get(position) {
                        out.push('*');
                        out.push_str(value);
                        out.push('*');
                        index = scan + 1;
                        continue;
                    }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn unescape_mentions_outside_tags(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' {
            let mut scan = index + 1;
            while scan < bytes.len() && bytes[scan] != '>' {
                scan += 1;
            }
            if scan < bytes.len() {
                let tag: String = bytes[index..=scan].iter().collect();
                out.push_str(&tag);
                index = scan + 1;
                continue;
            }
        }
        if text_at(&bytes, index, "&lt;@") {
            let id_start = index + "&lt;@".len();
            if id_start < bytes.len() && (bytes[id_start] == 'U' || bytes[id_start] == 'W') {
                let mut scan = id_start + 1;
                while scan < bytes.len() && (bytes[scan].is_ascii_uppercase() || bytes[scan].is_ascii_digit()) {
                    scan += 1;
                }
                if scan > id_start + 1 && text_at(&bytes, scan, "&gt;") {
                    let id: String = bytes[id_start..scan].iter().collect();
                    out.push_str(&format!("<@{id}>"));
                    index = scan + "&gt;".len();
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn text_at(bytes: &[char], start: usize, needle: &str) -> bool {
    let needle_chars: Vec<char> = needle.chars().collect();
    start + needle_chars.len() <= bytes.len()
        && bytes[start..start + needle_chars.len()] == needle_chars[..]
}

fn inline_value(line: &str, user_mentions: bool) -> String {
    let bytes: Vec<char> = line.chars().collect();
    let mut parts: Vec<(bool, String)> = Vec::new();
    let mut index = 0usize;
    let mut current = String::new();
    while index < bytes.len() {
        if bytes[index] == '`' {
            let mut scan = index + 1;
            while scan < bytes.len() && bytes[scan] != '`' {
                scan += 1;
            }
            if scan < bytes.len() {
                if !current.is_empty() {
                    parts.push((false, std::mem::take(&mut current)));
                }
                let span: String = bytes[index..=scan].iter().collect();
                parts.push((true, span));
                index = scan + 1;
                continue;
            }
        }
        current.push(bytes[index]);
        index += 1;
    }
    if !current.is_empty() {
        parts.push((false, current));
    }
    let mut out = String::with_capacity(line.len());
    for (is_code, part) in parts {
        if is_code && part.len() > 1 {
            out.push_str(&part);
            continue;
        }
        let mut bold: Vec<String> = Vec::new();
        let step = replace_bold_once(&part, &mut bold);
        let step = replace_single_italic(&step);
        let step = replace_underscore_italic(&step);
        let step = replace_strike(&step);
        let step = replace_links(&step);
        let restored = restore_bold(&step, &bold);
        if user_mentions {
            out.push_str(&unescape_mentions_outside_tags(&restored));
        } else {
            out.push_str(&restored);
        }
    }
    out
}

fn inline_mrkdwn(request: &Value) -> Result<Value, String> {
    let line = string_field(request, "line")?;
    let user_mentions = bool_field(request, "userMentions")?;
    let mut result = Map::new();
    result.insert(
        "line".to_string(),
        Value::String(inline_value(&line, user_mentions)),
    );
    Ok(Value::Object(result))
}

fn mrkdwn_value(markdown: &str, user_mentions: bool, fence: &str) -> String {
    let escaped = escape_value(markdown);
    let mut in_fence = false;
    let mut lines: Vec<String> = Vec::new();
    for line in escaped.split('\n') {
        let trimmed_start = line.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
        if trimmed_start.starts_with(fence) {
            in_fence = !in_fence;
            lines.push(fence.to_string());
            continue;
        }
        if in_fence {
            lines.push(line.to_string());
        } else {
            let blocked = block_value(line);
            lines.push(inline_value(&blocked, user_mentions));
        }
    }
    lines.join("\n")
}

fn mrkdwn(request: &Value) -> Result<Value, String> {
    let markdown = string_field(request, "markdown")?;
    let user_mentions = bool_field(request, "userMentions")?;
    let fence = string_field(request, "fence")?;
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        Value::String(mrkdwn_value(&markdown, user_mentions, &fence)),
    );
    Ok(Value::Object(result))
}

fn pinged_users(request: &Value) -> Result<Value, String> {
    let markdown = string_field(request, "markdown")?;
    let fence = string_field(request, "fence")?;
    let converted = mrkdwn_value(&markdown, true, &fence);
    let bytes: Vec<char> = converted.chars().collect();
    let mut ids: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '<' && index + 1 < bytes.len() && bytes[index + 1] == '@' {
            let start = index + 2;
            if start < bytes.len() && (bytes[start] == 'U' || bytes[start] == 'W') {
                let mut scan = start + 1;
                while scan < bytes.len() && (bytes[scan].is_ascii_uppercase() || bytes[scan].is_ascii_digit()) {
                    scan += 1;
                }
                if scan > start + 1 && scan < bytes.len() && bytes[scan] == '>' {
                    let id: String = bytes[start..scan].iter().collect();
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                    index = scan + 1;
                    continue;
                }
            }
        }
        index += 1;
    }
    let mut result = Map::new();
    result.insert(
        "ids".to_string(),
        Value::Array(ids.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    let stripped: String = serialized.chars().filter(|ch| *ch != '\u{e001}').collect();
    if !stripped.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "escapeSlack" => escape_slack(&request),
        "blockMrkdwn" => block_mrkdwn(&request),
        "inlineMrkdwn" => inline_mrkdwn(&request),
        "mrkdwn" => mrkdwn(&request),
        "pingedUsers" => pinged_users(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_slack_render_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_slack_render_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
