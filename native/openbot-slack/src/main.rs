use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::sync::OnceLock;

fn re_mention() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<@([A-Z0-9]+)(?:\|[^>]*)?>").expect("mention pattern"))
}

fn re_at_mention() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"@([A-Za-z0-9]+)").expect("at mention pattern"))
}

fn apply_mention_names(texts: &[String], names: &HashMap<String, String>) -> Vec<String> {
    texts
        .iter()
        .map(|text| {
            re_at_mention()
                .replace_all(text, |captures: &regex::Captures| {
                    let id = captures.get(1).map(|matched| matched.as_str()).unwrap_or_default();
                    match names.get(id) {
                        Some(name) if !name.is_empty() => format!("@{name}"),
                        _ => captures[0].to_string(),
                    }
                })
                .to_string()
        })
        .collect()
}

fn author_name_from_profile(params: &Value) -> String {
    let user_id = params.get("userId").and_then(|entry| entry.as_str()).unwrap_or_default();
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    let user = payload.get("user").filter(|entry| entry.is_object());
    let profile = user.and_then(|entry| entry.get("profile")).filter(|entry| entry.is_object());
    let candidates = [
        profile.and_then(|entry| entry.get("display_name")),
        profile.and_then(|entry| entry.get("real_name")),
        user.and_then(|entry| entry.get("real_name")),
        user.and_then(|entry| entry.get("name")),
    ];
    for candidate in candidates {
        if let Some(text) = candidate.and_then(|entry| entry.as_str()) {
            let trimmed = text.trim_matches(|ch: char| js_trim_char(ch));
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    user_id.to_string()
}

fn place_name_from_info(params: &Value) -> String {
    let channel_id = params.get("channelId").and_then(|entry| entry.as_str()).unwrap_or_default();
    let name = params
        .get("payload")
        .and_then(|entry| entry.get("channel"))
        .and_then(|entry| entry.get("name"))
        .and_then(|entry| entry.as_str());
    match name {
        Some(name) => format!("#{name}"),
        None => channel_id.to_string(),
    }
}

fn author_label(params: &Value) -> Option<String> {
    let message = params.get("message").cloned().unwrap_or(Value::Null);
    let bot_user_id = params.get("botUserId").and_then(|entry| entry.as_str()).unwrap_or_default();
    let user_text = message.get("user").and_then(|entry| entry.as_str());
    if user_text == Some(bot_user_id) {
        return Some("OpenBot".to_string());
    }
    if message.get("bot_id").is_some() || user_text.is_none() {
        let profile_name = message
            .get("bot_profile")
            .and_then(|entry| entry.get("name"))
            .and_then(|entry| entry.as_str());
        let name = message
            .get("username")
            .and_then(|entry| entry.as_str())
            .or(profile_name)
            .unwrap_or("a bot");
        return Some(format!("{name} (bot)"));
    }
    None
}

fn temporary_lookup(params: &Value) -> bool {
    let kind = params.get("kind").and_then(|entry| entry.as_str()).unwrap_or_default();
    if kind == "connection" {
        return false;
    }
    if kind != "api" {
        return true;
    }
    match params.get("code").and_then(|entry| entry.as_str()) {
        None => true,
        Some(code) => {
            code.starts_with("http_")
                || matches!(
                    code,
                    "ratelimited" | "internal_error" | "fatal_error" | "service_unavailable" | "request_timeout"
                )
        }
    }
}

fn mention_name_pairs(params: &Value) -> HashMap<String, String> {
    let mut names: HashMap<String, String> = HashMap::new();
    if let Some(pairs) = params.get("names").and_then(|entry| entry.as_array()) {
        for pair in pairs {
            if let Some(pair) = pair.as_array()
                && pair.len() == 2
                && let (Some(id), Some(name)) = (pair[0].as_str(), pair[1].as_str())
            {
                names.insert(id.to_string(), name.to_string());
            }
        }
    }
    names
}

fn text_list_params(params: &Value, key: &str) -> Vec<String> {
    params
        .get(key)
        .and_then(|entry| entry.as_array())
        .map(|array| array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default()
}

fn re_subteam() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<!subteam\^([A-Z0-9]+)(?:\|([^>]+))?>").expect("subteam pattern"))
}

fn re_channel() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<#[A-Z0-9]+\|([^>]*)>").expect("channel pattern"))
}

fn re_everyone() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<!(here|channel|everyone)>").expect("everyone pattern"))
}

fn re_mailto_label() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<mailto:([^|>]+)\|([^>]+)>").expect("mailto label pattern"))
}

fn re_mailto_plain() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<mailto:([^>]+)>").expect("mailto plain pattern"))
}

fn re_link_label() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<(https?:[^|>]+)\|([^>]+)>").expect("link label pattern"))
}

fn re_link_plain() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<(https?:[^>]+)>").expect("link plain pattern"))
}

fn re_leading_mention() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*<@([A-Z0-9]+)(?:\|[^>]*)?>").expect("leading mention pattern"))
}

fn re_pinged() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<@([UW][A-Z0-9]+)>").expect("pinged pattern"))
}

fn re_quote() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^ {0,3}&gt; ?(.*)$").expect("quote pattern"))
}

fn re_heading() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^#{1,6}\s+(.*)$").expect("heading pattern"))
}

fn re_bullet() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)[-*+]\s+(.*)$").expect("bullet pattern"))
}

fn re_bold() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\*\*(.+?)\*\*|__(.+?)__").expect("bold pattern"))
}

fn re_strike() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"~~(.+?)~~").expect("strike pattern"))
}

fn re_link() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)").expect("link pattern"))
}

fn re_restore() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("\u{E001}(\\d+)\u{E001}").expect("restore pattern"))
}

fn re_mention_unwrap() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"&lt;@([UW][A-Z0-9]+)&gt;").expect("mention unwrap pattern"))
}

fn str_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(|entry| entry.as_str())
}

fn plain_text(text: &str, bot_user_id: &str) -> String {
    let without_bot = text.replace(&format!("<@{bot_user_id}>"), "");
    let mentions = re_mention().replace_all(&without_bot, |caps: &regex::Captures| {
        format!("@{}", caps.get(1).map(|matched| matched.as_str()).unwrap_or_default())
    });
    let subteams = re_subteam().replace_all(&mentions, |caps: &regex::Captures| {
        let id = caps.get(1).map(|matched| matched.as_str()).unwrap_or_default();
        match caps.get(2) {
            Some(label) => label.as_str().to_string(),
            None => format!("@group:{id}"),
        }
    });
    let channels = re_channel().replace_all(&subteams, "#$1");
    let everyone = re_everyone().replace_all(&channels, "@$1");
    let mailto_labeled = re_mailto_label().replace_all(&everyone, |caps: &regex::Captures| {
        let address = caps.get(1).map(|matched| matched.as_str()).unwrap_or_default();
        let label = caps.get(2).map(|matched| matched.as_str()).unwrap_or_default();
        if label == address { address.to_string() } else { format!("{label} ({address})") }
    });
    let mailto_plain = re_mailto_plain().replace_all(&mailto_labeled, "$1");
    let links_labeled = re_link_label().replace_all(&mailto_plain, "$2 ($1)");
    let links_plain = re_link_plain().replace_all(&links_labeled, "$1");
    links_plain
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

fn slack_mention_ids(text: &str, bot_user_id: &str) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for captures in re_mention().captures_iter(text) {
        let id = captures.get(1).map(|matched| matched.as_str().to_string()).unwrap_or_default();
        if !id.is_empty() && id != bot_user_id && seen.insert(id.clone()) {
            out.push(id);
        }
    }
    out
}

fn inbound_files(value: Option<&Value>) -> Vec<Value> {
    let Some(Value::Array(files)) = value else { return Vec::new() };
    let mut out: Vec<Value> = Vec::new();
    for file in files {
        if !file.is_object() {
            continue;
        }
        let (Some(id), Some(url)) = (str_field(file, "id"), str_field(file, "url_private_download")) else { continue };
        let name = str_field(file, "name").unwrap_or(id);
        let mime = str_field(file, "mimetype").unwrap_or("application/octet-stream");
        let size = file.get("size").and_then(|entry| entry.as_f64()).unwrap_or(0.0);
        out.push(json!({"id": id, "name": name, "mimeType": mime, "size": size, "url": url}));
    }
    out
}

#[derive(Deserialize)]
struct InboundMessageParams {
    payload: Value,
    #[serde(rename = "workspaceId")]
    workspace_id: String,
    #[serde(rename = "botUserId")]
    bot_user_id: String,
}

fn slack_inbound_message(payload: &Value, workspace_id: &str, bot_user_id: &str) -> Option<Value> {
    if !payload.is_object() || payload.get("team_id").and_then(|entry| entry.as_str()) != Some(workspace_id) {
        return None;
    }
    let event = payload.get("event")?;
    if !event.is_object() {
        return None;
    }
    let channel = str_field(event, "channel")?.to_string();
    let ts = str_field(event, "ts")?.to_string();
    let user = str_field(event, "user")?.to_string();
    if event.get("bot_id").is_some() || user == bot_user_id {
        return None;
    }
    if let Some(subtype) = event.get("subtype")
        && subtype.as_str() != Some("file_share")
    {
        return None;
    }
    let thread_ts = str_field(event, "thread_ts").map(|text| text.to_string());
    let raw_text = str_field(event, "text").unwrap_or_default().to_string();
    let base_text = plain_text(&raw_text, bot_user_id);
    let base_mentions = slack_mention_ids(&raw_text, bot_user_id);
    let files = inbound_files(event.get("files"));
    let event_type = str_field(event, "type").unwrap_or_default().to_string();
    if event_type == "app_mention" {
        let thread_key = thread_ts.clone().unwrap_or_else(|| ts.clone());
        return Some(json!({
            "dedupKey": format!("{channel}:{ts}"),
            "platformChannelId": channel,
            "threadKey": thread_key,
            "target": {"platformChannelId": channel, "replyThreadId": thread_key},
            "platformMessageId": ts,
            "isDirect": false,
            "requiresLink": false,
            "mentioned": true,
            "authorId": user,
            "text": base_text,
            "mentionedUserIds": base_mentions,
            "files": files,
        }));
    }
    if event_type != "message" {
        return None;
    }
    if str_field(event, "channel_type") == Some("im") {
        let thread_key = thread_ts.clone().unwrap_or_else(|| ts.clone());
        return Some(json!({
            "dedupKey": format!("{channel}:{ts}"),
            "platformChannelId": channel,
            "threadKey": thread_key,
            "target": {"platformChannelId": channel, "replyThreadId": thread_key},
            "platformMessageId": ts,
            "isDirect": true,
            "requiresLink": false,
            "authorId": user,
            "text": base_text,
            "mentionedUserIds": base_mentions,
            "files": files,
        }));
    }
    let thread_ts = thread_ts?;
    if thread_ts == ts {
        return None;
    }
    if raw_text.contains(&format!("<@{bot_user_id}>")) {
        return None;
    }
    if let Some(captures) = re_leading_mention().captures(&raw_text)
        && captures.get(1).map(|matched| matched.as_str()) != Some(bot_user_id)
    {
        return None;
    }
    Some(json!({
        "dedupKey": format!("{channel}:{ts}"),
        "platformChannelId": channel,
        "threadKey": thread_ts,
        "target": {"platformChannelId": channel, "replyThreadId": thread_ts},
        "platformMessageId": ts,
        "isDirect": false,
        "requiresLink": true,
        "authorId": user,
        "text": base_text,
        "mentionedUserIds": base_mentions,
        "files": files,
    }))
}

