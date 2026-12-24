use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn leading_mention_user_id(text: &str) -> Option<String> {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix("<@")?;
    let mut user = String::new();
    for character in rest.chars() {
        if character.is_ascii_uppercase() || character.is_ascii_digit() {
            user.push(character);
        } else {
            break;
        }
    }
    if user.is_empty() {
        return None;
    }
    let tail = &rest[user.len()..];
    if tail.starts_with('>') || tail.starts_with('|') {
        Some(user)
    } else {
        None
    }
}

fn slack_inbound(input: &Map<String, Value>) -> Value {
    let text_field = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let flag = |key: &str| input.get(key).and_then(Value::as_bool).unwrap_or(false);
    if !flag("teamMatches") || !flag("hasEvent") {
        return Value::Null;
    }
    let channel = text_field("channel");
    let ts = text_field("ts");
    let user = text_field("user");
    if channel.is_empty() || ts.is_empty() || user.is_empty() {
        return Value::Null;
    }
    if flag("hasBotId") || user == text_field("botUserId") {
        return Value::Null;
    }
    let subtype = input.get("subtype").and_then(Value::as_str);
    if subtype.is_some() && subtype != Some("file_share") {
        return Value::Null;
    }
    let thread_ts = input
        .get("threadTs")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let raw_text = text_field("rawText");
    let mut base = Map::new();
    base.insert(
        "dedupKey".to_string(),
        Value::String(format!("{channel}:{ts}")),
    );
    base.insert(
        "platformChannelId".to_string(),
        Value::String(channel.clone()),
    );
    base.insert("platformMessageId".to_string(), Value::String(ts.clone()));
    base.insert("authorId".to_string(), Value::String(user.clone()));
    base.insert("text".to_string(), Value::String(text_field("cleanText")));
    base.insert(
        "mentionedUserIds".to_string(),
        input
            .get("mentionIds")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    base.insert(
        "files".to_string(),
        input
            .get("files")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    let event_type = text_field("eventType");
    let finish = |mut message: Map<String, Value>,
                  direct: bool,
                  requires_link: bool,
                  thread_key: String|
     -> Value {
        message.insert("threadKey".to_string(), Value::String(thread_key.clone()));
        let mut target = Map::new();
        target.insert(
            "platformChannelId".to_string(),
            Value::String(channel.clone()),
        );
        target.insert("replyThreadId".to_string(), Value::String(thread_key));
        message.insert("target".to_string(), Value::Object(target));
        message.insert("isDirect".to_string(), Value::Bool(direct));
        message.insert("requiresLink".to_string(), Value::Bool(requires_link));
        Value::Object(message)
    };
    if event_type == "app_mention" {
        let thread_key = thread_ts.clone().unwrap_or_else(|| ts.clone());
        return finish(base, false, false, thread_key);
    }
    if event_type != "message" {
        return Value::Null;
    }
    if flag("isDirect") {
        let thread_key = thread_ts.clone().unwrap_or_else(|| ts.clone());
        return finish(base, true, false, thread_key);
    }
    let Some(thread) = thread_ts.clone() else {
        return Value::Null;
    };
    if thread.is_empty() || thread == ts {
        return Value::Null;
    }
    let bot_id = text_field("botUserId");
    if raw_text.contains(&format!("<@{bot_id}>")) {
        return Value::Null;
    }
    if let Some(leading_user) = leading_mention_user_id(&raw_text)
        && leading_user != bot_id
    {
        return Value::Null;
    }
    finish(base, false, true, thread)
}

fn read_token(text: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_uppercase() || bytes[end].is_ascii_digit()) {
        end += 1;
    }
    if end == start {
        None
    } else {
        Some((&text[start..end], end))
    }
}

fn read_until<'a>(text: &'a str, start: usize, stops: &[char]) -> Option<(&'a str, usize)> {
    let rest = text.get(start..)?;
    for (offset, character) in rest.char_indices() {
        if stops.contains(&character) {
            return Some((&rest[..offset], start + offset + character.len_utf8()));
        }
    }
    None
}

fn slack_mention_ids(text: &str, bot_user_id: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut ids: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        if bytes[index] == b'<'
            && bytes[index + 1] == b'@'
            && let Some((id, end)) = read_token(text, index + 2)
        {
            let next = match bytes.get(end) {
                Some(b'>') => Some(end + 1),
                Some(b'|') => text
                    .get(end + 1..)
                    .and_then(|tail| tail.find('>'))
                    .map(|offset| end + 1 + offset + 1),
                _ => None,
            };
            if let Some(next_index) = next {
                if !id.is_empty() && id != bot_user_id && !ids.iter().any(|seen| seen == id) {
                    ids.push(id.to_string());
                }
                index = next_index;
                continue;
            }
        }
        index += 1;
    }
    ids
}

