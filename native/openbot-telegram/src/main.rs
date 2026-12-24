use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::sync::OnceLock;

fn re_start() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^/start(?:@[A-Za-z0-9_]{1,64})?(?:\s+(\S+))?\s*$").expect("start pattern")
    })
}

fn re_quote() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^>\s?(.*)$").expect("quote pattern"))
}

fn re_heading() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^#{1,6}\s+(.*)$").expect("heading pattern"))
}

fn re_bullet() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)[-*+]\s+(.*)$").expect("bullet pattern"))
}

fn re_code_language() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*```([\w+#.-]+)\s*$").expect("code language pattern"))
}

fn re_md_link() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)").expect("markdown link pattern")
    })
}

fn re_bold() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\*\*(.+?)\*\*|__(.+?)__").expect("bold pattern"))
}

fn re_strike() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"~~(.+?)~~").expect("strike pattern"))
}

fn re_code_or_link() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"`[^`]+`|\[[^\]]+\]\(https?:\/\/[^)\s]+\)").expect("code or link pattern")
    })
}

fn re_digits() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]+$").expect("digits pattern"))
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn js_number_to_string(value: &Value) -> String {
    match value {
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                integer.to_string()
            } else if let Some(unsigned) = number.as_u64() {
                unsigned.to_string()
            } else if let Some(float) = number.as_f64() {
                if float.fract() == 0.0 && float.abs() < 9_007_199_254_740_992.0 {
                    format!("{}", float as i64)
                } else {
                    number.to_string()
                }
            } else {
                number.to_string()
            }
        }
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        _ => "[object Object]".to_string(),
    }
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(entry) => js_number_to_string(entry),
    }
}

fn js_number(text: &str) -> f64 {
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return 0.0;
    }
    let (sign, rest) = if let Some(stripped) = trimmed.strip_prefix('-') {
        (-1.0, stripped)
    } else if let Some(stripped) = trimmed.strip_prefix('+') {
        (1.0, stripped)
    } else {
        (1.0, trimmed)
    };
    if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        return sign
            * i64::from_str_radix(hex, 16)
                .map(|value| value as f64)
                .unwrap_or(f64::NAN);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn is_safe_integer(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(|entry| entry.as_str())
}

fn person_name(value: &Value) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(first) = str_field(value, "first_name") {
        parts.push(first);
    }
    if let Some(last) = str_field(value, "last_name") {
        parts.push(last);
    }
    let name = js_trim(&parts.join(" ")).to_string();
    if !name.is_empty() {
        return name;
    }
    str_field(value, "username").unwrap_or_default().to_string()
}

fn telegram_link(update: &Value, link_pattern: &str) -> Option<Value> {
    let message = update.get("message")?;
    if !message.is_object() {
        return None;
    }
    let text = str_field(message, "text")?;
    let chat = message.get("chat")?;
    if !chat.is_object() {
        return None;
    }
    let code = re_start()
        .captures(js_trim(text))?
        .get(1)?
        .as_str()
        .to_string();
    let pattern = Regex::new(link_pattern).ok()?;
    if !pattern.is_match(&code) {
        return None;
    }
    let is_direct = str_field(chat, "type") == Some("private");
    let title_raw = str_field(chat, "title").map(js_trim).unwrap_or_default();
    let title = if !title_raw.is_empty() {
        title_raw.to_string()
    } else if is_direct {
        person_name(chat)
    } else {
        String::new()
    };
    let final_title = if title.is_empty() {
        js_string(chat.get("id"))
    } else {
        title
    };
    Some(json!({"title": final_title, "isDirect": is_direct}))
}

fn chat_id_matches(message: &Value, chat_id: &str) -> bool {
    message
        .get("chat")
        .is_some_and(|chat| chat.is_object() && js_string(chat.get("id")) == chat_id)
}

fn telegram_removal(update: &Value, bot_id: &str, chat_id: &str) -> bool {
    if let Some(member) = update.get("my_chat_member")
        && member.is_object()
    {
        let user = member
            .get("new_chat_member")
            .and_then(|entry| entry.get("user"))
            .filter(|entry| entry.is_object());
        let status = member
            .get("new_chat_member")
            .and_then(|entry| entry.get("status"))
            .and_then(|entry| entry.as_str());
        return user.is_some_and(|entry| js_string(entry.get("id")) == bot_id)
            && matches!(status, Some("left") | Some("kicked"));
    }
    let Some(message) = update.get("message") else {
        return false;
    };
    if !message.is_object() || !chat_id_matches(message, chat_id) {
        return false;
    }
    message.get("migrate_to_chat_id").is_some()
        || message
            .get("left_chat_member")
            .is_some_and(|entry| entry.is_object() && js_string(entry.get("id")) == bot_id)
}

fn telegram_migration(update: &Value, chat_id: &str) -> Option<String> {
    let message = update.get("message")?;
    if !message.is_object() || !chat_id_matches(message, chat_id) {
        return None;
    }
    match message.get("migrate_to_chat_id") {
        Some(value @ (Value::Number(_) | Value::String(_))) => Some(js_string(Some(value))),
        _ => None,
    }
}

#[derive(Deserialize)]
struct TargetParam {
    #[serde(rename = "replyThreadId", default)]
    reply_thread_id: Option<String>,
}

fn telegram_placement(target: &TargetParam) -> Value {
    let reply_thread_id = target.reply_thread_id.clone().unwrap_or_default();
    let mut parts = reply_thread_id.split(':');
    let thread_key = parts.next().unwrap_or_default().to_string();
    let reply_to = parts.next().unwrap_or_default().to_string();
    let topic = if let Some(rest) = thread_key.strip_prefix('t') {
        js_number(rest)
    } else {
        0.0
    };
    let reply_id = if re_digits().is_match(&reply_to) {
        js_number(&reply_to)
    } else if re_digits().is_match(&thread_key) {
        js_number(&thread_key)
    } else {
        0.0
    };
    let mut out = serde_json::Map::new();
    if is_safe_integer(topic) && topic > 0.0 {
        out.insert("message_thread_id".to_string(), json!(topic));
    }
    if is_safe_integer(reply_id) && reply_id > 0.0 {
        out.insert(
            "reply_parameters".to_string(),
            json!({"message_id": reply_id, "allow_sending_without_reply": true}),
        );
    }
    Value::Object(out)
}

fn telegram_thread_key(target: &TargetParam) -> String {
    target
        .reply_thread_id
        .clone()
        .unwrap_or_else(|| "dm".to_string())
        .split(':')
        .next()
        .unwrap_or_default()
        .to_string()
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn inert_mentions(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (index, character) in chars.iter().enumerate() {
        out.push(*character);
        if *character == '@'
            && chars
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_alphanumeric() || *next == '_')
        {
            out.push('\u{2060}');
        }
    }
    out
}