#[derive(Deserialize)]
struct InboundActionParams {
    payload: Value,
    #[serde(rename = "workspaceId")]
    workspace_id: String,
}

fn slack_inbound_action(payload: &Value, workspace_id: &str) -> Option<Value> {
    if !payload.is_object() || payload.get("type").and_then(|entry| entry.as_str()) != Some("block_actions") {
        return None;
    }
    let team = payload.get("team")?;
    if !team.is_object() || team.get("id").and_then(|entry| entry.as_str()) != Some(workspace_id) {
        return None;
    }
    let user_id = str_field(payload.get("user")?, "id")?.to_string();
    let channel_id = str_field(payload.get("channel")?, "id")?.to_string();
    let message = payload.get("message")?;
    if !message.is_object() {
        return None;
    }
    let message_ts = str_field(message, "ts")?.to_string();
    let action = payload.get("actions")?.as_array()?.first()?;
    if !action.is_object() {
        return None;
    }
    let value = str_field(action, "value")?.to_string();
    let target = json!({
        "platformChannelId": channel_id,
        "replyThreadId": str_field(message, "thread_ts").map(|text| text.to_string()),
    });
    let action_id = str_field(action, "action_id").unwrap_or_default();
    match action_id {
        "openbot_accept" => Some(json!({"type": "approval", "decision": "accept", "token": value, "actorId": user_id, "target": target, "platformMessageId": message_ts})),
        "openbot_decline" => Some(json!({"type": "approval", "decision": "decline", "token": value, "actorId": user_id, "target": target, "platformMessageId": message_ts})),
        "openbot_stop" => Some(json!({"type": "stop", "token": value, "actorId": user_id, "target": target, "platformMessageId": message_ts})),
        _ => None,
    }
}

fn escape_slack(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn block_mrkdwn(line: &str) -> String {
    if let Some(captures) = re_quote().captures(line) {
        return format!("> {}", captures.get(1).map(|matched| matched.as_str()).unwrap_or_default());
    }
    if let Some(captures) = re_heading().captures(line) {
        return format!("**{}**", captures.get(1).map(|matched| matched.as_str()).unwrap_or_default());
    }
    if let Some(captures) = re_bullet().captures(line) {
        let indent = captures.get(1).map(|matched| matched.as_str()).unwrap_or_default();
        let rest = captures.get(2).map(|matched| matched.as_str()).unwrap_or_default();
        return format!("{indent}• {rest}");
    }
    line.to_string()
}

fn is_word_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn italic_convert(part: &str) -> String {
    let chars: Vec<char> = part.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '*' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let prev_ok = index == 0 || !(is_word_char(chars[index - 1]) || chars[index - 1] == '*');
        let next_ok = index + 1 < chars.len() && !chars[index + 1].is_whitespace();
        if !prev_ok || !next_ok {
            out.push('*');
            index += 1;
            continue;
        }
        let mut closing: Option<usize> = None;
        let mut cursor = index + 2;
        while cursor < chars.len() {
            if chars[cursor] == '*' && !chars[cursor - 1].is_whitespace() {
                let after_ok = cursor + 1 >= chars.len() || !(is_word_char(chars[cursor + 1]) || chars[cursor + 1] == '*');
                if after_ok {
                    closing = Some(cursor);
                    break;
                }
            }
            cursor += 1;
        }
        match closing {
            Some(end) => {
                out.push('_');
                out.extend(&chars[index + 1..end]);
                out.push('_');
                index = end + 1;
            }
            None => {
                out.push('*');
                index += 1;
            }
        }
    }
    out
}

enum Segment {
    Code(String),
    Text(String),
}

fn split_code_spans(part: &str) -> Vec<Segment> {
    let chars: Vec<char> = part.chars().collect();
    let mut segments: Vec<Segment> = Vec::new();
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
            if let Some(end) = closing {
                if text_start < index {
                    segments.push(Segment::Text(chars[text_start..index].iter().collect()));
                }
                segments.push(Segment::Code(chars[index..=end].iter().collect()));
                index = end + 1;
                text_start = index;
                continue;
            }
        }
        index += 1;
    }
    if text_start < chars.len() {
        segments.push(Segment::Text(chars[text_start..].iter().collect()));
    }
    segments
}

fn split_tags(part: &str) -> Vec<(bool, String)> {
    let chars: Vec<char> = part.chars().collect();
    let mut segments: Vec<(bool, String)> = Vec::new();
    let mut text_start = 0;
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '<' {
            let mut cursor = index + 1;
            let mut closing: Option<usize> = None;
            while cursor < chars.len() {
                if chars[cursor] == '>' {
                    closing = Some(cursor);
                    break;
                }
                cursor += 1;
            }
            if let Some(end) = closing {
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

fn inline_transform(part: &str, user_mentions: bool) -> String {
    let mut bold: Vec<String> = Vec::new();
    let protected_text = re_bold().replace_all(part, |caps: &regex::Captures| {
        let content = caps.get(1).or_else(|| caps.get(2)).map(|matched| matched.as_str().to_string()).unwrap_or_default();
        let placeholder = format!("\u{E001}{}\u{E001}", bold.len());
        bold.push(content);
        placeholder
    });
    let italic = italic_convert(&protected_text);
    let struck = re_strike().replace_all(&italic, |caps: &regex::Captures| {
        format!("~{}~", caps.get(1).map(|matched| matched.as_str()).unwrap_or_default())
    });
    let linked = re_link().replace_all(&struck, |caps: &regex::Captures| {
        format!("<{}|{}>", caps.get(2).map(|matched| matched.as_str()).unwrap_or_default(), caps.get(1).map(|matched| matched.as_str()).unwrap_or_default())
    });
    let restored = re_restore().replace_all(&linked, |caps: &regex::Captures| {
        let index: usize = caps.get(1).and_then(|matched| matched.as_str().parse().ok()).unwrap_or(usize::MAX);
        format!("*{}*", bold.get(index).map(|text| text.as_str()).unwrap_or("undefined"))
    });
    if !user_mentions {
        return restored.to_string();
    }
    let mut out = String::new();
    for (is_tag, segment) in split_tags(&restored) {
        if is_tag {
            out.push_str(&segment);
        } else {
            out.push_str(&re_mention_unwrap().replace_all(&segment, "<@$1>"));
        }
    }
    out
}

fn inline_mrkdwn(line: &str, user_mentions: bool) -> String {
    let mut out = String::new();
    for segment in split_code_spans(line) {
        match segment {
            Segment::Code(text) => out.push_str(&text),
            Segment::Text(text) => out.push_str(&inline_transform(&text, user_mentions)),
        }
    }
    out
}

fn slack_mrkdwn(markdown: &str, user_mentions: bool) -> String {
    let escaped = escape_slack(markdown);
    let mut in_fence = false;
    let mut lines: Vec<String> = Vec::new();
    for line in escaped.split('\n') {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            lines.push("```".to_string());
        } else if in_fence {
            lines.push(line.to_string());
        } else {
            lines.push(inline_mrkdwn(&block_mrkdwn(line), user_mentions));
        }
    }
    lines.join("\n")
}

fn slack_pinged_users(markdown: &str) -> Vec<String> {
    let rendered = slack_mrkdwn(markdown, true);
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for captures in re_pinged().captures_iter(&rendered) {
        let id = captures.get(1).map(|matched| matched.as_str().to_string()).unwrap_or_default();
        if seen.insert(id.clone()) {
            out.push(id);
        }
    }
    out
}

fn hard_split(line: &str, size: usize) -> Vec<&str> {
    let mut parts: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut units = 0;
    for (index, ch) in line.char_indices() {
        let width = ch.len_utf16();
        if units > 0 && units + width > size {
            parts.push(&line[start..index]);
            start = index;
            units = 0;
        }
        units += width;
    }
    if start < line.len() {
        parts.push(&line[start..]);
    }
    parts
}

const FENCE: &str = "```";
const FENCE_RESERVE: usize = FENCE.len() + 1;

fn js_trim_char(ch: char) -> bool {
    matches!(ch, '\t'..='\r' | ' ' | '\u{00a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

fn chunk_blank(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
}

fn chunk_flush(current: &mut String, chunks: &mut Vec<String>, in_fence: bool) {
    if !chunk_blank(current) {
        if in_fence {
            current.push('\n');
            current.push_str(FENCE);
        }
        chunks.push(std::mem::take(current));
    }
    current.clear();
    if in_fence {
        current.push_str(FENCE);
    }
}

fn chunk_markdown(text: &str, limit: usize) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_units = 0;
    let mut in_fence = false;
    for line in text.split('\n') {
        let stripped = line.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
        let toggles_fence = stripped.starts_with(FENCE);
        let after_line = in_fence != toggles_fence;
        let allowance = if after_line { FENCE_RESERVE } else { 0 };
        let split_size = limit.saturating_sub(allowance + if in_fence { FENCE_RESERVE } else { 0 });
        let pieces: Vec<&str> = if line.len() > split_size { hard_split(line, split_size) } else { vec![line] };
        for (index, piece) in pieces.into_iter().enumerate() {
            let units = piece.encode_utf16().count();
            let mut newline = index == 0 && !current.is_empty();
            if current_units + usize::from(newline) + units + allowance > limit {
                chunk_flush(&mut current, &mut chunks, in_fence);
                current_units = current.len();
                newline = !current.is_empty();
            }
            if newline {
                current.push('\n');
                current_units += 1;
            }
            current.push_str(piece);
            current_units += units;
        }
        in_fence = after_line;
    }
    if !chunk_blank(&current) && (!in_fence || current != FENCE) {
        chunks.push(current);
    }
    if chunks.is_empty() { vec![String::new()] } else { chunks }
}

#[derive(Deserialize)]
struct ChunksParams {
    text: String,
    #[serde(default)]
    limit: Option<usize>,
}

const AUTH_ERRORS: [&str; 5] = ["invalid_auth", "not_authed", "token_revoked", "token_expired", "account_inactive"];

fn api_error(method: &str, code: &str) -> Value {
    let kind = if AUTH_ERRORS.contains(&code) { "auth" } else { "api" };
    json!({"kind": kind, "method": method, "code": code})
}

fn invalid_native_reply() -> Value {
    json!({"tag": "io", "message": "Invalid native Slack reply."})
}

fn outcome_from_error(error: Value, fallback_method: &str) -> Value {
    let Some(object) = error.as_object() else {
        return invalid_native_reply();
    };
    let kind = object.get("kind").and_then(Value::as_str);
    let code = object.get("code").and_then(Value::as_str);
    if kind == Some("auth")
        && let Some(code) = code
    {
        return json!({"tag": "auth", "code": code});
    }
    if kind == Some("api")
        && let Some(code) = code
    {
        let method = object.get("method").and_then(Value::as_str).unwrap_or(fallback_method);
        return json!({"tag": "api", "method": method, "code": code});
    }
    if kind == Some("io") {
        let message = object
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("The native Slack call failed.");
        return json!({"tag": "io", "message": message});
    }
    invalid_native_reply()
}

fn slack_api_method(method: &str) -> &'static str {
    match method {
        "identify" => "auth.test",
        "downloadFile" => "files.download",
        "uploadBytes" => "files.upload",
        "readHistory" => "conversations.replies",
        "readRecent" => "conversations.history",
        "readPlaces" => "users.conversations",
        "readPlace" => "conversations.info",
        "readJoinPublicPlaces" => "conversations.list",
        "writePost" | "writePostAnswer" => "chat.postMessage",
        "writeEdit" => "chat.update",
        "writeRemove" => "chat.delete",
        "writePostPrivate" => "chat.postEphemeral",
        "writeReact" | "writeAddEmoji" => "reactions.add",
        "writeUpload" => "files.completeUploadExternal",
        "lookupAuthorName" => "users.info",
        _ => "",
    }
}

fn api_success_outcome(value: Value) -> Value {
    let Some(object) = value.as_object() else {
        return invalid_native_reply();
    };
    let Some(payload) = object.get("payload") else {
        return invalid_native_reply();
    };
    let Some(scopes) = object.get("scopes").and_then(Value::as_array) else {
        return invalid_native_reply();
    };
    let Some(waits) = object.get("rateLimitWaitsMs").and_then(Value::as_array) else {
        return invalid_native_reply();
    };
    if !payload.is_object() || !scopes.iter().all(Value::is_string) || !waits.iter().all(Value::is_number) {
        return invalid_native_reply();
    }
    json!({
        "tag": "ok",
        "payload": payload.clone(),
        "scopes": scopes.clone(),
        "rateLimitWaitsMs": waits.clone(),
    })
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month as u32, day as u32)
}

fn js_iso_time(ms: f64) -> Option<String> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return None;
    }
    let time = ms.trunc() as i64;
    let days = time.div_euclid(86_400_000);
    let day_ms = time.rem_euclid(86_400_000);
    let hours = day_ms / 3_600_000;
    let minutes = (day_ms % 3_600_000) / 60_000;
    let seconds = (day_ms % 60_000) / 1_000;
    let millis = day_ms % 1_000;
    let (year, month, day) = civil_from_days(days);
    let year_text = if (0..=9_999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -year)
    } else {
        format!("+{year:06}")
    };
    Some(format!(
        "{year_text}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}.{millis:03}Z"
    ))
}