fn transform_tags<F>(text: &str, mut replacement: F) -> String
where
    F: FnMut(&str) -> Option<(usize, String)>,
{
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        match replacement(tail) {
            Some((consumed, value)) if consumed > 0 => {
                out.push_str(&value);
                rest = &tail[consumed..];
            }
            _ => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn mention_tag(tail: &str) -> Option<(usize, String)> {
    tail.strip_prefix("<@")?;
    let (id, end) = read_token(tail, 2)?;
    match tail.as_bytes().get(end) {
        Some(b'>') => Some((end + 1, format!("@{id}"))),
        Some(b'|') => {
            let offset = tail.get(end + 1..)?.find('>')?;
            Some((end + 1 + offset + 1, format!("@{id}")))
        }
        _ => None,
    }
}

fn subteam_tag(tail: &str) -> Option<(usize, String)> {
    const PREFIX: &str = "<!subteam^";
    tail.strip_prefix(PREFIX)?;
    let (id, end) = read_token(tail, PREFIX.len())?;
    match tail.as_bytes().get(end) {
        Some(b'>') => Some((end + 1, format!("@group:{id}"))),
        Some(b'|') => {
            let (label, after) = read_until(tail, end + 1, &['>'])?;
            if label.is_empty() {
                None
            } else {
                Some((after, label.to_string()))
            }
        }
        _ => None,
    }
}

fn channel_tag(tail: &str) -> Option<(usize, String)> {
    tail.strip_prefix("<#")?;
    let (_, end) = read_token(tail, 2)?;
    if tail.as_bytes().get(end) != Some(&b'|') {
        return None;
    }
    let (label, after) = read_until(tail, end + 1, &['>'])?;
    Some((after, format!("#{label}")))
}

fn broadcast_tag(tail: &str) -> Option<(usize, String)> {
    let rest = tail.strip_prefix("<!")?;
    for word in ["here", "channel", "everyone"] {
        if let Some(after_word) = rest.strip_prefix(word)
            && after_word.starts_with('>')
        {
            return Some((2 + word.len() + 1, format!("@{word}")));
        }
    }
    None
}

fn mailto_label_tag(tail: &str) -> Option<(usize, String)> {
    tail.strip_prefix("<mailto:")?;
    let (address, after_address) = read_until(tail, 8, &['|', '>'])?;
    if address.is_empty() || tail.as_bytes().get(after_address - 1) != Some(&b'|') {
        return None;
    }
    let (label, after) = read_until(tail, after_address, &['>'])?;
    if label.is_empty() {
        return None;
    }
    if label == address {
        Some((after, address.to_string()))
    } else {
        Some((after, format!("{label} ({address})")))
    }
}

fn mailto_bare_tag(tail: &str) -> Option<(usize, String)> {
    tail.strip_prefix("<mailto:")?;
    let (inner, after) = read_until(tail, 8, &['>'])?;
    if inner.is_empty() {
        None
    } else {
        Some((after, inner.to_string()))
    }
}

fn link_start(tail: &str) -> Option<usize> {
    if tail.starts_with("<https://") {
        Some(9)
    } else if tail.starts_with("<http://") {
        Some(8)
    } else {
        None
    }
}

fn link_label_tag(tail: &str) -> Option<(usize, String)> {
    link_start(tail)?;
    let (url, after_url) = read_until(tail, 1, &['|', '>'])?;
    if url.is_empty() || tail.as_bytes().get(after_url - 1) != Some(&b'|') {
        return None;
    }
    let (label, after) = read_until(tail, after_url, &['>'])?;
    if label.is_empty() {
        return None;
    }
    Some((after, format!("{label} ({url})")))
}

fn link_bare_tag(tail: &str) -> Option<(usize, String)> {
    let start = link_start(tail)?;
    let (inner, after) = read_until(tail, start, &['>'])?;
    if inner.is_empty() {
        None
    } else {
        Some((after, tail[1..after - 1].to_string()))
    }
}

fn slack_plain_text(text: &str, bot_user_id: &str) -> String {
    let bot_tag = format!("<@{bot_user_id}>");
    let step = text.replace(&bot_tag, "");
    let step = transform_tags(&step, mention_tag);
    let step = transform_tags(&step, subteam_tag);
    let step = transform_tags(&step, channel_tag);
    let step = transform_tags(&step, broadcast_tag);
    let step = transform_tags(&step, mailto_label_tag);
    let step = transform_tags(&step, mailto_bare_tag);
    let step = transform_tags(&step, link_label_tag);
    let step = transform_tags(&step, link_bare_tag);
    let step = step.replace("&lt;", "<");
    let step = step.replace("&gt;", ">");
    let step = step.replace("&amp;", "&");
    step.trim().to_string()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "slackInboundMessageAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(slack_inbound(input))
        }
        "slackMentionIdsAll" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let bot_user_id = request
                .get("botUserId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let ids = slack_mention_ids(text, bot_user_id)
                .into_iter()
                .map(Value::String)
                .collect::<Vec<Value>>();
            value_result(Value::Array(ids))
        }
        "slackPlainTextAll" => {
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let bot_user_id = request
                .get("botUserId")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(Value::String(slack_plain_text(text, bot_user_id)))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_slack_inbound_message_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_slack_inbound_message_next(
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
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