fn is_ascii_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn scan_emphasis(
    text: &str,
    marker: char,
    open_tag: &str,
    close_tag: &str,
    unicode_word: bool,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |character: char| -> bool {
        if unicode_word {
            character.is_alphanumeric() || character == '_'
        } else {
            is_ascii_word(character)
        }
    };
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != marker {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let prev_ok = index == 0 || !(word(chars[index - 1]) || chars[index - 1] == marker);
        let next_ok = index + 1 < chars.len() && !chars[index + 1].is_whitespace();
        if !prev_ok || !next_ok {
            out.push(marker);
            index += 1;
            continue;
        }
        let mut closing: Option<usize> = None;
        let mut cursor = index + 2;
        while cursor < chars.len() {
            if chars[cursor] == marker && !chars[cursor - 1].is_whitespace() {
                let after_ok = cursor + 1 >= chars.len()
                    || !(word(chars[cursor + 1]) || chars[cursor + 1] == marker);
                if after_ok {
                    closing = Some(cursor);
                    break;
                }
            }
            cursor += 1;
        }
        match closing {
            Some(end) => {
                out.push_str(open_tag);
                out.extend(&chars[index + 1..end]);
                out.push_str(close_tag);
                index = end + 1;
            }
            None => {
                out.push(marker);
                index += 1;
            }
        }
    }
    out
}

fn nested_style_tags(html: &str) -> String {
    let chars: Vec<char> = html.chars().collect();
    let mut out = String::new();
    let mut open: Vec<char> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '<' {
            let mut cursor = index + 1;
            let closing = cursor < chars.len() && chars[cursor] == '/';
            if closing {
                cursor += 1;
            }
            if cursor < chars.len()
                && matches!(chars[cursor], 'b' | 'i' | 's')
                && chars.get(cursor + 1) == Some(&'>')
            {
                let name = chars[cursor];
                let tag: String = chars[index..=cursor + 1].iter().collect();
                if !closing {
                    open.push(name);
                    out.push_str(&tag);
                } else if let Some(position) = open.iter().rposition(|entry| *entry == name) {
                    let inner: Vec<char> = open.drain(position..).skip(1).collect();
                    open.extend(inner.iter().copied());
                    for inner_name in inner.iter().rev() {
                        out.push_str(&format!("</{inner_name}>"));
                    }
                    out.push_str(&tag);
                    for inner_name in &inner {
                        out.push_str(&format!("<{inner_name}>"));
                    }
                } else {
                    out.push_str(&tag);
                }
                index = cursor + 2;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    let mut current = out;
    loop {
        let next = current
            .replace("<b></b>", "")
            .replace("<i></i>", "")
            .replace("<s></s>", "");
        if next == current {
            return current;
        }
        current = next;
    }
}

fn split_code_spans(part: &str) -> Vec<(bool, String)> {
    let chars: Vec<char> = part.chars().collect();
    let mut segments: Vec<(bool, String)> = Vec::new();
    let mut text_start = 0;
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '`' {
            let mut closing: Option<usize> = None;
            let mut cursor = index + 1;
            while cursor < chars.len() {
                if chars[cursor] == '`' {
                    closing = Some(cursor);
                    break;
                }
                cursor += 1;
            }
            if let Some(end) = closing.filter(|end| *end > index + 1) {
                if text_start < index {
                    segments.push((false, chars[text_start..index].iter().collect()));
                }
                segments.push((true, chars[index..=end].iter().collect()));
                index = end + 1;
                text_start = index;
                continue;
            }
        }
        index += 1;
    }
    if text_start < chars.len() {
        segments.push((false, chars[text_start..].iter().collect()));
    }
    segments
}

fn scan_mentions(
    text: &str,
    mentions: &HashMap<String, String>,
    links: &mut Vec<String>,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '@' {
            let prev_ok =
                index == 0 || !(is_ascii_word(chars[index - 1]) || chars[index - 1] == '@');
            let mut cursor = index + 1;
            while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                cursor += 1;
            }
            let run = cursor - (index + 1);
            let after_ok = cursor >= chars.len() || !is_ascii_word(chars[cursor]);
            if prev_ok && (5..=20).contains(&run) && after_ok {
                let user_id: String = chars[index + 1..cursor].iter().collect();
                let name = mentions
                    .get(&user_id)
                    .cloned()
                    .unwrap_or_else(|| user_id.clone());
                links.push(format!(
                    "<a href=\"tg://user?id={user_id}\">{}</a>",
                    escape_html(&name)
                ));
                out.push_str(&format!("\u{E002}{}\u{E002}", links.len() - 1));
                index = cursor;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn inline_text_segment(
    part: &str,
    mentions: Option<&HashMap<String, String>>,
    links: &mut Vec<String>,
) -> String {
    let with_links = re_md_link().replace_all(part, |caps: &regex::Captures| {
        let label = caps
            .get(1)
            .map(|matched| matched.as_str())
            .unwrap_or_default();
        let url = caps
            .get(2)
            .map(|matched| matched.as_str())
            .unwrap_or_default();
        links.push(format!(
            "<a href=\"{}\">{}</a>",
            escape_html(url).replace('"', "&quot;"),
            escape_html(&inert_mentions(label))
        ));
        format!("\u{E002}{}\u{E002}", links.len() - 1)
    });
    let mentioned = match mentions {
        Some(map) => scan_mentions(&with_links, map, links),
        None => inert_mentions(&with_links),
    };
    let escaped = escape_html(&mentioned);
    let bolded = re_bold().replace_all(&escaped, |caps: &regex::Captures| {
        let content = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map(|matched| matched.as_str())
            .unwrap_or_default();
        format!("<b>{content}</b>")
    });
    let italic_star = scan_emphasis(&bolded, '*', "<i>", "</i>", false);
    let italic_under = scan_emphasis(&italic_star, '_', "<i>", "</i>", true);
    let struck = re_strike().replace_all(&italic_under, |caps: &regex::Captures| {
        format!(
            "<s>{}</s>",
            caps.get(1)
                .map(|matched| matched.as_str())
                .unwrap_or_default()
        )
    });
    let nested = nested_style_tags(&struck);
    let mut restored = String::new();
    let chars: Vec<char> = nested.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\u{E002}' {
            let mut cursor = index + 1;
            while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor > index + 1 && cursor < chars.len() && chars[cursor] == '\u{E002}' {
                let digits: String = chars[index + 1..cursor].iter().collect();
                if let Ok(position) = digits.parse::<usize>() {
                    restored.push_str(
                        links
                            .get(position)
                            .map(|text| text.as_str())
                            .unwrap_or_default(),
                    );
                    index = cursor + 1;
                    continue;
                }
            }
        }
        restored.push(chars[index]);
        index += 1;
    }
    restored
}

fn inline_html(part: &str, mentions: Option<&HashMap<String, String>>) -> String {
    let mut links: Vec<String> = Vec::new();
    let mut out = String::new();
    for (is_code, segment) in split_code_spans(part) {
        if is_code {
            let inner: String = segment
                .chars()
                .skip(1)
                .take(segment.chars().count() - 2)
                .collect();
            out.push_str(&format!("<code>{}</code>", escape_html(&inner)));
        } else {
            out.push_str(&inline_text_segment(&segment, mentions, &mut links));
        }
    }
    out
}

fn block_html(line: &str, mentions: Option<&HashMap<String, String>>) -> String {
    if let Some(captures) = re_heading().captures(line) {
        return format!(
            "<b>{}</b>",
            inline_html(
                captures
                    .get(1)
                    .map(|matched| matched.as_str())
                    .unwrap_or_default(),
                mentions
            )
        );
    }
    if let Some(captures) = re_bullet().captures(line) {
        let indent = captures
            .get(1)
            .map(|matched| matched.as_str())
            .unwrap_or_default();
        let rest = captures
            .get(2)
            .map(|matched| matched.as_str())
            .unwrap_or_default();
        return format!("{indent}• {}", inline_html(rest, mentions));
    }
    inline_html(line, mentions)
}

fn pre_html(lines: &[String], language: &str) -> String {
    let code = lines.join("\n");
    if language.is_empty() {
        format!("<pre>{code}</pre>")
    } else {
        format!("<pre><code class=\"language-{language}\">{code}</code></pre>")
    }
}

fn telegram_html(markdown: &str, mentions: Option<&HashMap<String, String>>) -> String {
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
                    quote = Vec::new();
                }
                fence = Some(Vec::new());
                language = re_code_language()
                    .captures(line)
                    .and_then(|captures| captures.get(1))
                    .map(|matched| matched.as_str().to_string())
                    .unwrap_or_default();
            }
            continue;
        }
        if let Some(lines) = &mut fence {
            lines.push(escape_html(line));
            continue;
        }
        if let Some(captures) = re_quote().captures(line) {
            quote.push(inline_html(
                captures
                    .get(1)
                    .map(|matched| matched.as_str())
                    .unwrap_or_default(),
                mentions,
            ));
            continue;
        }
        if !quote.is_empty() {
            out.push(format!("<blockquote>{}</blockquote>", quote.join("\n")));
            quote = Vec::new();
        }
        out.push(block_html(line, mentions));
    }
    if !quote.is_empty() {
        out.push(format!("<blockquote>{}</blockquote>", quote.join("\n")));
    }
    if let Some(lines) = fence {
        out.push(pre_html(&lines, &language));
    }
    out.join("\n")
}