fn finalize_entries(payload: &Value) -> Option<Value> {
    let entries = payload.get("entries")?.as_array()?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let id = entry.get("id")?.as_str()?;
        let author_name = entry.get("authorName")?.as_str()?;
        let text = entry.get("text")?.as_str()?;
        let sent_at_ms = entry.get("sentAtMs").and_then(Value::as_f64)?;
        let sent_at = js_iso_time(sent_at_ms)?;
        out.push(json!({
            "id": id,
            "authorName": author_name,
            "text": text,
            "sentAt": sent_at,
        }));
    }
    Some(Value::Array(out))
}

fn finalize_request_payload(method: &str, payload: &Value) -> Option<Value> {
    let object = payload.as_object()?;
    match method {
        "readHistory" | "readRecent" => finalize_entries(payload),
        "readPlaces" => {
            let places = object.get("places")?;
            places.is_array().then(|| places.clone())
        }
        "readPlace" => {
            let place = object.get("place")?;
            (place.is_null() || place.is_object()).then(|| place.clone())
        }
        "readJoinPublicPlaces" | "writeRemove" | "writePostPrivate" | "writeReact" | "writeAddEmoji" => {
            Some(Value::Bool(true))
        }
        "writePost" | "writeEdit" | "writePostAnswer" => {
            let message_id = object.get("messageId")?.as_str()?;
            Some(Value::String(message_id.to_string()))
        }
        "writeUpload" => {
            let skipped = object.get("skipped")?;
            let items = skipped.as_array()?;
            items.iter().all(Value::is_string).then(|| skipped.clone())
        }
        "lookupAuthorName" => {
            let name = object.get("name")?;
            let temporary = object.get("temporary")?;
            if !name.is_string() || !temporary.is_boolean() {
                return None;
            }
            Some(json!({"name": name.as_str()?, "temporary": temporary.as_bool()?}))
        }
        _ => None,
    }
}

fn slack_request_outcome(method: &str, result: Result<Value, Value>, fallback: &str) -> Value {
    match result {
        Err(error) => outcome_from_error(error, fallback),
        Ok(value) => {
            if matches!(method, "apiCall" | "downloadFile" | "uploadBytes") {
                return api_success_outcome(value);
            }
            if method == "identify" {
                let Some(object) = value.as_object() else {
                    return invalid_native_reply();
                };
                let Some(identity) = object.get("identity") else {
                    return invalid_native_reply();
                };
                let Some(waits) = object.get("rateLimitWaitsMs") else {
                    return invalid_native_reply();
                };
                if !identity.is_object() || !waits.is_array() {
                    return invalid_native_reply();
                }
                return json!({"tag": "ok", "value": value});
            }
            let Some(payload) = value.get("payload") else {
                return invalid_native_reply();
            };
            match finalize_request_payload(method, payload) {
                Some(mapped) => json!({"tag": "ok", "value": mapped}),
                None => invalid_native_reply(),
            }
        }
    }
}

fn api_call(params: Value) -> Result<Value, Value> {
    let token = params.get("token").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let origin = params.get("origin").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let method = params.get("method").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let retries = params.get("rateLimitRetries").and_then(|entry| entry.as_u64()).unwrap_or(3);
    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Some(object) = params.get("params").and_then(|entry| entry.as_object()) {
        for (key, value) in object {
            if value.is_null() {
                continue;
            }
            let text = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            pairs.push((key.clone(), text));
        }
    }
    let agent = transfer_agent();
    let (payload, scopes, waits) = slack_request(&agent, &token, &origin, &method, &pairs, retries)?;
    Ok(json!({"payload": payload, "scopes": scopes, "rateLimitWaitsMs": waits}))
}

