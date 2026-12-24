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

fn trim_start_js_ascii(text: &str) -> &str {
    text.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r'])
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn escape_html(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(escaped));
    Ok(Value::Object(result))
}

fn inert_mentions_value(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        out.push(ch);
        if ch == '@'
            && let Some(&next) = chars.peek()
        {
            let lookahead = next.is_ascii_alphanumeric() || next == '_';
            if lookahead {
                out.push('\u{2060}');
            }
        }
    }
    out
}

fn inert_mentions(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        Value::String(inert_mentions_value(&text)),
    );
    Ok(Value::Object(result))
}

fn strip_code_and_links(line: &str) -> String {
    let bytes: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '`' {
            let mut scan = index + 1;
            while scan < bytes.len() && bytes[scan] != '`' {
                scan += 1;
            }
            if scan < bytes.len() && scan > index + 1 {
                index = scan + 1;
                continue;
            }
        }
        if bytes[index] == '[' {
            let mut scan = index + 1;
            while scan < bytes.len() && bytes[scan] != ']' {
                scan += 1;
            }
            if scan < bytes.len()
                && scan + 1 < bytes.len()
                && bytes[scan + 1] == '('
                && link_url_ok(&bytes, scan + 2).is_some()
                && let Some(end) = link_url_ok(&bytes, scan + 2)
            {
                index = end + 1;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

fn link_url_ok(bytes: &[char], start: usize) -> Option<usize> {
    let rest: String = bytes[start..].iter().take(8).collect();
    if !rest.starts_with("http://") && !rest.starts_with("https://") {
        return None;
    }
    let mut scan = start;
    while scan < bytes.len() && bytes[scan] != ')' && !bytes[scan].is_whitespace() {
        scan += 1;
    }
    if scan < bytes.len() && bytes[scan] == ')' && scan > start {
        Some(scan)
    } else {
        None
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn has_mention_in(line: &str) -> bool {
    let bytes: Vec<char> = line.chars().collect();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '@' {
            let blocked = index > 0 && (is_word_char(bytes[index - 1]) || bytes[index - 1] == '@');
            if !blocked {
                let start = index + 1;
                let mut scan = start;
                while scan < bytes.len() && bytes[scan].is_ascii_digit() {
                    scan += 1;
                }
                let digits = scan - start;
                if (5..=20).contains(&digits) && (scan >= bytes.len() || !is_word_char(bytes[scan]))
                {
                    return true;
                }
                if start < bytes.len() && bytes[start].is_ascii_alphabetic() {
                    let mut name_end = start + 1;
                    while name_end < bytes.len()
                        && (bytes[name_end].is_ascii_alphanumeric() || bytes[name_end] == '_')
                    {
                        name_end += 1;
                    }
                    let name_len = name_end - start;
                    if (5..=32).contains(&name_len) {
                        return true;
                    }
                }
            }
        }
        index += 1;
    }
    false
}

fn has_mention(request: &Value) -> Result<Value, String> {
    let text = string_field(request, "text")?;
    let fence = string_field(request, "fence")?;
    let mut in_fence = false;
    let mut found = false;
    for line in text.split('\n') {
        if trim_start_js_ascii(line).starts_with(&fence) {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence && has_mention_in(&strip_code_and_links(line)) {
            found = true;
            break;
        }
    }
    let mut result = Map::new();
    result.insert("found".to_string(), Value::Bool(found));
    Ok(Value::Object(result))
}

fn mention_ids(request: &Value) -> Result<Value, String> {
    let rendered = string_field(request, "rendered")?;
    let bytes: Vec<char> = rendered.chars().collect();
    let mut ids: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == '\u{e000}' && index + 1 < bytes.len() && bytes[index + 1] == '@' {
            let mut scan = index + 2;
            if scan < bytes.len() && bytes[scan] == '\u{2060}' {
                scan += 1;
            }
            let digit_start = scan;
            while scan < bytes.len() && bytes[scan].is_ascii_digit() {
                scan += 1;
            }
            if scan > digit_start && scan < bytes.len() && bytes[scan] == '\u{e000}' {
                let id: String = bytes[digit_start..scan].iter().collect();
                if !id.is_empty() && !ids.contains(&id) {
                    ids.push(id);
                }
                index = scan + 1;
                continue;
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

fn code_language(request: &Value) -> Result<Value, String> {
    let fence_line = string_field(request, "fenceLine")?;
    let fence = string_field(request, "fence")?;
    let trimmed = trim_js_ascii(&fence_line);
    let language = match trimmed.strip_prefix(&fence) {
        Some(rest) => {
            let token: String = rest
                .chars()
                .take_while(|ch| {
                    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '+' | '#' | '.' | '-')
                })
                .collect();
            if !token.is_empty() && trim_js_ascii(&rest[token.len()..]).is_empty() {
                token
            } else {
                String::new()
            }
        }
        None => String::new(),
    };
    let mut result = Map::new();
    result.insert("language".to_string(), Value::String(language));
    Ok(Value::Object(result))
}

fn escape_html_str(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn replace_captures<F: FnMut(&fancy_regex::Captures<'_>) -> String>(
    text: &str,
    pattern: &str,
    mut replacer: F,
) -> String {
    let Ok(re) = fancy_regex::Regex::new(pattern) else {
        return text.to_string();
    };
    let mut out = String::new();
    let mut last = 0usize;
    for captures in re.captures_iter(text) {
        let Ok(found) = captures else {
            continue;
        };
        let Some(whole) = found.get(0) else {
            continue;
        };
        out.push_str(&text[last..whole.start()]);
        out.push_str(&replacer(&found));
        last = whole.end();
    }
    out.push_str(&text[last..]);
    out
}

fn split_code_spans(line: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = line.chars().collect();
    let mut parts: Vec<(String, bool)> = Vec::new();
    let mut index = 0usize;
    let mut plain_start = 0usize;
    while index < chars.len() {
        if chars[index] == '`'
            && let Some(end) = (index + 1..chars.len()).find(|at| chars[*at] == '`')
            && end > index + 1
        {
            if plain_start < index {
                parts.push((chars[plain_start..index].iter().collect(), false));
            }
            parts.push((chars[index..=end].iter().collect(), true));
            index = end + 1;
            plain_start = index;
            continue;
        }
        index += 1;
    }
    if plain_start < chars.len() {
        parts.push((chars[plain_start..].iter().collect(), false));
    }
    if parts.is_empty() {
        parts.push((String::new(), false));
    }
    parts
}

fn code_language_value(line: &str) -> String {
    let trimmed = line.trim();
    let Some(rest) = trimmed.strip_prefix("```") else {
        return String::new();
    };
    let token = rest.trim_end();
    let valid = !token.is_empty()
        && token.chars().all(|ch| {
            ch.is_ascii_alphanumeric()
                || ch == '_'
                || ch == '+'
                || ch == '#'
                || ch == '.'
                || ch == '-'
        });
    if valid {
        token.to_string()
    } else {
        String::new()
    }
}

fn pre_html(lines: &[String], language: &str) -> String {
    let code = lines.join("\n");
    if language.is_empty() {
        format!("<pre>{code}</pre>")
    } else {
        format!("<pre><code class=\"language-{language}\">{code}</code></pre>")
    }
}

fn inline_html_telegram(line: &str, mentions: Option<&Map<String, Value>>) -> String {
    let mut joined = String::new();
    for (part, is_code) in split_code_spans(line) {
        let part_chars = part.chars().count();
        if is_code && part_chars > 2 {
            let inner: String = part.chars().skip(1).take(part_chars - 2).collect();
            joined.push_str(&format!("<code>{}</code>", escape_html_str(&inner)));
            continue;
        }
        let mut links: Vec<String> = Vec::new();
        let linked = replace_captures(&part, r"\[([^\]]+)\]\((https?://[^)\s]+)\)", |found| {
            let label = found.get(1).map(|group| group.as_str()).unwrap_or("");
            let url = found.get(2).map(|group| group.as_str()).unwrap_or("");
            let href = escape_html_str(url).replace('"', "&quot;");
            links.push(format!(
                "<a href=\"{href}\">{}</a>",
                escape_html_str(&inert_mentions_value(label))
            ));
            format!("\u{e002}{}\u{e002}", links.len() - 1)
        });
        let mentioned = if let Some(names) = mentions {
            replace_captures(&linked, r"(?<![\w@])@([0-9]{5,20})\b", |found| {
                let user_id = found.get(1).map(|group| group.as_str()).unwrap_or("");
                let name = names
                    .get(user_id)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                links.push(format!(
                    "<a href=\"tg://user?id={user_id}\">{}</a>",
                    escape_html_str(&name)
                ));
                format!("\u{e002}{}\u{e002}", links.len() - 1)
            })
        } else {
            inert_mentions_value(&linked)
        };
        let escaped = escape_html_str(&mentioned);
        let bolded = replace_captures(&escaped, r"\*\*(.+?)\*\*|__(.+?)__", |found| {
            let inner = found
                .get(1)
                .map(|group| group.as_str().to_string())
                .or_else(|| found.get(2).map(|group| group.as_str().to_string()))
                .unwrap_or_default();
            format!("<b>{inner}</b>")
        });
        let italic_star = replace_captures(
            &bolded,
            r"(?<![\w*])\*(?!\s)(.+?)(?<!\s)\*(?![\w*])",
            |found| {
                let inner = found.get(1).map(|group| group.as_str()).unwrap_or("");
                format!("<i>{inner}</i>")
            },
        );
        let italic_under = replace_captures(
            &italic_star,
            r"(?<![\p{L}\p{N}\p{M}_])_(?!\s)(.+?)(?<!\s)_(?![\p{L}\p{N}\p{M}_])",
            |found| {
                let inner = found.get(1).map(|group| group.as_str()).unwrap_or("");
                format!("<i>{inner}</i>")
            },
        );
        let struck = replace_captures(&italic_under, r"~~(.+?)~~", |found| {
            let inner = found.get(1).map(|group| group.as_str()).unwrap_or("");
            format!("<s>{inner}</s>")
        });
        let styled = nested_style_tags(&struck);
        let restored = replace_captures(&styled, r"(\d+)", |found| {
            let index_text = found.get(1).map(|group| group.as_str()).unwrap_or("");
            let index: usize = index_text.parse().unwrap_or(usize::MAX);
            links.get(index).cloned().unwrap_or_default()
        });
        joined.push_str(&restored);
    }
    joined
}

fn block_html_telegram(line: &str, mentions: Option<&Map<String, Value>>) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut hashes = 0usize;
    while hashes < chars.len() && chars[hashes] == '#' {
        hashes += 1;
    }
    if (1..=6).contains(&hashes) && hashes < chars.len() && chars[hashes].is_whitespace() {
        let mut cursor = hashes;
        while cursor < chars.len() && chars[cursor].is_whitespace() {
            cursor += 1;
        }
        let rest: String = chars[cursor..].iter().collect();
        return format!("<b>{}</b>", inline_html_telegram(&rest, mentions));
    }
    let mut lead = 0usize;
    while lead < chars.len() && chars[lead].is_whitespace() {
        lead += 1;
    }
    if lead < chars.len() && (chars[lead] == '-' || chars[lead] == '*' || chars[lead] == '+') {
        let mut cursor = lead + 1;
        if cursor < chars.len() && chars[cursor].is_whitespace() {
            while cursor < chars.len() && chars[cursor].is_whitespace() {
                cursor += 1;
            }
            let prefix: String = chars[..lead].iter().collect();
            let rest: String = chars[cursor..].iter().collect();
            return format!("{prefix}• {}", inline_html_telegram(&rest, mentions));
        }
    }
    inline_html_telegram(line, mentions)
}

fn telegram_html_op(request: &Value) -> Result<Value, String> {
    let markdown = string_field(request, "markdown")?;
    let mentions_map: Option<Map<String, Value>> = match request.get("mentions") {
        Some(Value::Object(record)) => Some(record.clone()),
        _ => None,
    };
    let mentions_ref = mentions_map.as_ref();
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<Vec<String>> = None;
    let mut language = String::new();
    let mut quote: Vec<String> = Vec::new();
    for line in markdown.split('\n') {
        if line.trim_start().starts_with("```") {
            if let Some(lines) = fence.take() {
                out.push(pre_html(&lines, &language));
            } else {
                if !quote.is_empty() {
                    out.push(format!("<blockquote>{}</blockquote>", quote.join("\n")));
                    quote.clear();
                }
                fence = Some(Vec::new());
                language = code_language_value(line);
            }
            continue;
        }
        if let Some(lines) = fence.as_mut() {
            lines.push(escape_html_str(line));
            continue;
        }
        if let Some(rest) = line.strip_prefix('>') {
            let content = match rest.chars().next() {
                Some(first) if first.is_whitespace() => rest[first.len_utf8()..].to_string(),
                _ => rest.to_string(),
            };
            quote.push(inline_html_telegram(&content, mentions_ref));
            continue;
        }
        if !quote.is_empty() {
            out.push(format!("<blockquote>{}</blockquote>", quote.join("\n")));
            quote.clear();
        }
        out.push(block_html_telegram(line, mentions_ref));
    }
    if !quote.is_empty() {
        out.push(format!("<blockquote>{}</blockquote>", quote.join("\n")));
    }
    if let Some(lines) = fence.take() {
        out.push(pre_html(&lines, &language));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(out.join("\n")));
    Ok(Value::Object(result))
}

fn ih_escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn ih_inert_mentions(text: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        out.push(*ch);
        if *ch == '@'
            && chars
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_alphanumeric() || *next == '_')
        {
            out.push('\u{2060}');
        }
    }
    out
}

fn ih_replace_links(text: &str, links: &mut Vec<String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '['
            && let Some(close_bracket) = (index + 1..chars.len()).find(|at| chars[*at] == ']')
            && chars.get(close_bracket + 1) == Some(&'(')
        {
            let url_start = close_bracket + 2;
            if let Some(close_paren) = (url_start..chars.len()).find(|at| chars[*at] == ')') {
                let url: String = chars[url_start..close_paren].iter().collect();
                let label: String = chars[index + 1..close_bracket].iter().collect();
                let url_ok = (url.starts_with("http://") && url.len() > 7)
                    || (url.starts_with("https://") && url.len() > 8);
                let url_clean = !url.chars().any(|ch| ch.is_whitespace());
                if url_ok && url_clean && !label.is_empty() {
                    let href = ih_escape_html(&url).replace('"', "&quot;");
                    let anchor = format!(
                        "<a href=\"{}\">{}</a>",
                        href,
                        ih_escape_html(&ih_inert_mentions(&label))
                    );
                    out.push('\u{e002}');
                    out.push_str(&(links.len()).to_string());
                    out.push('\u{e002}');
                    links.push(anchor);
                    index = close_paren + 1;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn ih_replace_mentions(
    text: &str,
    mentions: &Map<String, Value>,
    links: &mut Vec<String>,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    while index < chars.len() {
        if chars[index] == '@' {
            let prev_ok = index == 0 || !(is_word(chars[index - 1]) || chars[index - 1] == '@');
            let digit_start = index + 1;
            let mut digit_end = digit_start;
            while digit_end < chars.len() && chars[digit_end].is_ascii_digit() {
                digit_end += 1;
            }
            let digits = digit_end - digit_start;
            let boundary_ok = digit_end >= chars.len() || !is_word(chars[digit_end]);
            if prev_ok && (5..=20).contains(&digits) && boundary_ok {
                let user_id: String = chars[digit_start..digit_end].iter().collect();
                if let Some(Value::String(name)) = mentions.get(&user_id) {
                    links.push(format!(
                        "<a href=\"tg://user?id={user_id}\">{}</a>",
                        ih_escape_html(name)
                    ));
                    out.push('\u{e002}');
                    out.push_str(&(links.len() - 1).to_string());
                    out.push('\u{e002}');
                    index = digit_end;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn ih_style_pass(
    text: &str,
    markers: &[&str],
    wrap_open: &str,
    wrap_close: &str,
    mode: &str,
) -> String {
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let mut matched: Option<(usize, usize, usize, usize)> = None;
        for marker in markers {
            let marker_chars: Vec<char> = marker.chars().collect();
            if chars[index..].starts_with(&marker_chars) {
                let after_start = index + marker_chars.len();
                if after_start >= chars.len() {
                    continue;
                }
                let before_ok = match mode {
                    "star" => index == 0 || !(is_word(chars[index - 1]) || chars[index - 1] == '*'),
                    "underscore" => index == 0 || !is_word(chars[index - 1]),
                    _ => true,
                };
                let open_ok = match mode {
                    "star" | "underscore" => !chars[after_start].is_whitespace(),
                    _ => true,
                };
                if !before_ok || !open_ok {
                    continue;
                }
                let mut search = after_start + 1;
                while search < chars.len() {
                    if chars[search..].starts_with(&marker_chars) {
                        let content_before_ok = !chars[search - 1].is_whitespace();
                        let after_close = search + marker_chars.len();
                        let after_close_ok = match mode {
                            "star" => {
                                after_close >= chars.len()
                                    || !(is_word(chars[after_close]) || chars[after_close] == '*')
                            }
                            "underscore" => {
                                after_close >= chars.len() || !is_word(chars[after_close])
                            }
                            _ => true,
                        };
                        if (mode == "bold" || mode == "strike" || content_before_ok)
                            && after_close_ok
                        {
                            matched = Some((index, search, after_close, marker_chars.len()));
                            break;
                        }
                    }
                    search += 1;
                }
                if matched.is_some() {
                    break;
                }
            }
        }
        match matched {
            Some((start, end, after_close, marker_len)) => {
                out.push_str(wrap_open);
                out.extend(&chars[start + marker_len..end]);
                out.push_str(wrap_close);
                index = after_close;
            }
            None => {
                out.push(chars[index]);
                index += 1;
            }
        }
    }
    out
}

fn inline_html_op(request: &Value) -> Result<Value, String> {
    let line = request
        .get("line")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mentions = request
        .get("mentions")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let has_mentions = request.get("mentions").is_some_and(Value::is_object);
    let chars: Vec<char> = line.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0usize;
    let mut plain_start = 0usize;
    while index < chars.len() {
        if chars[index] == '`'
            && let Some(close) = (index + 1..chars.len()).find(|at| chars[*at] == '`')
            && close > index + 1
        {
            if plain_start < index {
                parts.push(chars[plain_start..index].iter().collect());
            }
            let inner: String = chars[index + 1..close].iter().collect();
            parts.push(format!("\u{1}CODE:{}", inner));
            index = close + 1;
            plain_start = index;
            continue;
        }
        index += 1;
    }
    if plain_start < chars.len() {
        parts.push(chars[plain_start..].iter().collect());
    }
    if parts.is_empty() {
        parts.push(String::new());
    }
    let mut rendered_parts: Vec<String> = Vec::new();
    for part in &parts {
        if let Some(inner) = part.strip_prefix("\u{1}CODE:") {
            rendered_parts.push(format!("<code>{}</code>", ih_escape_html(inner)));
            continue;
        }
        let mut links: Vec<String> = Vec::new();
        let linked = ih_replace_links(part, &mut links);
        let mentioned = if has_mentions {
            ih_replace_mentions(&linked, &mentions, &mut links)
        } else {
            ih_inert_mentions(&linked)
        };
        let escaped = ih_escape_html(&mentioned);
        let bold = ih_style_pass(&escaped, &["**", "__"], "<b>", "</b>", "bold");
        let italic_star = ih_style_pass(&bold, &["*"], "<i>", "</i>", "star");
        let italic_underscore = ih_style_pass(&italic_star, &["_"], "<i>", "</i>", "underscore");
        let struck = ih_style_pass(&italic_underscore, &["~~"], "<s>", "</s>", "strike");
        let nested = nested_style_tags(&struck);
        let mut restored = String::new();
        let restored_chars: Vec<char> = nested.chars().collect();
        let mut cursor = 0usize;
        while cursor < restored_chars.len() {
            if restored_chars[cursor] == '\u{e002}' {
                let mut end = cursor + 1;
                while end < restored_chars.len() && restored_chars[end].is_ascii_digit() {
                    end += 1;
                }
                if end < restored_chars.len()
                    && restored_chars[end] == '\u{e002}'
                    && end > cursor + 1
                {
                    let link_index: String = restored_chars[cursor + 1..end].iter().collect();
                    if let Ok(link_at) = link_index.parse::<usize>() {
                        restored.push_str(links.get(link_at).cloned().unwrap_or_default().as_str());
                        cursor = end + 1;
                        continue;
                    }
                }
            }
            restored.push(restored_chars[cursor]);
            cursor += 1;
        }
        rendered_parts.push(restored);
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(rendered_parts.join("")));
    Ok(Value::Object(out))
}

fn tg_value_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn tg_remove_empty_style_tags(chars: Vec<char>) -> Vec<char> {
    let mut current = chars;
    loop {
        let mut filtered: Vec<char> = Vec::with_capacity(current.len());
        let mut index = 0usize;
        let mut removed = false;
        while index < current.len() {
            if index + 6 < current.len()
                && current[index] == '<'
                && matches!(current[index + 1], 'b' | 'i' | 's')
                && current[index + 2] == '>'
                && current[index + 3] == '<'
                && current[index + 4] == '/'
                && current[index + 5] == current[index + 1]
                && current[index + 6] == '>'
            {
                removed = true;
                index += 7;
                continue;
            }
            filtered.push(current[index]);
            index += 1;
        }
        current = filtered;
        if !removed {
            return current;
        }
    }
}

fn nested_style_tags(html: &str) -> String {
    let chars: Vec<char> = html.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut open: Vec<char> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '<' {
            let mut pos = index + 1;
            let closing = if chars.get(pos) == Some(&'/') {
                pos += 1;
                true
            } else {
                false
            };
            if let Some(&name) = chars.get(pos)
                && matches!(name, 'b' | 'i' | 's')
                && chars.get(pos + 1) == Some(&'>')
            {
                let tag: String = chars[index..pos + 2].iter().collect();
                if !closing {
                    open.push(name);
                    out.extend(tag.chars());
                } else if let Some(at) = open.iter().rposition(|known| *known == name) {
                    open.remove(at);
                    let inner = &open[at..];
                    for inner_name in inner.iter().rev() {
                        out.extend(format!("</{}>", inner_name).chars());
                    }
                    out.extend(tag.chars());
                    for inner_name in inner {
                        out.extend(format!("<{}>", inner_name).chars());
                    }
                } else {
                    out.extend(tag.chars());
                }
                index = pos + 2;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    let cleaned = tg_remove_empty_style_tags(out);
    cleaned.into_iter().collect()
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    let stripped: String = serialized
        .chars()
        .filter(|ch| *ch != '\u{e000}' && *ch != '\u{2060}')
        .collect();
    if !stripped.is_ascii() {
        return Err(invalid());
    }
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "nestedStyleTags" => tg_value_result(nested_style_tags(
            request.get("html").and_then(Value::as_str).unwrap_or(""),
        )),
        "escapeHtml" => escape_html(&request),
        "inlineHtml" => inline_html_op(&request),
        "inertMentions" => inert_mentions(&request),
        "hasMention" => has_mention(&request),
        "mentionIds" => mention_ids(&request),
        "codeLanguage" => code_language(&request),
        "telegramHtml" => telegram_html_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_telegram_render_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_telegram_render_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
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