fn scan_has_mention(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '@' {
            let prev_ok =
                index == 0 || !(is_ascii_word(chars[index - 1]) || chars[index - 1] == '@');
            if prev_ok {
                let start = index + 1;
                if start < chars.len() && chars[start].is_ascii_digit() {
                    let mut cursor = start;
                    while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                        cursor += 1;
                    }
                    let run = cursor - start;
                    let after_ok = cursor >= chars.len() || !is_ascii_word(chars[cursor]);
                    if (5..=20).contains(&run) && after_ok {
                        return true;
                    }
                } else if start < chars.len() && chars[start].is_ascii_alphabetic() {
                    let mut cursor = start + 1;
                    while cursor < chars.len() && is_ascii_word(chars[cursor]) {
                        cursor += 1;
                    }
                    let run = cursor - start;
                    let after_ok = cursor >= chars.len() || !is_ascii_word(chars[cursor]);
                    if (5..=32).contains(&run) && after_ok {
                        return true;
                    }
                }
            }
        }
        index += 1;
    }
    false
}

fn has_telegram_mention(markdown: &str) -> bool {
    let mut fence = false;
    for line in markdown.split('\n') {
        if line.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        let stripped = re_code_or_link().replace_all(line, "");
        if scan_has_mention(&stripped) {
            return true;
        }
    }
    false
}

#[derive(Deserialize)]
struct HtmlParams {
    markdown: String,
    #[serde(default)]
    mentions: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct UpdateEventParams {
    update: Value,
    #[serde(rename = "botId")]
    bot_id: String,
    #[serde(rename = "chatId")]
    chat_id: String,
    #[serde(rename = "botUsername")]
    bot_username: String,
    #[serde(rename = "authorName", default)]
    author_name: Option<String>,
    #[serde(rename = "replyAuthorName", default)]
    reply_author_name: Option<String>,
    #[serde(rename = "threadOfReply", default)]
    thread_of_reply: Option<String>,
    #[serde(rename = "fallbackDateSeconds")]
    fallback_date_seconds: f64,
}

fn sent_at(date: Option<&Value>, fallback_seconds: f64) -> String {
    let seconds = date
        .and_then(|value| value.as_f64())
        .unwrap_or(fallback_seconds);
    let millis = (seconds * 1000.0) as i64;
    let days = millis.div_euclid(86_400_000);
    let remainder = millis.rem_euclid(86_400_000);
    let (hour, minute, second, millisecond) = (
        remainder / 3_600_000,
        (remainder % 3_600_000) / 60_000,
        (remainder % 60_000) / 1_000,
        remainder % 1_000,
    );
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millisecond:03}Z")
}