fn identify(params: Value) -> Result<Value, Value> {
    let token = params.get("token").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let origin = params.get("origin").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let retries = params.get("rateLimitRetries").and_then(|entry| entry.as_u64()).unwrap_or(3);
    let required: Vec<String> = params
        .get("requiredScopes")
        .and_then(|entry| entry.as_array())
        .map(|array| array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let agent = transfer_agent();
    let (payload, scopes, mut waits) = slack_request(&agent, &token, &origin, "auth.test", &[], retries)?;
    let field = |key: &str| payload.get(key).and_then(|entry| entry.as_str()).map(|text| text.to_string());
    let (Some(workspace_id), Some(bot_user_id), Some(bot_id)) = (field("team_id"), field("user_id"), field("bot_id"))
    else {
        return Err(api_error("auth.test", "not_a_bot_token"));
    };
    let workspace_name = field("team").unwrap_or_else(|| workspace_id.clone());
    let missing_scopes: Vec<String> = required.iter().filter(|scope| !scopes.contains(scope)).cloned().collect();
    let bot_pairs = [("bot".to_string(), bot_id.clone())];
    let (bot_payload, _, bot_waits) = slack_request(&agent, &token, &origin, "bots.info", &bot_pairs, retries)?;
    waits.extend(bot_waits);
    let app_id = bot_payload
        .get("bot")
        .and_then(|entry| entry.get("app_id"))
        .and_then(|entry| entry.as_str())
        .unwrap_or_default()
        .to_string();
    Ok(json!({
        "identity": {
            "workspaceId": workspace_id,
            "workspaceName": workspace_name,
            "botUserId": bot_user_id,
            "appId": app_id,
            "missingScopes": missing_scopes,
        },
        "rateLimitWaitsMs": waits,
    }))
}

fn slack_request(
    agent: &ureq::Agent,
    token: &str,
    origin: &str,
    method: &str,
    pairs: &[(String, String)],
    retries: u64,
) -> Result<(Value, Vec<String>, Vec<u64>), Value> {
    let url = format!("{origin}/api/{method}");
    let mut waits: Vec<u64> = Vec::new();
    for attempt in 0..=retries {
        let mut request = agent.post(&url);
        if !token.is_empty() {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let sent = request.send_form(pairs.iter().map(|(key, value)| (key.as_str(), value.as_str())));
        let mut response = match sent {
            Ok(response) => response,
            Err(error) => return Err(json!({"kind": "io", "message": error.to_string()})),
        };
        let status = response.status().as_u16();
        if status == 429 && attempt < retries {
            let header = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("1")
                .to_string();
            let seconds: f64 = header.trim().parse().unwrap_or(1.0);
            let wait_ms = if seconds.is_finite() && seconds > 0.0 { (seconds * 1000.0) as u64 } else { 1000 };
            let wait_ms = wait_ms.max(1);
            waits.push(wait_ms);
            let _ = response.body_mut().read_to_vec();
            std::thread::sleep(std::time::Duration::from_millis(wait_ms));
            continue;
        }
        if (300..400).contains(&status) {
            return Err(json!({"kind": "io", "message": "redirect"}));
        }
        let scopes: Vec<String> = response
            .headers()
            .get("x-oauth-scopes")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .split(',')
            .map(|scope| scope.trim().to_string())
            .filter(|scope| !scope.is_empty())
            .collect();
        let bytes = response.body_mut().read_to_vec().map_err(|error| json!({"kind": "io", "message": error.to_string()}))?;
        let text = String::from_utf8_lossy(&bytes);
        let payload: Value = match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => value,
            _ => return Err(api_error(method, &format!("http_{status}"))),
        };
        if payload.get("ok").and_then(|entry| entry.as_bool()) != Some(true) {
            let code = payload
                .get("error")
                .and_then(|entry| entry.as_str())
                .map(|text| text.to_string())
                .unwrap_or_else(|| format!("http_{status}"));
            return Err(api_error(method, &code));
        }
        return Ok((payload, scopes, waits));
    }
    Err(json!({"kind": "io", "message": "rate limit retries exhausted"}))
}

fn split_origin(value: &str) -> Option<(String, String)> {
    let (scheme, rest) = value.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if scheme.is_empty()
        || !scheme.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_alphabetic() || (index > 0 && (byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')))
        })
        || authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority.chars().any(char::is_whitespace)
    {
        return None;
    }
    Some((scheme.to_string(), authority.to_string()))
}

fn slack_https_host(authority: &str) -> Option<String> {
    if authority.starts_with('[') || authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if let Some(port) = port
        && port != "443"
    {
        return None;
    }
    let lowered = host.to_ascii_lowercase();
    if lowered.is_empty()
        || lowered.starts_with('.')
        || lowered.ends_with('.')
        || lowered.split('.').any(str::is_empty)
    {
        return None;
    }
    Some(lowered)
}

fn trusted_url(url: &str, origin: &str) -> Result<bool, Value> {
    if origin != "https://slack.com" {
        let url_origin = split_origin(url);
        let expected = split_origin(origin)
            .ok_or_else(|| json!({"kind": "io", "message": "invalid origin"}))?;
        return Ok(match url_origin {
            Some((scheme, authority)) => {
                scheme.eq_ignore_ascii_case(&expected.0) && authority.eq_ignore_ascii_case(&expected.1)
            }
            None => false,
        });
    }
    let Some((scheme, authority)) = split_origin(url) else { return Ok(false) };
    if !scheme.eq_ignore_ascii_case("https") {
        return Ok(false);
    }
    let Some(host) = slack_https_host(&authority) else { return Ok(false) };
    Ok(host == "slack.com" || host.ends_with(".slack.com"))
}

fn has_url_scheme(location: &str) -> bool {
    let Some((scheme, _)) = location.split_once("://") else {
        return false;
    };
    !scheme.is_empty()
        && scheme.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_alphabetic() || (index > 0 && (byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.')))
        })
}

fn resolve_redirect(current: &str, location: &str) -> String {
    if has_url_scheme(location) {
        return location.to_string();
    }
    if let Some(rest) = location.strip_prefix("//") {
        let scheme = current.split("://").next().unwrap_or("https");
        return format!("{scheme}://{rest}");
    }
    if location.starts_with('/') {
        if let Some((scheme, authority)) = split_origin(current) {
            return format!("{scheme}://{authority}{location}");
        }
        return location.to_string();
    }
    let base = current.split(['?', '#']).next().unwrap_or(current);
    match base.rfind('/') {
        Some(index) => format!("{}{}", &base[..=index], location),
        None => location.to_string(),
    }
}

fn transfer_agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .build(),
    )
}

fn download_file(params: Value) -> Result<Value, Value> {
    let token = params.get("token").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let origin = params.get("origin").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let destination = params.get("destination").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let max_bytes = params.get("maxBytes").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let io_error = |message: String| json!({"kind": "io", "message": message});
    let mut current = params.get("url").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let agent = transfer_agent();
    let mut opened = false;
    let outcome: Result<u64, Value> = (|| {
        for redirects in 0.. {
            if !trusted_url(&current, &origin)? {
                return Err(api_error("files.download", "untrusted_file_url"));
            }
            let request = agent.get(&current).header("authorization", format!("Bearer {token}"));
            let mut response = request.call().map_err(|error| io_error(error.to_string()))?;
            let status = response.status().as_u16();
            if (300..400).contains(&status) {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|value| value.to_str().ok())
                    .map(|text| text.to_string());
                match location {
                    Some(location) if redirects < 3 => {
                        current = resolve_redirect(&current, &location);
                        continue;
                    }
                    _ => return Err(api_error("files.download", "redirect")),
                }
            }
            if !(200..300).contains(&status) {
                return Err(api_error("files.download", &format!("http_{status}")));
            }
            let declared = response
                .headers()
                .get("content-length")
                .and_then(|value| value.to_str().ok())
                .and_then(|text| text.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if declared > max_bytes {
                return Err(api_error("files.download", "too_large"));
            }
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&destination).map_err(|error| io_error(error.to_string()))?;
            opened = true;
            let written = {
                use std::io::Read;
                let mut limited = response.body_mut().as_reader().take(max_bytes.saturating_add(1));
                std::io::copy(&mut limited, &mut file)
            }
            .map_err(|error| io_error(error.to_string()))?;
            if written > max_bytes {
                return Err(api_error("files.download", "too_large"));
            }
            return Ok(written);
        }
        Err(api_error("files.download", "redirect"))
    })();
    match outcome {
        Ok(written) => Ok(json!({"payload": {"bytesWritten": written}, "scopes": [], "rateLimitWaitsMs": []})),
        Err(error) => {
            if opened {
                let _ = std::fs::remove_file(&destination);
            }
            Err(error)
        }
    }
}

fn upload_bytes(params: Value) -> Result<Value, Value> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let origin = params.get("origin").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let url = params.get("url").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let mime = params.get("mimeType").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let encoded = params.get("bytesBase64").and_then(|entry| entry.as_str()).unwrap_or_default();
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| json!({"kind": "io", "message": "invalid upload bytes"}))?;
    let agent = transfer_agent();
    post_raw_bytes(&agent, &url, &bytes, &mime, &origin)?;
    Ok(json!({"payload": {}, "scopes": [], "rateLimitWaitsMs": []}))
}

fn post_raw_bytes(agent: &ureq::Agent, url: &str, bytes: &[u8], mime: &str, origin: &str) -> Result<(), Value> {
    if !trusted_url(url, origin)? {
        return Err(api_error("files.upload", "untrusted_upload_url"));
    }
    let content_type = if mime.is_empty() { "application/octet-stream" } else { mime };
    let mut response = agent
        .post(url)
        .header("content-type", content_type)
        .send(bytes.to_vec())
        .map_err(|error| json!({"kind": "io", "message": error.to_string()}))?;
    let status = response.status().as_u16();
    let _ = response.body_mut().read_to_vec();
    if (300..400).contains(&status) {
        return Err(json!({"kind": "io", "message": "redirect"}));
    }
    if !(200..300).contains(&status) {
        return Err(api_error("files.upload", &format!("http_{status}")));
    }
    Ok(())
}

fn param_str(params: &Value, key: &str) -> String {
    params.get(key).and_then(|entry| entry.as_str()).unwrap_or_default().to_string()
}

fn param_opt_str(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(|entry| entry.as_str()).map(|text| text.to_string())
}

fn make_pairs(list: &[(&str, String)]) -> Vec<(String, String)> {
    list.iter().map(|(key, value)| (key.to_string(), value.clone())).collect()
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().map(|text| text != 0.0).unwrap_or(false),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

fn js_number(text: &str) -> f64 {
    let trimmed = text.trim_matches(|ch: char| js_trim_char(ch));
    if trimmed.is_empty() {
        return 0.0;
    }
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).map(|value| value as f64).unwrap_or(f64::NAN);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn js_number_text(value: f64) -> String {
    if value.is_finite() && value == value.trunc() && value.abs() < 9_007_199_254_740_992.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn js_slice_tail(items: Vec<Value>, limit: f64) -> Vec<Value> {
    let len = items.len() as f64;
    let raw = if limit.is_nan() { 0.0 } else { -limit.trunc() };
    let relative = if raw < 0.0 { len + raw } else { raw };
    let start = if relative < 0.0 {
        0.0
    } else if relative > len {
        len
    } else {
        relative
    };
    items.into_iter().skip(start as usize).collect()
}

fn response_message_values(payload: &Value) -> Vec<Value> {
    match payload.get("messages") {
        Some(Value::Array(items)) => items.iter().filter(|item| item.is_object()).cloned().collect(),
        _ => Vec::new(),
    }
}

fn next_cursor(payload: &Value) -> Option<String> {
    payload
        .get("response_metadata")
        .and_then(|meta| meta.get("next_cursor"))
        .and_then(|entry| entry.as_str())
        .filter(|text| !text.is_empty())
        .map(|text| text.to_string())
}

fn user_display_name(
    agent: &ureq::Agent,
    token: &str,
    origin: &str,
    user_id: &str,
    cache: &mut HashMap<String, String>,
) -> String {
    if let Some(name) = cache.get(user_id) {
        return name.clone();
    }
    let name = match slack_request(agent, token, origin, "users.info", &make_pairs(&[("user", user_id.to_string())]), 3) {
        Ok((payload, _, _)) => {
            let user = payload.get("user").filter(|entry| entry.is_object());
            let profile = user.and_then(|entry| entry.get("profile")).filter(|entry| entry.is_object());
            let candidates: Vec<Option<&Value>> = vec![
                profile.and_then(|entry| entry.get("display_name")),
                profile.and_then(|entry| entry.get("real_name")),
                user.and_then(|entry| entry.get("real_name")),
                user.and_then(|entry| entry.get("name")),
            ];
            let mut found = user_id.to_string();
            for candidate in candidates {
                if let Some(text) = candidate.and_then(|entry| entry.as_str())
                    && !text.trim().is_empty()
                {
                    found = text.trim().to_string();
                    break;
                }
            }
            found
        }
        Err(_) => user_id.to_string(),
    };
    cache.insert(user_id.to_string(), name.clone());
    name
}

fn author_for(
    agent: &ureq::Agent,
    token: &str,
    origin: &str,
    bot_user_id: &str,
    message: &Value,
    cache: &mut HashMap<String, String>,
) -> String {
    let user = message.get("user");
    if user.and_then(|entry| entry.as_str()) == Some(bot_user_id) {
        return "OpenBot".to_string();
    }
    if message.get("bot_id").is_some() || user.and_then(|entry| entry.as_str()).is_none() {
        let profile = message.get("bot_profile").filter(|entry| entry.is_object());
        let name = message
            .get("username")
            .and_then(|entry| entry.as_str())
            .or_else(|| profile.and_then(|entry| entry.get("name")).and_then(|entry| entry.as_str()))
            .unwrap_or("a bot");
        return format!("{name} (bot)");
    }
    user_display_name(agent, token, origin, user.and_then(|entry| entry.as_str()).unwrap_or_default(), cache)
}

fn attached_files_text(files: Option<&Value>) -> String {
    let Some(Value::Array(items)) = files else { return String::new() };
    let mut names: Vec<String> = Vec::new();
    for file in items.iter().filter(|item| item.is_object()) {
        for key in ["name", "title", "id"] {
            if let Some(text) = file.get(key).and_then(|entry| entry.as_str()) {
                let mut collapsed = String::new();
                let mut in_run = false;
                for ch in text.chars() {
                    if ch == '\r' || ch == '\n' {
                        if !in_run {
                            collapsed.push(' ');
                        }
                        in_run = true;
                    } else {
                        collapsed.push(ch);
                        in_run = false;
                    }
                }
                let cleaned = collapsed.trim_matches(|ch: char| js_trim_char(ch));
                if !cleaned.is_empty() {
                    names.push(cleaned.to_string());
                    break;
                }
            }
        }
    }
    if names.is_empty() {
        String::new()
    } else {
        format!("(Attached files: {})", names.join(", "))
    }
}

fn entries_for(
    agent: &ureq::Agent,
    token: &str,
    origin: &str,
    bot_user_id: &str,
    messages: &[Value],
    with_reply_counts: bool,
    names_cache: &mut HashMap<String, String>,
) -> Vec<Value> {
    let raw: Vec<String> = messages
        .iter()
        .map(|message| message.get("text").and_then(|entry| entry.as_str()).unwrap_or_default().to_string())
        .collect();
    let plain_texts: Vec<String> = raw.iter().map(|text| plain_text(text, bot_user_id)).collect();
    let mut mention_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for text in &raw {
        for id in slack_mention_ids(text, bot_user_id) {
            if seen.insert(id.clone()) {
                mention_ids.push(id);
            }
        }
    }
    mention_ids.truncate(20);
    let mut names: HashMap<String, String> = HashMap::new();
    let started = std::time::Instant::now();
    for id in &mention_ids {
        if started.elapsed() > std::time::Duration::from_millis(1_500) {
            names.clear();
            break;
        }
        let resolved = user_display_name(agent, token, origin, id, names_cache);
        let collapsed = resolved.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() && collapsed != *id {
            names.insert(id.clone(), collapsed);
        }
    }
    let mut entries: Vec<Value> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let ts = message.get("ts").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
        let plain = plain_texts.get(index).cloned().unwrap_or_default();
        let with_names = if names.is_empty() {
            plain
        } else {
            static MENTION_RE: OnceLock<Regex> = OnceLock::new();
            let pattern = MENTION_RE.get_or_init(|| Regex::new(r"@([A-Za-z0-9]+)").expect("mention token pattern"));
            pattern
                .replace_all(&plain, |caps: &regex::Captures| {
                    let id = caps.get(1).map(|matched| matched.as_str()).unwrap_or_default();
                    match names.get(id) {
                        Some(name) => format!("@{name}"),
                        None => caps.get(0).map(|matched| matched.as_str().to_string()).unwrap_or_default(),
                    }
                })
                .to_string()
        };
        let mut text_parts: Vec<String> = vec![with_names];
        let files_text = attached_files_text(message.get("files"));
        if !files_text.is_empty() {
            text_parts.push(files_text);
        }
        let mut text = text_parts.join("\n");
        let replies = if with_reply_counts {
            message.get("reply_count").and_then(|entry| entry.as_f64()).unwrap_or(0.0)
        } else {
            0.0
        };
        if replies != 0.0 {
            text = format!("{text} (thread with {replies} replies)");
        }
        let sent_at_ms = ts.trim().parse::<f64>().ok().map(|seconds| seconds * 1000.0);
        let author = author_for(agent, token, origin, bot_user_id, message, names_cache);
        entries.push(json!({"id": ts, "authorName": author, "text": text, "sentAtMs": sent_at_ms}));
    }
    entries.sort_by(|left, right| {
        let left_num = left.get("id").and_then(|entry| entry.as_str()).unwrap_or_default().trim().parse::<f64>().unwrap_or(f64::NAN);
        let right_num = right.get("id").and_then(|entry| entry.as_str()).unwrap_or_default().trim().parse::<f64>().unwrap_or(f64::NAN);
        left_num.partial_cmp(&right_num).unwrap_or(std::cmp::Ordering::Equal)
    });
    entries
}

fn lookup_author_name(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let user_id = param_str(&params, "userId");
    let agent = transfer_agent();
    match slack_request(&agent, &token, &origin, "users.info", &make_pairs(&[("user", user_id.clone())]), 3) {
        Ok((payload, _, _)) => {
            let name = author_name_from_profile(&json!({"payload": payload, "userId": user_id}));
            ok_read(json!({"name": name, "temporary": false}))
        }
        Err(error) => {
            let kind = error.get("kind").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            if kind == "auth" {
                return ok_read(json!({"name": user_id, "temporary": false}));
            }
            let code = error.get("code").and_then(|entry| entry.as_str()).map(|text| text.to_string());
            let lookup_kind = if kind == "api" { "api" } else { "other" };
            let temporary = temporary_lookup(&json!({"kind": lookup_kind, "code": code}));
            ok_read(json!({"name": user_id, "temporary": temporary}))
        }
    }
}

fn ok_read(payload: Value) -> Result<Value, Value> {
    Ok(json!({"payload": payload, "scopes": [], "rateLimitWaitsMs": []}))
}

fn history_messages(payload: &Value, bot_user_id: &str, before_id: &str, after_id: Option<&str>) -> Vec<Value> {
    let before_num = js_number(before_id);
    let after_num = after_id.filter(|text| !text.is_empty()).map(js_number);
    response_message_values(payload)
        .into_iter()
        .filter(|message| {
            let ts = message.get("ts").and_then(|entry| entry.as_str());
            let user = message.get("user").and_then(|entry| entry.as_str());
            let (Some(ts), Some(user)) = (ts, user) else { return false };
            if user == bot_user_id || message.get("bot_id").is_some() {
                return false;
            }
            let value = js_number(ts);
            value < before_num && after_num.map(|after| !(value <= after)).unwrap_or(true)
        })
        .collect()
}

fn read_history(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let bot_user_id = param_str(&params, "botUserId");
    let before_id = param_str(&params, "beforeId");
    let after_id = param_opt_str(&params, "afterId");
    let agent = transfer_agent();
    let mut pairs = make_pairs(&[
        ("channel", param_str(&params, "channelId")),
        ("ts", param_str(&params, "threadKey")),
        ("latest", before_id.clone()),
        ("inclusive", "false".to_string()),
        ("limit", "100".to_string()),
    ]);
    if let Some(after) = &after_id {
        pairs.push(("oldest".to_string(), after.clone()));
    }
    let (payload, _, _) = slack_request(&agent, &token, &origin, "conversations.replies", &pairs, 3)?;
    let kept = history_messages(&payload, &bot_user_id, &before_id, after_id.as_deref());
    let mut cache: HashMap<String, String> = HashMap::new();
    let entries = entries_for(&agent, &token, &origin, &bot_user_id, &kept, false, &mut cache);
    ok_read(json!({"entries": entries}))
}

const RECENT_SUBTYPES: [&str; 4] = ["file_share", "bot_message", "thread_broadcast", "me_message"];

fn recent_message_kept(message: &Value) -> bool {
    if message.get("ts").and_then(|entry| entry.as_str()).is_none() {
        return false;
    }
    let subtype_ok = match message.get("subtype") {
        None => true,
        Some(value) => RECENT_SUBTYPES.contains(&js_string(value).as_str()),
    };
    subtype_ok && (message.get("user").and_then(|entry| entry.as_str()).is_some() || message.get("bot_id").is_some())
}

fn filter_recent(messages: Vec<Value>) -> Vec<Value> {
    messages.into_iter().filter(|message| recent_message_kept(message)).collect()
}

fn read_recent(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let bot_user_id = param_str(&params, "botUserId");
    let channel_id = param_str(&params, "channelId");
    let thread_key = param_opt_str(&params, "threadKey");
    let limit = params.get("limit").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let agent = transfer_agent();
    let mut messages: Vec<Value> = Vec::new();
    if let Some(thread_key) = &thread_key {
        let mut cursor: Option<String> = None;
        for page in 0..5 {
            let mut pairs = make_pairs(&[
                ("channel", channel_id.clone()),
                ("ts", thread_key.clone()),
                ("limit", "200".to_string()),
            ]);
            if let Some(cursor_text) = &cursor {
                pairs.push(("cursor".to_string(), cursor_text.clone()));
            }
            match slack_request(&agent, &token, &origin, "conversations.replies", &pairs, 0) {
                Ok((payload, _, _)) => {
                    messages.extend(response_message_values(&payload));
                    cursor = next_cursor(&payload);
                    if cursor.is_none() {
                        break;
                    }
                }
                Err(error) => {
                    if page == 0 {
                        return Err(error);
                    }
                    break;
                }
            }
        }
    } else {
        let pairs = make_pairs(&[("channel", channel_id.clone()), ("limit", limit.to_string())]);
        let (payload, _, _) = slack_request(&agent, &token, &origin, "conversations.history", &pairs, 0)?;
        messages = response_message_values(&payload);
    }
    let kept = filter_recent(messages);
    let mut cache: HashMap<String, String> = HashMap::new();
    let entries = entries_for(&agent, &token, &origin, &bot_user_id, &kept, thread_key.is_none(), &mut cache);
    let entries = js_slice_tail(entries, limit as f64);
    ok_read(json!({"entries": entries}))
}

fn place_value(channel: &Value) -> Option<Value> {
    let id = channel.get("id").and_then(|entry| entry.as_str())?;
    let name = channel.get("name").and_then(|entry| entry.as_str())?;
    let kind = if js_truthy(channel.get("is_private")) { "private" } else { "channel" };
    Some(json!({"id": id, "name": format!("#{name}"), "kind": kind}))
}

fn read_places(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let agent = transfer_agent();
    let mut places: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut pairs = make_pairs(&[
            ("types", "public_channel,private_channel".to_string()),
            ("exclude_archived", "true".to_string()),
            ("limit", "200".to_string()),
        ]);
        if let Some(cursor_text) = &cursor {
            pairs.push(("cursor".to_string(), cursor_text.clone()));
        }
        let (payload, _, _) = slack_request(&agent, &token, &origin, "users.conversations", &pairs, 3)?;
        if let Some(Value::Array(channels)) = payload.get("channels") {
            for channel in channels.iter().filter(|item| item.is_object()) {
                if let Some(place) = place_value(channel) {
                    places.push(place);
                }
            }
        }
        cursor = next_cursor(&payload).filter(|_| places.len() < 500);
        if cursor.is_none() {
            break;
        }
    }
    places.truncate(500);
    ok_read(json!({"places": places}))
}