fn without_mention(
    text: &str,
    entities: &[Value],
    bot_id: &str,
    bot_username: &str,
) -> (String, bool) {
    let handle = if bot_username.is_empty() {
        None
    } else {
        Some(format!("@{}", bot_username.to_lowercase()))
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for entity in entities {
        let (Some(offset), Some(length)) = (
            entity.get("offset").and_then(|value| value.as_f64()),
            entity.get("length").and_then(|value| value.as_f64()),
        ) else {
            continue;
        };
        let offset = offset as usize;
        let length = length as usize;
        let raw: String = units
            .iter()
            .skip(offset)
            .take(length)
            .map(|unit| char::from_u32(*unit as u32).unwrap_or('\u{FFFD}'))
            .collect();
        let part = raw.to_lowercase();
        let entity_type = entity
            .get("type")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        if entity_type == "mention" && handle.as_deref() == Some(part.as_str()) {
            if let Some(handle) = &handle {
                cuts.push((offset, handle.encode_utf16().count()));
            }
        } else if entity_type == "text_mention"
            && entity
                .get("user")
                .is_some_and(|user| user.is_object() && js_string(user.get("id")) == bot_id)
        {
            cuts.push((offset, length));
        } else if entity_type == "bot_command"
            && handle
                .as_ref()
                .is_some_and(|handle| part.ends_with(handle.as_str()))
        {
            let handle_len = handle
                .as_ref()
                .map(|text| text.encode_utf16().count())
                .unwrap_or_default();
            cuts.push((offset + length - handle_len, handle_len));
        }
    }
    let mentioned = !cuts.is_empty();
    cuts.sort_by_key(|cut| std::cmp::Reverse(cut.0));
    let mut result: Vec<u16> = units;
    for (offset, length) in cuts {
        if offset < result.len() {
            let end = (offset + length).min(result.len());
            result.drain(offset..end);
        }
    }
    let decoded = String::from_utf16_lossy(&result);
    (js_trim(&decoded).to_string(), mentioned)
}

fn inbound_files(message: &Value) -> Vec<Value> {
    let mut files: Vec<Value> = Vec::new();
    let mut seen_ids: Vec<String> = Vec::new();
    let mut add = |value: Option<&Value>,
                   fallback_name: &str,
                   fallback_type: &str,
                   files: &mut Vec<Value>| {
        let Some(record) = value.filter(|entry| entry.is_object()) else {
            return;
        };
        let Some(file_id) = str_field(record, "file_id") else {
            return;
        };
        if seen_ids.iter().any(|seen| seen == file_id) {
            return;
        }
        seen_ids.push(file_id.to_string());
        let name = str_field(record, "file_name")
            .filter(|name| !name.is_empty())
            .unwrap_or(fallback_name);
        let mime = str_field(record, "mime_type").unwrap_or(fallback_type);
        let size = record
            .get("file_size")
            .and_then(|entry| entry.as_f64())
            .unwrap_or(0.0);
        files.push(
            json!({"id": file_id, "name": name, "mimeType": mime, "size": size, "url": file_id}),
        );
    };
    if let Some(photos) = message.get("photo").and_then(|entry| entry.as_array()) {
        let last = photos.iter().rfind(|entry| entry.is_object());
        add(last, "photo.jpg", "image/jpeg", &mut files);
    }
    add(
        message.get("document"),
        "document",
        "application/octet-stream",
        &mut files,
    );
    add(message.get("video"), "video.mp4", "video/mp4", &mut files);
    add(message.get("audio"), "audio.mp3", "audio/mpeg", &mut files);
    add(message.get("voice"), "voice.ogg", "audio/ogg", &mut files);
    add(
        message.get("animation"),
        "animation.mp4",
        "video/mp4",
        &mut files,
    );
    add(
        message.get("video_note"),
        "video-note.mp4",
        "video/mp4",
        &mut files,
    );
    files
}

fn file_names(files: &[Value]) -> String {
    files
        .iter()
        .filter_map(|file| file.get("name").and_then(|entry| entry.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn thread_key_of(message: &Value, thread_of_reply: Option<&str>) -> String {
    let empty = Value::Object(serde_json::Map::new());
    let chat = message
        .get("chat")
        .filter(|entry| entry.is_object())
        .unwrap_or(&empty);
    if str_field(chat, "type") == Some("private") {
        return "dm".to_string();
    }
    let thread_id = message
        .get("message_thread_id")
        .and_then(|entry| entry.as_f64());
    if chat.get("is_forum") == Some(&Value::Bool(true)) {
        let topic = if message.get("is_topic_message") == Some(&Value::Bool(true)) {
            thread_id.filter(|value| *value != 0.0)
        } else {
            None
        };
        return format!(
            "t{}",
            topic
                .map(js_integer_text)
                .unwrap_or_else(|| "0".to_string())
        );
    }
    if let Some(value) = thread_id.filter(|value| *value != 0.0) {
        return js_integer_text(value);
    }
    if let Some(reply) = message
        .get("reply_to_message")
        .filter(|entry| entry.is_object())
        && reply
            .get("message_id")
            .and_then(|entry| entry.as_f64())
            .is_some()
    {
        return thread_of_reply
            .map(|text| text.to_string())
            .unwrap_or_else(|| js_string(reply.get("message_id")));
    }
    js_string(message.get("message_id"))
}

fn js_integer_text(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        (value as i64).to_string()
    } else {
        value.to_string()
    }
}

fn remembered_message(
    author_id: &str,
    id: &str,
    thread_key: &str,
    author_name: &str,
    text: &str,
    sent_at: &str,
    files: &[Value],
) -> Value {
    let mut message = json!({
        "authorId": author_id,
        "id": id,
        "threadKey": thread_key,
        "authorName": author_name,
        "text": text,
        "sentAt": sent_at,
    });
    if !files.is_empty()
        && let Value::Object(map) = &mut message
    {
        map.insert("files".to_string(), Value::Array(files.to_vec()));
    }
    message
}

fn message_event(
    message: &Value,
    bot_id: &str,
    chat_id: &str,
    snapshot: &UpdateEventParams,
) -> (Option<Value>, Vec<Value>) {
    let mut effects: Vec<Value> = Vec::new();
    let Some(from) = message.get("from").filter(|entry| entry.is_object()) else {
        return (None, effects);
    };
    let author_id = js_string(from.get("id"));
    let author_person = person_name(from);
    effects.push(json!({"kind": "rememberName", "userId": author_id, "name": author_person}));
    let Some(message_id) = message.get("message_id").and_then(|entry| entry.as_f64()) else {
        return (None, effects);
    };
    if from.get("is_bot") == Some(&Value::Bool(true)) {
        return (None, effects);
    }
    let raw_text = str_field(message, "text")
        .map(|text| text.to_string())
        .or_else(|| str_field(message, "caption").map(|text| text.to_string()))
        .unwrap_or_default();
    let entities: Vec<Value> = message
        .get("entities")
        .and_then(|entry| entry.as_array())
        .cloned()
        .or_else(|| {
            message
                .get("caption_entities")
                .and_then(|entry| entry.as_array())
                .cloned()
        })
        .unwrap_or_default();
    let chat = message.get("chat").filter(|entry| entry.is_object());
    let is_direct = chat.is_some_and(|entry| str_field(entry, "type") == Some("private"));
    if re_start().is_match(js_trim(&raw_text)) {
        return (None, effects);
    }
    let thread_key = thread_key_of(message, snapshot.thread_of_reply.as_deref());
    effects
        .push(json!({"kind": "rememberThread", "messageId": message_id, "threadKey": thread_key}));
    let reply = message
        .get("reply_to_message")
        .filter(|entry| entry.is_object());
    let reply_from = reply
        .and_then(|entry| entry.get("from"))
        .filter(|entry| entry.is_object());
    let reply_to_bot = reply_from.is_some_and(|entry| js_string(entry.get("id")) == bot_id);
    let reply_files: Vec<Value> = reply.map(inbound_files).unwrap_or_default();
    let reply_text = reply
        .map(|entry| {
            let text = str_field(entry, "text")
                .map(|text| text.to_string())
                .or_else(|| str_field(entry, "caption").map(|text| text.to_string()))
                .unwrap_or_default();
            if text.is_empty() {
                file_names(&reply_files)
            } else {
                text
            }
        })
        .unwrap_or_default();
    let reply_taken = reply.is_some()
        && reply_from.is_some()
        && !reply_to_bot
        && reply
            .and_then(|entry| entry.get("message_id"))
            .and_then(|entry| entry.as_f64())
            .is_some();
    if reply_taken {
        let reply_author = js_string(reply_from.and_then(|entry| entry.get("id")));
        let reply_person = reply_from.map(person_name).unwrap_or_default();
        effects.push(json!({"kind": "rememberName", "userId": reply_author, "name": reply_person}));
        let reply_author_name = if !reply_person.is_empty() {
            reply_person.clone()
        } else {
            snapshot
                .reply_author_name
                .clone()
                .unwrap_or_else(|| reply_author.clone())
        };
        let reply_record = reply.unwrap();
        let remembered = remembered_message(
            &reply_author,
            &js_string(reply_record.get("message_id")),
            &thread_key,
            &reply_author_name,
            &reply_text,
            &sent_at(reply_record.get("date"), snapshot.fallback_date_seconds),
            &reply_files,
        );
        effects.push(json!({"kind": "rememberMessage", "message": remembered}));
    }
    let quoted_text = message
        .get("quote")
        .filter(|entry| entry.is_object())
        .and_then(|entry| str_field(entry, "text"))
        .unwrap_or_default()
        .to_string();
    let reply_to = match (reply, reply_from) {
        (Some(_), Some(from_record)) if !quoted_text.is_empty() || !reply_text.is_empty() => {
            let reply_author = js_string(from_record.get("id"));
            let reply_person = person_name(from_record);
            let known = if reply_taken && !reply_person.is_empty() {
                Some(reply_person.clone())
            } else {
                snapshot.reply_author_name.clone()
            };
            let author_name = known.unwrap_or_else(|| {
                if reply_person.is_empty() {
                    reply_author.clone()
                } else {
                    reply_person.clone()
                }
            });
            json!({
                "authorName": author_name,
                "text": if quoted_text.is_empty() { reply_text.clone() } else { quoted_text.clone() },
                "mentionedUserIds": [],
                "sentAt": sent_at(reply.and_then(|entry| entry.get("date")), snapshot.fallback_date_seconds),
            })
        }
        _ => Value::Null,
    };
    let (text, mentioned) = without_mention(&raw_text, &entities, bot_id, &snapshot.bot_username);
    let files = inbound_files(message);
    let author_name = if !author_person.is_empty() {
        author_person.clone()
    } else {
        snapshot
            .author_name
            .clone()
            .unwrap_or_else(|| author_id.clone())
    };
    let main_text = if text.is_empty() {
        file_names(&files)
    } else {
        text.clone()
    };
    effects.push(
        json!({"kind": "rememberMessage", "message": remembered_message(
            &author_id,
            &js_integer_text(message_id),
            &thread_key,
            &author_name,
            &main_text,
            &sent_at(message.get("date"), snapshot.fallback_date_seconds),
            &files,
        )}),
    );
    let in_chain = reply.is_some() || message.get("message_thread_id").is_some();
    if !is_direct && !mentioned && !reply_to_bot && !in_chain {
        return (None, effects);
    }
    let event = json!({
        "type": "message",
        "message": {
            "dedupKey": format!("{chat_id}:{}", js_integer_text(message_id)),
            "platformChannelId": chat_id,
            "threadKey": thread_key,
            "target": {"platformChannelId": chat_id, "replyThreadId": format!("{thread_key}:{}", js_integer_text(message_id))},
            "platformMessageId": js_integer_text(message_id),
            "isDirect": is_direct,
            "requiresLink": !is_direct && !mentioned && !reply_to_bot,
            "authorId": author_id,
            "text": text,
            "mentionedUserIds": [],
            "files": files,
            "replyTo": reply_to,
        },
    });
    (Some(event), effects)
}

fn callback_event(
    query: &Value,
    chat_id: &str,
    snapshot: &UpdateEventParams,
) -> (Option<Value>, Vec<Value>) {
    let mut effects: Vec<Value> = Vec::new();
    let Some(callback_query_id) = str_field(query, "id").map(|text| text.to_string()) else {
        return (None, effects);
    };
    let from = query.get("from").filter(|entry| entry.is_object());
    let message = query.get("message").filter(|entry| entry.is_object());
    let data = str_field(query, "data").map(|text| text.to_string());
    let valid = from.is_some()
        && message.is_some_and(|entry| {
            entry
                .get("message_id")
                .and_then(|value| value.as_f64())
                .is_some()
        })
        && message.is_some_and(|entry| chat_id_matches(entry, chat_id))
        && data.is_some();
    if !valid {
        return (
            Some(json!({"type": "action", "callbackQueryId": callback_query_id, "action": null})),
            effects,
        );
    }
    let from_record = from.unwrap();
    let message_record = message.unwrap();
    let data_text = data.unwrap();
    let actor_id = js_string(from_record.get("id"));
    effects.push(
        json!({"kind": "rememberName", "userId": actor_id, "name": person_name(from_record)}),
    );
    let target = json!({
        "platformChannelId": chat_id,
        "replyThreadId": format!("{}:{}", thread_key_of(message_record, snapshot.thread_of_reply.as_deref()), js_string(message_record.get("message_id"))),
    });
    let common = |token: &str| {
        json!({
            "token": token,
            "actorId": actor_id,
            "target": target.clone(),
            "platformMessageId": js_string(message_record.get("message_id")),
        })
    };
    let token_in = |prefix: &str| -> Option<String> {
        data_text
            .strip_prefix(prefix)
            .filter(|token| !token.is_empty())
            .map(|token| token.to_string())
    };
    let action = if let Some(token) = token_in("a:") {
        let mut object = common(&token);
        if let Value::Object(map) = &mut object {
            map.insert("type".to_string(), json!("approval"));
            map.insert("decision".to_string(), json!("accept"));
        }
        object
    } else if let Some(token) = token_in("d:") {
        let mut object = common(&token);
        if let Value::Object(map) = &mut object {
            map.insert("type".to_string(), json!("approval"));
            map.insert("decision".to_string(), json!("decline"));
        }
        object
    } else if let Some(token) = token_in("s:") {
        let mut object = common(&token);
        if let Value::Object(map) = &mut object {
            map.insert("type".to_string(), json!("stop"));
        }
        object
    } else {
        Value::Null
    };
    (
        Some(json!({"type": "action", "callbackQueryId": callback_query_id, "action": action})),
        effects,
    )
}

fn telegram_update_event(params: &UpdateEventParams) -> (Option<Value>, Vec<Value>) {
    let update = &params.update;
    if telegram_removal(update, &params.bot_id, &params.chat_id) {
        return (
            Some(
                json!({"type": "removed", "migratedTo": telegram_migration(update, &params.chat_id)}),
            ),
            Vec::new(),
        );
    }
    if update
        .get("my_chat_member")
        .is_some_and(|entry| entry.is_object())
    {
        return (None, Vec::new());
    }
    if let Some(query) = update
        .get("callback_query")
        .filter(|entry| entry.is_object())
    {
        return callback_event(query, &params.chat_id, params);
    }
    let Some(message) = update.get("message").filter(|entry| entry.is_object()) else {
        return (None, Vec::new());
    };
    if !chat_id_matches(message, &params.chat_id) {
        return (None, Vec::new());
    }
    if let Some(title) = str_field(message, "new_chat_title")
        .map(js_trim)
        .filter(|title| !title.is_empty())
    {
        return (
            Some(json!({"type": "renamed", "title": title})),
            vec![json!({"kind": "setTitle", "title": title})],
        );
    }
    message_event(message, &params.bot_id, &params.chat_id, params)
}

#[derive(Deserialize, Clone)]
struct RecentEntryInput {
    id: String,
    #[serde(rename = "threadKey")]
    thread_key: String,
    #[serde(rename = "authorName")]
    author_name: String,
    text: String,
    #[serde(rename = "sentAt")]
    sent_at: String,
    #[serde(default)]
    files: Option<Vec<Value>>,
    #[serde(default)]
    direction: Option<String>,
}

fn strip_entry(entry: &RecentEntryInput) -> Value {
    let mut object = json!({
        "id": entry.id,
        "authorName": entry.author_name,
        "text": entry.text,
        "sentAt": entry.sent_at,
    });
    if let Some(files) = &entry.files {
        object["files"] = json!(files);
    }
    if let Some(direction) = &entry.direction {
        object["direction"] = json!(direction);
    }
    object
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_digits(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>().ok()
}

fn parse_offset_ms(text: &str) -> Option<i64> {
    let (sign, rest) = match text.strip_prefix('+') {
        Some(rest) => (1_i64, rest),
        None => {
            let rest = text.strip_prefix('-')?;
            (-1_i64, rest)
        }
    };
    let (hours, minutes) = if let Some((hour_text, minute_text)) = rest.split_once(':') {
        (parse_digits(hour_text)?, parse_digits(minute_text)?)
    } else if rest.len() == 4 {
        (parse_digits(&rest[..2])?, parse_digits(&rest[2..])?)
    } else if rest.len() == 2 {
        (parse_digits(rest)?, 0)
    } else {
        return None;
    };
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(sign * (hours * 3_600 + minutes * 60) * 1_000)
}

fn parse_iso_ms(text: &str) -> Option<i64> {
    let (date_part, time_part) = match text.find(['T', ' ']) {
        Some(index) => (&text[..index], Some(&text[index + 1..])),
        None => (text, None),
    };
    let mut date_fields = date_part.split('-');
    let year_text = date_fields.next()?;
    let month_text = date_fields.next()?;
    let day_text = date_fields.next()?;
    if date_fields.next().is_some() || year_text.len() != 4 {
        return None;
    }
    let year = parse_digits(year_text)?;
    let month = parse_digits(month_text)?;
    let day = parse_digits(day_text)?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let Some(time_text) = time_part else {
        return Some(days * 86_400_000);
    };
    let (core, offset_ms) = if let Some(stripped) = time_text.strip_suffix(['Z', 'z']) {
        (stripped, 0)
    } else if let Some(sign_index) = time_text.rfind(['+', '-']) {
        (
            &time_text[..sign_index],
            parse_offset_ms(&time_text[sign_index..])?,
        )
    } else {
        (time_text, 0)
    };
    let mut time_fields = core.split(':');
    let hour = parse_digits(time_fields.next()?)?;
    let minute = parse_digits(time_fields.next().unwrap_or("0"))?;
    let second_text = time_fields.next().unwrap_or("0");
    if time_fields.next().is_some() || hour > 23 || minute > 59 {
        return None;
    }
    let (second, fraction_ms) = match second_text.split_once('.') {
        Some((second_part, fraction_part)) => {
            if fraction_part.is_empty() || !fraction_part.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let mut padded = fraction_part[..fraction_part.len().min(3)].to_string();
            while padded.len() < 3 {
                padded.push('0');
            }
            (parse_digits(second_part)?, parse_digits(&padded)?)
        }
        None => (parse_digits(second_text)?, 0),
    };
    if second > 59 {
        return None;
    }
    Some(((days * 24 + hour) * 3_600 + minute * 60 + second) * 1_000 + fraction_ms - offset_ms)
}

fn js_trim_char(ch: char) -> bool {
    matches!(ch, '\t'..='\r' | ' ' | '\u{00a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

fn matches_history_filter(
    entry: &RecentEntryInput,
    before: Option<&str>,
    query: Option<&str>,
) -> bool {
    if let Some(before_text) = before {
        let before_ok = match (parse_iso_ms(&entry.sent_at), parse_iso_ms(before_text)) {
            (Some(entry_ms), Some(before_ms)) => entry_ms < before_ms,
            _ => false,
        };
        if !before_ok {
            return false;
        }
    }
    let haystack = format!("{}\n{}", entry.author_name, entry.text).to_lowercase();
    let words: Vec<String> = query
        .unwrap_or_default()
        .split(|ch: char| js_trim_char(ch))
        .filter(|word| !word.is_empty())
        .take(8)
        .map(|word| word.to_lowercase())
        .collect();
    words.iter().all(|word| haystack.contains(word.as_str()))
}

fn optional_string(params: &Value, key: &str) -> Result<Option<String>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("invalid {key}")),
    }
}

fn required_string(params: &Value, key: &str) -> Result<String, String> {
    match params.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(format!("invalid {key}")),
    }
}

fn recent_entries(params: &Value) -> Result<Vec<RecentEntryInput>, String> {
    serde_json::from_value(params.get("recent").cloned().unwrap_or(Value::Null))
        .map_err(|error| error.to_string())
}

fn history_select(params: &Value) -> Result<Value, String> {
    let recent = recent_entries(params)?;
    let thread_key = required_string(params, "threadKey")?;
    let after_id = optional_string(params, "afterId")?;
    let before_id = required_string(params, "beforeId")?;
    let after_number = after_id.as_deref().map(js_number);
    let before_number = js_number(&before_id);
    let mut entries: Vec<&RecentEntryInput> = Vec::new();
    if thread_key == before_id {
        let now_iso = required_string(params, "nowIso")?;
        let first_text = recent
            .iter()
            .find(|entry| entry.id == before_id)
            .map(|entry| entry.sent_at.clone());
        let since = parse_iso_ms(first_text.as_deref().unwrap_or(&now_iso)).map(|ms| ms - 900_000);
        for entry in &recent {
            let id_number = js_number(&entry.id);
            let in_window = match (parse_iso_ms(&entry.sent_at), since) {
                (Some(entry_ms), Some(since_ms)) => entry_ms >= since_ms,
                _ => false,
            };
            let after_ok = after_number
                .map(|after_value| id_number > after_value)
                .unwrap_or(true);
            if id_number < before_number && in_window && after_ok {
                entries.push(entry);
            }
        }
        if entries.len() > 10 {
            entries.drain(..entries.len() - 10);
        }
    } else {
        for entry in &recent {
            let id_number = js_number(&entry.id);
            let after_ok = after_number
                .map(|after_value| id_number > after_value)
                .unwrap_or(true);
            if entry.thread_key == thread_key && id_number < before_number && after_ok {
                entries.push(entry);
            }
        }
    }
    Ok(json!({"entries": entries.iter().map(|entry| strip_entry(entry)).collect::<Vec<_>>()}))
}

fn recent_select(params: &Value) -> Result<Value, String> {
    let recent = recent_entries(params)?;
    let thread_key = optional_string(params, "threadKey")?;
    let limit = params
        .get("limit")
        .and_then(|entry| entry.as_f64())
        .ok_or("invalid limit")?;
    let filter = params.get("filter").cloned().unwrap_or(Value::Null);
    let before = match filter.get("before") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("invalid filter.before".to_string()),
    };
    let query = match filter.get("query") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("invalid filter.query".to_string()),
    };
    let mut entries: Vec<&RecentEntryInput> = recent
        .iter()
        .filter(|entry| {
            thread_key
                .as_deref()
                .map(|key| entry.thread_key == key)
                .unwrap_or(true)
                && matches_history_filter(entry, before.as_deref(), query.as_deref())
        })
        .collect();
    let count = entries.len() as f64;
    let start_value = -limit;
    let start = if start_value < 0.0 {
        (count + start_value).max(0.0)
    } else {
        start_value.min(count)
    };
    entries.drain(..start as usize);
    Ok(json!({"entries": entries.iter().map(|entry| strip_entry(entry)).collect::<Vec<_>>()}))
}