fn read_place(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let agent = transfer_agent();
    let pairs = make_pairs(&[("channel", param_str(&params, "placeId"))]);
    let (payload, _, _) = match slack_request(&agent, &token, &origin, "conversations.info", &pairs, 3) {
        Ok(result) => result,
        Err(error) => {
            let is_not_found = error.get("kind").and_then(|entry| entry.as_str()) == Some("api")
                && error.get("code").and_then(|entry| entry.as_str()) == Some("channel_not_found");
            if is_not_found {
                return ok_read(json!({"place": null}));
            }
            return Err(error);
        }
    };
    let place = payload.get("channel").filter(|entry| entry.is_object()).and_then(place_value).filter(|_| {
        let channel = payload.get("channel").expect("channel checked");
        channel.get("is_member").and_then(|entry| entry.as_bool()) == Some(true)
            && channel.get("is_archived").and_then(|entry| entry.as_bool()) != Some(true)
            && channel.get("is_im").and_then(|entry| entry.as_bool()) != Some(true)
            && channel.get("is_mpim").and_then(|entry| entry.as_bool()) != Some(true)
    });
    ok_read(json!({"place": place}))
}

fn read_join_public(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let agent = transfer_agent();
    let mut cursor: Option<String> = None;
    loop {
        let mut pairs = make_pairs(&[
            ("types", "public_channel".to_string()),
            ("exclude_archived", "true".to_string()),
            ("limit", "200".to_string()),
        ]);
        if let Some(cursor_text) = &cursor {
            pairs.push(("cursor".to_string(), cursor_text.clone()));
        }
        let (payload, _, _) = slack_request(&agent, &token, &origin, "conversations.list", &pairs, 3)?;
        if let Some(Value::Array(channels)) = payload.get("channels") {
            for channel in channels.iter().filter(|item| item.is_object()) {
                let is_member = channel.get("is_member").and_then(|entry| entry.as_bool()) == Some(true);
                if let Some(id) = channel.get("id").and_then(|entry| entry.as_str())
                    && !is_member
                {
                    let join_pairs = make_pairs(&[("channel", id.to_string())]);
                    match slack_request(&agent, &token, &origin, "conversations.join", &join_pairs, 3) {
                        Ok(_) => {}
                        Err(error) => {
                            if error.get("kind").and_then(|entry| entry.as_str()) != Some("api") {
                                return Err(error);
                            }
                        }
                    }
                }
            }
        }
        cursor = next_cursor(&payload);
        if cursor.is_none() {
            break;
        }
    }
    ok_read(json!({}))
}

fn status_text(text: &str) -> String {
    let rendered = slack_mrkdwn(text, false);
    static MARKER_RE: OnceLock<Regex> = OnceLock::new();
    let pattern = MARKER_RE.get_or_init(|| Regex::new("\u{E000}@([A-Z0-9]+)\u{E000}").expect("mention marker pattern"));
    pattern.replace_all(&rendered, "<@$1>").to_string()
}

fn content_blocks(params: &Value) -> Result<(String, String), Value> {
    let text = status_text(&param_str(params, "text"));
    let buttons: Vec<Value> = match params.get("buttons") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    if buttons.is_empty() {
        return Ok((text, "[]".to_string()));
    }
    let action_ids = params.get("actionIds").cloned().unwrap_or(Value::Null);
    let mut elements: Vec<Value> = Vec::new();
    for button in &buttons {
        let action = button.get("action").and_then(|entry| entry.as_str()).unwrap_or_default();
        let action_id = action_ids
            .get(action)
            .and_then(|entry| entry.as_str())
            .ok_or_else(|| json!({"kind": "io", "message": "unknown button action"}))?;
        let label = button.get("label").and_then(|entry| entry.as_str()).unwrap_or_default();
        let token = button.get("token").and_then(|entry| entry.as_str()).unwrap_or_default();
        let mut element = json!({
            "type": "button",
            "action_id": action_id,
            "text": {"type": "plain_text", "text": label},
            "value": token,
        });
        if let Some(style) = button.get("style").and_then(|entry| entry.as_str()) {
            element["style"] = json!(style);
        }
        elements.push(element);
    }
    let blocks = json!([
        {"type": "section", "text": {"type": "mrkdwn", "text": text}},
        {"type": "actions", "elements": elements},
    ]);
    Ok((text, blocks.to_string()))
}

fn target_pairs(params: &Value) -> Vec<(String, String)> {
    let mut pairs = make_pairs(&[("channel", param_str(params, "channelId"))]);
    if let Some(thread_id) = param_opt_str(params, "threadId") {
        pairs.push(("thread_ts".to_string(), thread_id));
    }
    pairs
}

fn ts_or_no_ts(payload: &Value, method: &str) -> Result<String, Value> {
    payload
        .get("ts")
        .and_then(|entry| entry.as_str())
        .map(|text| text.to_string())
        .ok_or_else(|| api_error(method, "no_ts"))
}

fn write_post(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let (text, blocks) = content_blocks(&params)?;
    let mut pairs = target_pairs(&params);
    pairs.push(("text".to_string(), text));
    pairs.push(("blocks".to_string(), blocks));
    pairs.push(("unfurl_links".to_string(), "false".to_string()));
    pairs.push(("unfurl_media".to_string(), "false".to_string()));
    let agent = transfer_agent();
    let (payload, _, _) = slack_request(&agent, &token, &origin, "chat.postMessage", &pairs, 3)?;
    let message_id = ts_or_no_ts(&payload, "chat.postMessage")?;
    ok_read(json!({"messageId": message_id}))
}

fn write_edit(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let message_id = param_str(&params, "messageId");
    let (text, blocks) = content_blocks(&params)?;
    let mut pairs = target_pairs(&params);
    pairs.push(("ts".to_string(), message_id.clone()));
    pairs.push(("text".to_string(), text));
    pairs.push(("blocks".to_string(), blocks));
    let agent = transfer_agent();
    slack_request(&agent, &token, &origin, "chat.update", &pairs, 3)?;
    ok_read(json!({"messageId": message_id}))
}

fn write_remove(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let mut pairs = target_pairs(&params);
    pairs.push(("ts".to_string(), param_str(&params, "messageId")));
    let agent = transfer_agent();
    slack_request(&agent, &token, &origin, "chat.delete", &pairs, 3)?;
    ok_read(json!({}))
}

fn write_post_private(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let mut pairs = target_pairs(&params);
    pairs.push(("user".to_string(), param_str(&params, "userId")));
    pairs.push(("text".to_string(), status_text(&param_str(&params, "text"))));
    let agent = transfer_agent();
    slack_request(&agent, &token, &origin, "chat.postEphemeral", &pairs, 3)?;
    ok_read(json!({}))
}

fn reaction_name(reaction: &str) -> Option<&'static str> {
    match reaction {
        "received" => Some("eyes"),
        "done" => Some("white_check_mark"),
        "failed" => Some("x"),
        "stopped" => Some("black_square_for_stop"),
        _ => None,
    }
}

fn write_react(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let name = reaction_name(&param_str(&params, "reaction"))
        .ok_or_else(|| json!({"kind": "io", "message": "unknown reaction"}))?;
    let on = params.get("on").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let method = if on { "reactions.add" } else { "reactions.remove" };
    let mut pairs = target_pairs(&params);
    pairs.push(("timestamp".to_string(), param_str(&params, "messageId")));
    pairs.push(("name".to_string(), name.to_string()));
    let agent = transfer_agent();
    match slack_request(&agent, &token, &origin, method, &pairs, 3) {
        Ok(_) => ok_read(json!({})),
        Err(error) => {
            let code = error.get("code").and_then(|entry| entry.as_str()).unwrap_or_default();
            let kind = error.get("kind").and_then(|entry| entry.as_str()).unwrap_or_default();
            if kind == "api" && ["already_reacted", "no_reaction"].contains(&code) {
                ok_read(json!({}))
            } else {
                Err(error)
            }
        }
    }
}

fn write_add_emoji(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let mut pairs = target_pairs(&params);
    pairs.push(("timestamp".to_string(), param_str(&params, "messageId")));
    pairs.push(("name".to_string(), param_str(&params, "emoji")));
    let agent = transfer_agent();
    match slack_request(&agent, &token, &origin, "reactions.add", &pairs, 3) {
        Ok(_) => ok_read(json!({})),
        Err(error) => {
            let code = error.get("code").and_then(|entry| entry.as_str()).unwrap_or_default();
            let kind = error.get("kind").and_then(|entry| entry.as_str()).unwrap_or_default();
            if kind == "api" && code == "already_reacted" {
                ok_read(json!({}))
            } else {
                Err(error)
            }
        }
    }
}

fn post_text_chunk(
    agent: &ureq::Agent,
    token: &str,
    origin: &str,
    channel_id: &str,
    thread_id: &Option<String>,
    text: &str,
) -> Result<String, Value> {
    let mut pairs = make_pairs(&[("channel", channel_id.to_string())]);
    if let Some(thread_id) = thread_id {
        pairs.push(("thread_ts".to_string(), thread_id.clone()));
    }
    pairs.push(("text".to_string(), text.to_string()));
    pairs.push(("unfurl_links".to_string(), "false".to_string()));
    pairs.push(("unfurl_media".to_string(), "false".to_string()));
    let (payload, _, _) = slack_request(agent, token, origin, "chat.postMessage", &pairs, 3)?;
    ts_or_no_ts(&payload, "chat.postMessage")
}

fn write_post_answer(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let channel_id = param_str(&params, "channelId");
    let thread_id = param_opt_str(&params, "threadId");
    let rendered = slack_mrkdwn(&param_str(&params, "markdown"), true);
    let chunks = chunk_markdown(&rendered, 3_900);
    let first = chunks.first().cloned().unwrap_or_default();
    let agent = transfer_agent();
    let replace_id = param_opt_str(&params, "replaceMessageId").filter(|text| !text.is_empty());
    let first_id = match replace_id {
        Some(replace_id) => {
            let pairs = make_pairs(&[
                ("channel", channel_id.clone()),
                ("ts", replace_id.clone()),
                ("text", first.clone()),
                ("blocks", "[]".to_string()),
            ]);
            match slack_request(&agent, &token, &origin, "chat.update", &pairs, 3) {
                Ok(_) => replace_id,
                Err(_) => {
                    let delete_pairs = make_pairs(&[("channel", channel_id.clone()), ("ts", replace_id)]);
                    let _ = slack_request(&agent, &token, &origin, "chat.delete", &delete_pairs, 3);
                    post_text_chunk(&agent, &token, &origin, &channel_id, &thread_id, &first)?
                }
            }
        }
        None => post_text_chunk(&agent, &token, &origin, &channel_id, &thread_id, &first)?,
    };
    for chunk in chunks.iter().skip(1) {
        post_text_chunk(&agent, &token, &origin, &channel_id, &thread_id, chunk)?;
    }
    ok_read(json!({"messageId": first_id}))
}

const UPLOAD_BYTES: u64 = 100 * 1024 * 1024;

fn is_user_id(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some('U') | Some('W') => {
            let rest = chars.as_str();
            !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
        }
        _ => false,
    }
}

fn write_upload(params: Value) -> Result<Value, Value> {
    let token = param_str(&params, "token");
    let origin = param_str(&params, "origin");
    let channel_id = param_str(&params, "channelId");
    let thread_id = param_opt_str(&params, "threadId");
    let files: Vec<Value> = match params.get("files") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let agent = transfer_agent();
    let mut resolved_channel = channel_id.clone();
    if !files.is_empty() && is_user_id(&channel_id) {
        let pairs = make_pairs(&[("users", channel_id.clone())]);
        let (payload, _, _) = slack_request(&agent, &token, &origin, "conversations.open", &pairs, 3)?;
        let opened_id = payload
            .get("channel")
            .and_then(|entry| entry.get("id"))
            .and_then(|entry| entry.as_str())
            .map(|text| text.to_string());
        match opened_id {
            Some(opened) => resolved_channel = opened,
            None => return Err(api_error("conversations.open", "no_channel")),
        }
    }
    let mut skipped: Vec<String> = Vec::new();
    let mut uploaded: Vec<Value> = Vec::new();
    for file in &files {
        let name = file.get("name").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
        let path = file.get("path").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
        let mime = file.get("mimeType").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
        let attempt: Option<Value> = (|| {
            let bytes = std::fs::read(&path).ok()?;
            if bytes.is_empty() || bytes.len() as u64 > UPLOAD_BYTES {
                return None;
            }
            let pairs = make_pairs(&[("filename", name.clone()), ("length", bytes.len().to_string())]);
            let (ticket, _, _) = slack_request(&agent, &token, &origin, "files.getUploadURLExternal", &pairs, 3).ok()?;
            let upload_url = ticket.get("upload_url").and_then(|entry| entry.as_str())?.to_string();
            let file_id = ticket.get("file_id").and_then(|entry| entry.as_str())?.to_string();
            post_raw_bytes(&agent, &upload_url, &bytes, &mime, &origin).ok()?;
            Some(json!({"id": file_id, "title": name}))
        })();
        match attempt {
            Some(entry) => uploaded.push(entry),
            None => skipped.push(name),
        }
    }
    if !uploaded.is_empty() {
        let mut pairs = make_pairs(&[
            ("files", serde_json::to_string(&uploaded).unwrap_or_default()),
            ("channel_id", resolved_channel),
        ]);
        if let Some(thread_id) = thread_id {
            pairs.push(("thread_ts".to_string(), thread_id));
        }
        slack_request(&agent, &token, &origin, "files.completeUploadExternal", &pairs, 3)?;
    }
    ok_read(json!({"skipped": skipped}))
}

fn identify_auth(params: &Value) -> Value {
    let payload = params.get("payload");
    let field = |key: &str| {
        payload
            .and_then(|entry| entry.get(key))
            .and_then(|entry| entry.as_str())
            .map(|text| text.to_string())
    };
    let (Some(workspace_id), Some(bot_user_id), Some(bot_id)) = (field("team_id"), field("user_id"), field("bot_id")) else {
        return json!({"tag": "not_a_bot"});
    };
    let workspace_name = field("team").unwrap_or_else(|| workspace_id.clone());
    let string_list = |key: &str| -> Vec<String> {
        params
            .get(key)
            .and_then(|entry| entry.as_array())
            .map(|array| array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect())
            .unwrap_or_default()
    };
    let scopes = string_list("scopes");
    let required = string_list("requiredScopes");
    let missing_scopes: Vec<String> = required
        .into_iter()
        .filter(|scope| !scopes.contains(scope))
        .collect();
    json!({
        "tag": "ok",
        "workspaceId": workspace_id,
        "workspaceName": workspace_name,
        "botUserId": bot_user_id,
        "botId": bot_id,
        "missingScopes": missing_scopes,
    })
}

fn identify_bot(params: &Value) -> Value {
    let app_id = params
        .get("payload")
        .and_then(|entry| entry.get("bot"))
        .and_then(|entry| entry.get("app_id"))
        .and_then(|entry| entry.as_str())
        .unwrap_or_default()
        .to_string();
    json!({"appId": app_id})
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = |byte: u8| -> Option<u8> {
                    match byte {
                        b'0'..=b'9' => Some(byte - b'0'),
                        b'a'..=b'f' => Some(byte - b'a' + 10),
                        b'A'..=b'F' => Some(byte - b'A' + 10),
                        _ => None,
                    }
                };
                match (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                    (Some(high), Some(low)) => {
                        out.push(high * 16 + low);
                        index += 3;
                    }
                    _ => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn form_payload(text: &str) -> String {
    for pair in text.split('&') {
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, value),
            None => (pair, ""),
        };
        if percent_decode(key) == "payload" {
            return percent_decode(value);
        }
    }
    String::new()
}

fn parse_route_record(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok().filter(|value| value.is_object())
}

fn route_decision(status: u64, remember: &Option<String>, route: &str) -> Value {
    json!({"status": status, "rememberEventId": remember, "route": route})
}

fn omit_false_mention(mut message: Value) -> Value {
    if message.get("mentioned") == Some(&Value::Bool(false))
        && let Some(object) = message.as_object_mut()
    {
        object.remove("mentioned");
    }
    message
}

fn slack_route(params: &Value) -> Value {
    let text = params.get("text").and_then(|entry| entry.as_str()).unwrap_or_default();
    let app_id = params.get("appId").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let workspace_id = params.get("workspaceId").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let bot_user_id = params.get("botUserId").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let kind = params.get("kind").and_then(|entry| entry.as_str()).unwrap_or_default();
    if kind == "interactivity" {
        let Some(payload) = parse_route_record(&form_payload(text)) else {
            return json!({"status": 400});
        };
        if let Some(app_value) = payload.get("api_app_id")
            && app_value.as_str() != Some(app_id.as_str())
        {
            return json!({"status": 404});
        }
        return match slack_inbound_action(&payload, &workspace_id) {
            Some(action) => json!({"status": 200, "rememberEventId": null, "route": "action", "action": action}),
            None => route_decision(200, &None, "none"),
        };
    }
    let Some(body) = parse_route_record(text) else {
        return json!({"status": 400});
    };
    if body.get("type").and_then(|entry| entry.as_str()) != Some("event_callback") {
        return route_decision(200, &None, "none");
    }
    if body.get("api_app_id").and_then(|entry| entry.as_str()) != Some(app_id.as_str()) {
        return json!({"status": 404});
    }
    let remember = body.get("event_id").and_then(|entry| entry.as_str()).map(|text| text.to_string());
    let event_type = body.get("event").and_then(|entry| entry.get("type")).and_then(|entry| entry.as_str());
    if matches!(event_type, Some("app_uninstalled") | Some("tokens_revoked")) {
        return route_decision(200, &remember, "invalidToken");
    }
    if event_type == Some("channel_created") {
        let place_id = body
            .get("event")
            .and_then(|entry| entry.get("channel"))
            .and_then(|entry| entry.get("id"))
            .and_then(|entry| entry.as_str())
            .map(|text| text.to_string());
        return json!({"status": 200, "rememberEventId": remember, "route": "placeCreated", "placeId": place_id});
    }
    match slack_inbound_message(&body, &workspace_id, &bot_user_id) {
        Some(message) => json!({
            "status": 200,
            "rememberEventId": remember,
            "route": "message",
            "message": omit_false_mention(message),
        }),
        None => route_decision(200, &remember, "none"),
    }
}

fn message_content(params: &Value) -> Result<Value, Value> {
    let (text, blocks) = content_blocks(params)?;
    let parsed: Value = serde_json::from_str(&blocks).map_err(|error| json!({"kind": "io", "message": error.to_string()}))?;
    Ok(json!({"text": text, "blocks": parsed}))
}