fn rate_limit_step(params: &Value) -> Result<Value, String> {
    let is_call_error = params
        .get("isCallError")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(false);
    let error_code = params.get("errorCode").and_then(|entry| entry.as_i64());
    let retry_after = params.get("retryAfter").and_then(|entry| entry.as_f64());
    let attempt = params
        .get("attempt")
        .and_then(|entry| entry.as_i64())
        .unwrap_or(0);
    let retries = params
        .get("retries")
        .and_then(|entry| entry.as_i64())
        .unwrap_or(0);
    let wait_limit_s = params
        .get("waitLimitS")
        .and_then(|entry| entry.as_f64())
        .unwrap_or(0.0);
    let notice_s = params
        .get("noticeS")
        .and_then(|entry| entry.as_f64())
        .unwrap_or(0.0);
    if !is_call_error || error_code != Some(429) || attempt >= retries {
        return Ok(json!({"action": "fail", "waitS": 0, "notice": false}));
    }
    let wait_s = retry_after.unwrap_or(1.0).max(1.0).min(wait_limit_s);
    Ok(json!({"action": "retry", "waitS": wait_s, "notice": wait_s > notice_s}))
}

fn content_plan(params: &Value) -> Result<Value, String> {
    let rendered = params
        .get("rendered")
        .and_then(|entry| entry.as_str())
        .unwrap_or_default();
    let names: Vec<(String, String)> = params
        .get("names")
        .and_then(|entry| entry.as_array())
        .map(|array| {
            array
                .iter()
                .filter_map(|pair| {
                    let pair = pair.as_array()?;
                    let id = pair.first()?.as_str()?;
                    let name = pair.get(1)?.as_str()?;
                    Some((id.to_string(), name.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let marker = '\u{E000}';
    let invisible = '\u{2060}';
    let mut text = String::with_capacity(rendered.len());
    let mut rest = rendered;
    while let Some(start) = rest.find(marker) {
        let after_marker = start + marker.len_utf8();
        let mut cursor = &rest[after_marker..];
        let mut matched: Option<(String, &str)> = None;
        if let Some(stripped) = cursor.strip_prefix('@') {
            cursor = stripped.strip_prefix(invisible).unwrap_or(stripped);
            let digits_len = cursor
                .bytes()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digits_len > 0 && cursor[digits_len..].starts_with(marker) {
                matched = Some((
                    cursor[..digits_len].to_string(),
                    &cursor[digits_len + marker.len_utf8()..],
                ));
            }
        }
        match matched {
            Some((user_id, remaining)) => {
                text.push_str(&rest[..start]);
                let name = names
                    .iter()
                    .find(|(id, _)| *id == user_id)
                    .map(|(_, name)| name.as_str())
                    .unwrap_or(user_id.as_str());
                text.push_str(&format!(
                    "<a href=\"tg://user?id={user_id}\">{}</a>",
                    escape_html(name)
                ));
                rest = remaining;
            }
            None => {
                text.push_str(&rest[..after_marker]);
                rest = &rest[after_marker..];
            }
        }
    }
    text.push_str(rest);
    let prefixes = params.get("prefixes");
    let buttons: Vec<Value> = params
        .get("buttons")
        .and_then(|entry| entry.as_array())
        .map(|array| {
            array
                .iter()
                .map(|button| {
                    let label = button
                        .get("label")
                        .and_then(|entry| entry.as_str())
                        .unwrap_or_default();
                    let action = button
                        .get("action")
                        .and_then(|entry| entry.as_str())
                        .unwrap_or_default();
                    let token = button
                        .get("token")
                        .and_then(|entry| entry.as_str())
                        .unwrap_or_default();
                    let prefix = prefixes
                        .and_then(|entry| entry.get(action))
                        .and_then(|entry| entry.as_str())
                        .unwrap_or_default();
                    json!({"text": label, "callback_data": format!("{prefix}{token}")})
                })
                .collect()
        })
        .unwrap_or_default();
    let reply_markup = if buttons.is_empty() {
        Value::Null
    } else {
        json!({"inline_keyboard": [buttons]})
    };
    Ok(json!({"text": text, "replyMarkup": reply_markup}))
}

fn set_message_reaction_plan(chat_id: i64, message_id: i64, reaction: Value) -> Value {
    json!({
        "method": "setMessageReaction",
        "params": {"chat_id": chat_id, "message_id": message_id, "reaction": reaction},
    })
}

fn react_plan(params: &Value) -> Result<Value, String> {
    let chat_id = params
        .get("chatId")
        .and_then(|entry| entry.as_i64())
        .ok_or("invalid chatId")?;
    let message_id = params
        .get("messageId")
        .and_then(|entry| entry.as_i64())
        .ok_or("invalid messageId")?;
    let on = params
        .get("on")
        .and_then(|entry| entry.as_bool())
        .ok_or("invalid on")?;
    let emoji = match params.get("reaction").and_then(|entry| entry.as_str()) {
        Some("received") => "\u{1F440}",
        Some("done") => "\u{1F44C}",
        Some("failed") => "\u{1F494}",
        Some("stopped") => "\u{1FAE1}",
        _ => return Err("unknown reaction".to_string()),
    };
    let reaction = if on {
        json!([{"type": "emoji", "emoji": emoji}])
    } else {
        json!([])
    };
    Ok(set_message_reaction_plan(chat_id, message_id, reaction))
}

fn add_emoji_plan(params: &Value) -> Result<Value, String> {
    let chat_id = params
        .get("chatId")
        .and_then(|entry| entry.as_i64())
        .ok_or("invalid chatId")?;
    let message_id = params
        .get("messageId")
        .and_then(|entry| entry.as_i64())
        .ok_or("invalid messageId")?;
    let emoji = params
        .get("emoji")
        .and_then(|entry| entry.as_str())
        .ok_or("invalid emoji")?;
    Ok(set_message_reaction_plan(
        chat_id,
        message_id,
        json!([{"type": "emoji", "emoji": emoji}]),
    ))
}

fn telegram_route(params: &Value) -> Result<Value, String> {
    let event = params.get("event").cloned().unwrap_or(Value::Null);
    let event_type = event
        .get("type")
        .and_then(|entry| entry.as_str())
        .unwrap_or_default();
    match event_type {
        "removed" => {
            let migrated_to = match event.get("migratedTo") {
                Some(Value::String(text)) => json!(text),
                Some(Value::Null) | None => Value::Null,
                Some(_) => return Err("invalid migratedTo".to_string()),
            };
            Ok(json!({"route": "removed", "migratedTo": migrated_to}))
        }
        "renamed" => {
            let title = event
                .get("title")
                .and_then(|entry| entry.as_str())
                .ok_or("invalid title")?;
            Ok(json!({"route": "renamed", "title": title}))
        }
        "message" => {
            let message = event.get("message").cloned().ok_or("invalid message")?;
            Ok(json!({"route": "message", "message": message}))
        }
        "action" => {
            let callback_query_id = event
                .get("callbackQueryId")
                .and_then(|entry| entry.as_str())
                .ok_or("invalid callbackQueryId")?;
            let action = event.get("action").cloned().ok_or("invalid action")?;
            Ok(
                json!({"route": "answerCallback", "callbackQueryId": callback_query_id, "action": action}),
            )
        }
        _ => Ok(json!({"route": "none"})),
    }
}

fn upload_gate(params: &Value) -> Result<Value, String> {
    let size = params
        .get("size")
        .and_then(|entry| entry.as_i64())
        .unwrap_or(0);
    let limit = params
        .get("limit")
        .and_then(|entry| entry.as_i64())
        .unwrap_or(0);
    Ok(json!({"skip": size == 0 || size > limit}))
}

fn download_gate(params: &Value) -> Result<Value, String> {
    let has_token = params
        .get("hasFileToken")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(false);
    if !has_token {
        return Ok(json!({"action": "fail", "code": "no_file_token"}));
    }
    let file_size = params
        .get("fileSize")
        .and_then(|entry| entry.as_i64())
        .unwrap_or(0);
    let max_bytes = params
        .get("maxBytes")
        .and_then(|entry| entry.as_i64())
        .unwrap_or(0);
    if file_size > max_bytes {
        return Ok(json!({"action": "fail", "code": "file_too_large"}));
    }
    Ok(json!({"action": "download", "code": null}))
}

fn answer_step(params: &Value) -> Result<Value, String> {
    let phase = params
        .get("phase")
        .and_then(|entry| entry.as_str())
        .unwrap_or_default();
    match phase {
        "mode" => {
            let byte_length = params
                .get("byteLength")
                .and_then(|entry| entry.as_i64())
                .unwrap_or(0);
            let limit = params
                .get("limit")
                .and_then(|entry| entry.as_i64())
                .unwrap_or(0);
            Ok(json!({"mode": if byte_length > limit { "plain" } else { "html" }}))
        }
        "error" => {
            let unparsable = params
                .get("isUnparsable")
                .and_then(|entry| entry.as_bool())
                .unwrap_or(false);
            Ok(json!({"action": if unparsable { "plain" } else { "fail" }}))
        }
        _ => Err(format!("unknown phase {phase}")),
    }
}

fn error_classifier(params: &Value) -> Result<Value, String> {
    let phase = params
        .get("phase")
        .and_then(|entry| entry.as_str())
        .unwrap_or_default();
    let pattern = match phase {
        "notModified" => "(?i)not modified",
        "unparsable" => "(?i)parse entities",
        _ => return Err(format!("unknown phase {phase}")),
    };
    let is_call_error = params
        .get("isCallError")
        .and_then(|entry| entry.as_bool())
        .unwrap_or(false);
    let error_code = params.get("errorCode").and_then(|entry| entry.as_i64());
    let message = params
        .get("message")
        .and_then(|entry| entry.as_str())
        .unwrap_or_default();
    let matched = is_call_error
        && error_code == Some(400)
        && regex::Regex::new(pattern)
            .map_err(|error| error.to_string())?
            .is_match(message);
    Ok(json!({"match": matched}))
}

fn parse_update(params: &Value) -> Result<Value, String> {
    let text = params
        .get("text")
        .and_then(|entry| entry.as_str())
        .unwrap_or_default();
    let parsed: Value = serde_json::from_str(text).map_err(|_| "invalid json".to_string())?;
    if parsed.is_object() {
        Ok(json!({"update": parsed}))
    } else {
        Ok(json!({"update": null}))
    }
}

fn reply_thread_key(params: &Value) -> Result<Value, String> {
    let thread_key = params
        .get("threadKey")
        .and_then(|entry| entry.as_str())
        .ok_or("invalid threadKey")?;
    let has_answered = match params.get("answeredId") {
        Some(Value::Null) | None => false,
        Some(Value::Number(number)) => {
            number.as_i64().ok_or("invalid answeredId")?;
            true
        }
        Some(_) => return Err("invalid answeredId".to_string()),
    };
    let remembered = match params.get("rememberedThreadKey") {
        Some(Value::Null) | None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("invalid rememberedThreadKey".to_string()),
    };
    let result = if has_answered {
        remembered.unwrap_or_else(|| thread_key.to_string())
    } else {
        thread_key.to_string()
    };
    Ok(json!({"threadKey": result}))
}

fn mention_ids(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut numbers: Vec<String> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\u{e000}' && chars.get(index + 1) == Some(&'@') {
            let mut cursor = index + 2;
            if chars.get(cursor) == Some(&'\u{2060}') {
                cursor += 1;
            }
            let start = cursor;
            while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor > start && chars.get(cursor) == Some(&'\u{e000}') {
                let number: String = chars[start..cursor].iter().collect();
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
                index = cursor + 1;
                continue;
            }
        }
        index += 1;
    }
    numbers
}

fn dispatch(method: &str, params: Value) -> Result<Value, String> {
    match method {
        "link" => {
            let pattern = params
                .get("linkPattern")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default()
                .to_string();
            let update = params.get("update").cloned().unwrap_or(Value::Null);
            Ok(json!({"link": telegram_link(&update, &pattern)}))
        }
        "removal" => {
            let bot_id = params
                .get("botId")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default()
                .to_string();
            let chat_id = params
                .get("chatId")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default()
                .to_string();
            let update = params.get("update").cloned().unwrap_or(Value::Null);
            Ok(json!({"removed": telegram_removal(&update, &bot_id, &chat_id)}))
        }
        "migration" => {
            let chat_id = params
                .get("chatId")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default()
                .to_string();
            let update = params.get("update").cloned().unwrap_or(Value::Null);
            Ok(json!({"migratedTo": telegram_migration(&update, &chat_id)}))
        }
        "placement" => {
            let target: TargetParam =
                serde_json::from_value(params.get("target").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            Ok(json!({"placement": telegram_placement(&target)}))
        }
        "threadKey" => {
            let target: TargetParam =
                serde_json::from_value(params.get("target").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            Ok(json!({"threadKey": telegram_thread_key(&target)}))
        }
        "html" => {
            let parsed: HtmlParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            Ok(json!({"text": telegram_html(&parsed.markdown, parsed.mentions.as_ref())}))
        }
        "plainText" => {
            let text = params
                .get("markdown")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default()
                .to_string();
            Ok(json!({"text": inert_mentions(&text)}))
        }
        "hasMention" => {
            let text = params
                .get("markdown")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default()
                .to_string();
            Ok(json!({"has": has_telegram_mention(&text)}))
        }
        "updateEvent" => {
            let parsed: UpdateEventParams =
                serde_json::from_value(params).map_err(|error| error.to_string())?;
            let (event, effects) = telegram_update_event(&parsed);
            Ok(json!({"event": event, "effects": effects}))
        }
        "escapeHtml" => {
            let text = params
                .get("text")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default()
                .to_string();
            Ok(json!({"text": escape_html(&text)}))
        }
        "history" => history_select(&params),
        "telegramRoute" => telegram_route(&params),
        "parseUpdate" => parse_update(&params),
        "replyThreadKey" => reply_thread_key(&params),
        "mentionIds" => {
            let text = params
                .get("text")
                .and_then(|entry| entry.as_str())
                .unwrap_or_default();
            Ok(json!({"ids": mention_ids(text)}))
        }
        "recent" => recent_select(&params),
        "rateLimitStep" => rate_limit_step(&params),
        "contentPlan" => content_plan(&params),
        "reactPlan" => react_plan(&params),
        "addEmojiPlan" => add_emoji_plan(&params),
        "uploadGate" => upload_gate(&params),
        "downloadGate" => download_gate(&params),
        "answerStep" => answer_step(&params),
        "errorClassifier" => error_classifier(&params),
        other => Err(format!("unknown method {other}")),
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    {
        let mut out = stdout.lock();
        let _ = writeln!(out, "{{\"kind\":\"ready\"}}");
        let _ = out.flush();
    }
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = request
            .get("id")
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        let method = request
            .get("method")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let answer = match dispatch(&method, params) {
            Ok(result) => json!({"id": id, "result": result}),
            Err(message) => json!({"id": id, "error": {"message": message}}),
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{answer}");
        let _ = out.flush();
    }
}