fn assemble_entries(params: &Value) -> Result<Value, Value> {
    let messages: Vec<Value> = params.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let named_texts = text_list_params(params, "namedTexts");
    let attached_texts = text_list_params(params, "attachedTexts");
    let authors = text_list_params(params, "authors");
    let with_reply_counts = params.get("withReplyCounts").and_then(Value::as_bool).unwrap_or(false);
    let mut entries: Vec<Value> = Vec::with_capacity(messages.len());
    for (index, message) in messages.iter().enumerate() {
        let ts = match message.get("ts") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Null) => "null".to_string(),
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::Bool(flag)) => flag.to_string(),
            Some(other) => js_string(other),
            None => "undefined".to_string(),
        };
        let replies = if with_reply_counts {
            message.get("reply_count").and_then(Value::as_f64).unwrap_or(0.0)
        } else {
            0.0
        };
        let named = named_texts.get(index).map(String::as_str).unwrap_or_default();
        let attached = attached_texts.get(index).map(String::as_str).unwrap_or_default();
        let mut text = match (named.is_empty(), attached.is_empty()) {
            (true, true) => String::new(),
            (false, true) => named.to_string(),
            (true, false) => attached.to_string(),
            (false, false) => format!("{named}\n{attached}"),
        };
        if replies != 0.0 {
            text = format!("{text} (thread with {} replies)", js_number_text(replies));
        }
        let Some(sent_at) = js_iso_time(js_number(&ts) * 1000.0) else {
            return Err(json!({"kind": "io", "message": "Invalid time value"}));
        };
        let author = authors.get(index).cloned().unwrap_or_default();
        entries.push(json!({"id": ts, "authorName": author, "text": text, "sentAt": sent_at}));
    }
    entries.sort_by(|left, right| {
        let left_num = left.get("id").and_then(Value::as_str).map(js_number).unwrap_or(f64::NAN);
        let right_num = right.get("id").and_then(Value::as_str).map(js_number).unwrap_or(f64::NAN);
        left_num.partial_cmp(&right_num).unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some(limit) = params.get("limit").and_then(Value::as_f64) {
        entries = js_slice_tail(entries, limit);
    }
    Ok(json!({"entries": entries}))
}

fn places_page(params: &Value) -> Value {
    let page = params.get("page").cloned().unwrap_or(Value::Null);
    let count = params.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    let mut places = Vec::new();
    if let Some(Value::Array(channels)) = page.get("channels") {
        for channel in channels.iter().filter(|entry| entry.is_object()) {
            if let Some(place) = place_value(channel) {
                places.push(place);
            }
        }
    }
    let total = count + places.len();
    let remaining = 500usize.saturating_sub(count);
    if places.len() > remaining {
        places.truncate(remaining);
    }
    let cursor = next_cursor(&page).filter(|_| total < 500);
    json!({"places": places, "cursor": cursor})
}

fn place_from_info(params: &Value) -> Value {
    let response = params.get("response").cloned().unwrap_or(Value::Null);
    let Some(channel) = response.get("channel").filter(|entry| entry.is_object()) else {
        return json!({"place": null});
    };
    let valid = channel.get("is_member").and_then(Value::as_bool) == Some(true)
        && channel.get("is_archived").and_then(Value::as_bool) != Some(true)
        && channel.get("is_im").and_then(Value::as_bool) != Some(true)
        && channel.get("is_mpim").and_then(Value::as_bool) != Some(true);
    if !valid {
        return json!({"place": null});
    }
    json!({"place": place_value(channel).unwrap_or(Value::Null)})
}

fn join_page(params: &Value) -> Value {
    let page = params.get("page").cloned().unwrap_or(Value::Null);
    let mut channels = Vec::new();
    if let Some(Value::Array(items)) = page.get("channels") {
        for channel in items.iter().filter(|entry| entry.is_object()) {
            if let Some(id) = channel.get("id").and_then(Value::as_str)
                && channel.get("is_member").and_then(Value::as_bool) != Some(true)
            {
                channels.push(id.to_string());
            }
        }
    }
    let cursor = next_cursor(&page);
    json!({"channels": channels, "cursor": cursor})
}

fn dispatch(method: &str, params: Value) -> Result<Value, Value> {
    match method {
        "apiCall" => {
            let fallback = params.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
            Ok(slack_request_outcome("apiCall", api_call(params), &fallback))
        }
        "identify" => Ok(slack_request_outcome("identify", identify(params), "auth.test")),
        "slackRoute" => Ok(slack_route(&params)),
        "downloadFile" => Ok(slack_request_outcome(
            "downloadFile",
            download_file(params),
            slack_api_method("downloadFile"),
        )),
        "uploadBytes" => Ok(slack_request_outcome(
            "uploadBytes",
            upload_bytes(params),
            slack_api_method("uploadBytes"),
        )),
        "readHistory" => Ok(slack_request_outcome(
            "readHistory",
            read_history(params),
            slack_api_method("readHistory"),
        )),
        "readRecent" => Ok(slack_request_outcome(
            "readRecent",
            read_recent(params),
            slack_api_method("readRecent"),
        )),
        "readPlaces" => Ok(slack_request_outcome(
            "readPlaces",
            read_places(params),
            slack_api_method("readPlaces"),
        )),
        "readPlace" => Ok(slack_request_outcome(
            "readPlace",
            read_place(params),
            slack_api_method("readPlace"),
        )),
        "readJoinPublicPlaces" => Ok(slack_request_outcome(
            "readJoinPublicPlaces",
            read_join_public(params),
            slack_api_method("readJoinPublicPlaces"),
        )),
        "writePost" => Ok(slack_request_outcome(
            "writePost",
            write_post(params),
            slack_api_method("writePost"),
        )),
        "writeEdit" => Ok(slack_request_outcome(
            "writeEdit",
            write_edit(params),
            slack_api_method("writeEdit"),
        )),
        "writeRemove" => Ok(slack_request_outcome(
            "writeRemove",
            write_remove(params),
            slack_api_method("writeRemove"),
        )),
        "writePostPrivate" => Ok(slack_request_outcome(
            "writePostPrivate",
            write_post_private(params),
            slack_api_method("writePostPrivate"),
        )),
        "writeReact" => Ok(slack_request_outcome(
            "writeReact",
            write_react(params),
            slack_api_method("writeReact"),
        )),
        "writeAddEmoji" => Ok(slack_request_outcome(
            "writeAddEmoji",
            write_add_emoji(params),
            slack_api_method("writeAddEmoji"),
        )),
        "writePostAnswer" => Ok(slack_request_outcome(
            "writePostAnswer",
            write_post_answer(params),
            slack_api_method("writePostAnswer"),
        )),
        "writeUpload" => Ok(slack_request_outcome(
            "writeUpload",
            write_upload(params),
            slack_api_method("writeUpload"),
        )),
        "lookupAuthorName" => Ok(slack_request_outcome(
            "lookupAuthorName",
            lookup_author_name(params),
            slack_api_method("lookupAuthorName"),
        )),
        "inboundMessage" => {
            let parsed: InboundMessageParams =
                serde_json::from_value(params).map_err(|error| json!({"message": error.to_string()}))?;
            Ok(json!({"message": slack_inbound_message(&parsed.payload, &parsed.workspace_id, &parsed.bot_user_id)}))
        }
        "inboundAction" => {
            let parsed: InboundActionParams =
                serde_json::from_value(params).map_err(|error| json!({"message": error.to_string()}))?;
            Ok(json!({"action": slack_inbound_action(&parsed.payload, &parsed.workspace_id)}))
        }
        "identifyAuth" => Ok(identify_auth(&params)),
        "identifyBot" => Ok(identify_bot(&params)),
        "mentionIds" => {
            let text = params.get("text").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            let bot = params.get("botUserId").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            Ok(json!({"ids": slack_mention_ids(&text, &bot)}))
        }
        "plainText" => {
            let text = params.get("text").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            let bot = params.get("botUserId").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            Ok(json!({"text": plain_text(&text, &bot)}))
        }
        "entryTexts" => {
            let Some(items) = params.get("texts").and_then(|entry| entry.as_array()) else {
                return Err(json!({"message": "invalid entry texts"}));
            };
            let mut texts: Vec<String> = Vec::with_capacity(items.len());
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(json!({"message": "invalid entry texts"}));
                };
                texts.push(text.to_string());
            }
            let bot = params.get("botUserId").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            Ok(json!({
                "plainTexts": texts.iter().map(|text| plain_text(text, &bot)).collect::<Vec<_>>(),
                "mentionIds": texts.iter().map(|text| slack_mention_ids(text, &bot)).collect::<Vec<_>>(),
            }))
        }
        "applyMentionNames" => {
            let texts = text_list_params(&params, "texts");
            let names = mention_name_pairs(&params);
            Ok(json!({"texts": apply_mention_names(&texts, &names)}))
        }
        "authorNameFromProfile" => Ok(json!({"name": author_name_from_profile(&params)})),
        "placeNameFromInfo" => Ok(json!({"name": place_name_from_info(&params)})),
        "authorLabel" => Ok(json!({"label": author_label(&params)})),
        "temporaryLookup" => Ok(json!({"temporary": temporary_lookup(&params)})),
        "attachedFilesTexts" => {
            let lists = params.get("filesList").and_then(|entry| entry.as_array()).cloned().unwrap_or_default();
            let texts: Vec<String> = lists.iter().map(|files| attached_files_text(Some(files))).collect();
            Ok(json!({"texts": texts}))
        }
        "mrkdwn" => {
            let text = params.get("markdown").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            let mentions = params.get("userMentions").and_then(|entry| entry.as_bool()).unwrap_or(false);
            Ok(json!({"text": slack_mrkdwn(&text, mentions)}))
        }
        "pingedUsers" => {
            let text = params.get("markdown").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            Ok(json!({"ids": slack_pinged_users(&text)}))
        }
        "chunks" => {
            let parsed: ChunksParams =
                serde_json::from_value(params).map_err(|error| json!({"message": error.to_string()}))?;
            Ok(json!({"chunks": chunk_markdown(&parsed.text, parsed.limit.unwrap_or(3_900))}))
        }
        "statusText" => Ok(json!({"text": status_text(&param_str(&params, "text"))})),
        "messageContent" => message_content(&params),
        "selectHistory" => {
            let response = params.get("response").cloned().unwrap_or(Value::Null);
            let bot = param_str(&params, "botUserId");
            let before = param_str(&params, "beforeId");
            let after = param_opt_str(&params, "afterId");
            Ok(json!({"messages": history_messages(&response, &bot, &before, after.as_deref())}))
        }
        "selectRecent" => {
            let messages = params.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
            Ok(json!({"messages": filter_recent(messages)}))
        }
        "threadPage" => {
            let response = params.get("response").cloned().unwrap_or(Value::Null);
            Ok(json!({"messages": response_message_values(&response), "cursor": next_cursor(&response)}))
        }
        "assembleEntries" => assemble_entries(&params),
        "placesPage" => Ok(places_page(&params)),
        "placeFromInfo" => Ok(place_from_info(&params)),
        "joinPage" => Ok(join_page(&params)),
        other => Err(json!({"message": format!("unknown method {other}")})),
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
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        let id = request.get("id").and_then(|value| value.as_u64()).unwrap_or(0);
        let method = request.get("method").and_then(|value| value.as_str()).unwrap_or_default().to_string();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let answer = match dispatch(&method, params) {
            Ok(result) => json!({"id": id, "result": result}),
            Err(error) => json!({"id": id, "error": error}),
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{answer}");
        let _ = out.flush();
    }
}
