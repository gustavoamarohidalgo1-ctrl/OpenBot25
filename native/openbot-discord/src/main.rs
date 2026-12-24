use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::sync::OnceLock;

const DISCORD_EPOCH_MS: u128 = 1_420_070_400_000;
const CHUNK_CHARACTERS: usize = 1_960;
const HISTORY_PAGES: u64 = 3;
const LIST_MESSAGES_LIMIT: u64 = 100;
const PRECEDING_MESSAGES: usize = 10;
const PRECEDING_WINDOW_MS: u128 = 15 * 60_000;
const RECENT_WINDOWS_MS: [i64; 3] = [3_600_000, 86_400_000, 604_800_000];
const RECENT_CALLS: u64 = 6;
const CLOCK_MARGIN_MS: i64 = 60_000;
const NO_RECENT_MESSAGES: &str =
    "This Discord channel has no messages from the last 7 days. OpenBot reads only the last 7 days of a Discord channel.";
const RATE_LIMIT_RETRIES: i64 = 3;
const RATE_LIMIT_WAIT_LIMIT_MS: f64 = 60_000.0;
const RATE_LIMIT_NOTICE_MS: f64 = 5_000.0;
const REDIRECT_LIMIT: u64 = 3;
const CDN_ORIGINS: [&str; 2] = ["https://cdn.discordapp.com", "https://media.discordapp.net"];
const POSSIBLY_POSTED_CODES: [&str; 3] = ["unreachable", "invalid_answer", "discord_failed"];

fn re_mention() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<@!?([0-9]+)>").expect("mention pattern"))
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

fn re_role() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<@&([0-9]+)>").expect("role pattern"))
}

fn re_channel() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<#([0-9]+)>").expect("channel pattern"))
}

fn re_emoji() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<a?:([A-Za-z0-9_]+):[0-9]+>").expect("emoji pattern"))
}

#[derive(Deserialize, Clone)]
struct Attachment {
    id: String,
    filename: String,
    #[serde(rename = "contentType", default)]
    content_type: Option<String>,
    size: f64,
    url: String,
}

#[derive(Deserialize, Clone)]
struct Quote {
    #[serde(rename = "authorName")]
    author_name: String,
    content: String,
    #[serde(rename = "sentAt")]
    sent_at: String,
    attachments: Vec<Attachment>,
    embeds: Vec<String>,
    forwarded: bool,
}

#[derive(Deserialize, Clone)]
struct Reply {
    #[serde(rename = "messageId")]
    message_id: String,
    #[serde(rename = "authorIsBot")]
    author_is_bot: bool,
    #[serde(rename = "rootId", default)]
    root_id: Option<String>,
    #[serde(default)]
    quote: Option<Quote>,
}

#[derive(Deserialize, Clone)]
struct InboundMessageInput {
    id: String,
    #[serde(rename = "channelId")]
    channel_id: String,
    #[serde(rename = "authorId")]
    author_id: String,
    #[serde(rename = "authorRoleIds", default)]
    author_role_ids: Option<Vec<String>>,
    content: String,
    #[serde(rename = "replyTo", default)]
    reply_to: Option<Reply>,
    attachments: Vec<Attachment>,
}

#[derive(Deserialize)]
struct InboundInteractionInput {
    id: String,
    #[serde(rename = "channelId")]
    channel_id: String,
    #[serde(rename = "messageId")]
    message_id: String,
    #[serde(rename = "replyToId", default)]
    reply_to_id: Option<String>,
    #[serde(rename = "userId")]
    user_id: String,
    #[serde(rename = "customId")]
    custom_id: String,
}

fn discord_plain_text(text: &str) -> String {
    let mentions = re_mention().replace_all(text, "@$1");
    let roles = re_role().replace_all(&mentions, "@role:$1");
    let channels = re_channel().replace_all(&roles, "#$1");
    let emoji = re_emoji().replace_all(&channels, ":$1:");
    emoji.trim().to_string()
}

fn discord_mention_ids(text: &str) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for captures in re_mention().captures_iter(text) {
        let id = captures.get(1).map(|matched| matched.as_str().to_string()).unwrap_or_default();
        if !id.is_empty() && seen.insert(id.clone()) {
            out.push(id);
        }
    }
    out
}

fn inbound_file(attachment: &Attachment) -> Value {
    json!({
        "id": attachment.id,
        "name": attachment.filename,
        "mimeType": attachment.content_type.clone().unwrap_or_else(|| "application/octet-stream".to_string()),
        "size": attachment.size,
        "url": attachment.url,
    })
}

fn discord_context_text(text: &str, attachments: &[Attachment], embeds: &[String], forwarded: bool) -> String {
    let files = if attachments.is_empty() {
        String::new()
    } else {
        format!("(Attached files: {})", attachments.iter().map(|file| file.filename.as_str()).collect::<Vec<_>>().join(", "))
    };
    let embed_texts: Vec<String> = embeds.iter().map(|embed| format!("(Embed)\n{}", discord_plain_text(embed))).collect();
    let forward = if !forwarded {
        ""
    } else if !text.is_empty() || !files.is_empty() || !embeds.is_empty() {
        "(Forwarded message)"
    } else {
        "(Forwarded message: Discord did not give its text or files)"
    };
    let mut parts: Vec<&str> = Vec::new();
    if !forward.is_empty() {
        parts.push(forward);
    }
    if !text.is_empty() {
        parts.push(text);
    }
    if !files.is_empty() {
        parts.push(files.as_str());
    }
    for embed in &embed_texts {
        if !embed.is_empty() {
            parts.push(embed.as_str());
        }
    }
    parts.join("\n")
}

fn discord_inbound_message(message: &InboundMessageInput) -> Value {
    let reply = message.reply_to.as_ref();
    let thread_key = match reply {
        Some(reply) if reply.author_is_bot => reply.root_id.clone().unwrap_or_else(|| reply.message_id.clone()),
        _ => message.id.clone(),
    };
    let quote = reply.and_then(|entry| entry.quote.as_ref());
    let mut files: Vec<Value> = message.attachments.iter().map(inbound_file).collect();
    if let Some(quote) = quote {
        files.extend(quote.attachments.iter().map(inbound_file));
    }
    let reply_to = match quote {
        Some(quote) => json!({
            "authorName": quote.author_name,
            "text": discord_context_text(&discord_plain_text(&quote.content), &quote.attachments, &quote.embeds, quote.forwarded),
            "mentionedUserIds": discord_mention_ids(&[quote.content.clone(), quote.embeds.join("\n")].join("\n")),
            "sentAt": quote.sent_at,
        }),
        None => Value::Null,
    };
    json!({
        "dedupKey": format!("{}:{}", message.channel_id, message.id),
        "platformChannelId": message.channel_id,
        "threadKey": thread_key,
        "target": {"platformChannelId": message.channel_id, "replyThreadId": thread_key},
        "platformMessageId": message.id,
        "isDirect": false,
        "requiresLink": false,
        "authorId": message.author_id,
        "text": discord_plain_text(&message.content),
        "mentionedUserIds": discord_mention_ids(&message.content),
        "files": files,
        "authorRoleIds": message.author_role_ids,
        "replyTo": reply_to,
    })
}

fn discord_inbound_action(interaction: &InboundInteractionInput, prefix: &str) -> Option<Value> {
    let rest = interaction.custom_id.strip_prefix(prefix)?;
    let parts: Vec<&str> = rest.split(':').collect();
    let action = parts.first().copied().unwrap_or_default();
    let token = parts.get(1).copied().unwrap_or_default();
    if token.is_empty() || parts.len() > 2 || !matches!(action, "accept" | "decline" | "stop") {
        return None;
    }
    let mut object = json!({
        "token": token,
        "actorId": interaction.user_id.clone(),
        "target": {"platformChannelId": interaction.channel_id.clone(), "replyThreadId": interaction.reply_to_id.clone()},
        "platformMessageId": interaction.message_id.clone(),
        "replyHandle": interaction.id.clone(),
    });
    if let Value::Object(map) = &mut object {
        if action == "stop" {
            map.insert("type".to_string(), json!("stop"));
        } else {
            map.insert("type".to_string(), json!("approval"));
            map.insert("decision".to_string(), json!(action));
        }
    }
    Some(object)
}

#[derive(Deserialize)]
struct ContextItemInput {
    content: String,
    attachments: Vec<Attachment>,
    embeds: Vec<String>,
    forwarded: bool,
}

fn plan_str(params: &Value, key: &str) -> String {
    params.get(key).and_then(|entry| entry.as_str()).unwrap_or_default().to_string()
}

fn plan_opt_str(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(|entry| entry.as_str()).map(|text| text.to_string())
}

fn clip_text(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() > limit {
        let take = limit.saturating_sub(1);
        format!("{}…", String::from_utf16_lossy(&units[..take]))
    } else {
        text.to_string()
    }
}

fn button_plans(params: &Value) -> Vec<Value> {
    let prefix = plan_str(params, "prefix");
    let buttons: Vec<Value> = match params.get("buttons") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    buttons
        .iter()
        .map(|button| {
            let action = button.get("action").and_then(|entry| entry.as_str()).unwrap_or_default();
            let token = button.get("token").and_then(|entry| entry.as_str()).unwrap_or_default();
            let label = button.get("label").and_then(|entry| entry.as_str()).unwrap_or_default();
            let style = match button.get("style").and_then(|entry| entry.as_str()) {
                Some("primary") => "primary",
                Some("danger") => "danger",
                _ => "secondary",
            };
            json!({"customId": format!("{prefix}{action}:{token}"), "label": label, "style": style})
        })
        .collect()
}

fn text_limit(params: &Value) -> usize {
    params.get("textLimit").and_then(|entry| entry.as_u64()).unwrap_or(2000) as usize
}

fn post_plan(params: &Value) -> Value {
    let mut request = json!({
        "op": "createMessage",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
        "content": clip_text(&plan_str(params, "text"), text_limit(params)),
        "replyTo": plan_opt_str(params, "threadId"),
        "buttons": button_plans(params),
    });
    if let Some(Value::Array(embeds)) = params.get("embeds")
        && !embeds.is_empty()
    {
        request["embeds"] = json!(embeds);
    }
    json!({"request": request})
}

fn edit_plan(params: &Value) -> Value {
    json!({"request": {
        "op": "editMessage",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
        "messageId": plan_str(params, "messageId"),
        "content": clip_text(&plan_str(params, "text"), text_limit(params)),
        "buttons": button_plans(params),
    }})
}

fn delete_plan(params: &Value) -> Value {
    json!({"request": {
        "op": "deleteMessage",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
        "messageId": plan_str(params, "messageId"),
    }})
}

fn react_plan(params: &Value, emoji: String) -> Value {
    json!({"request": {
        "op": "react",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
        "messageId": plan_str(params, "messageId"),
        "emoji": emoji,
        "on": params.get("on").and_then(|entry| entry.as_bool()).unwrap_or(false),
    }})
}

fn status_react_plan(params: &Value) -> Result<Value, String> {
    let emoji = match plan_str(params, "reaction").as_str() {
        "received" => "\u{1f440}",
        "done" => "\u{2705}",
        "failed" => "\u{274c}",
        "stopped" => "\u{23f9}\u{fe0f}",
        _ => return Err("unknown reaction".to_string()),
    };
    Ok(react_plan(params, emoji.to_string()))
}

fn interaction_reply_plan(params: &Value) -> Value {
    json!({"request": {
        "op": "interactionReply",
        "guildId": plan_str(params, "guildId"),
        "interactionId": plan_str(params, "interactionId"),
        "content": clip_text(&plan_str(params, "text"), text_limit(params)),
    }})
}

fn upload_plan(params: &Value) -> Value {
    let mut request = json!({
        "op": "upload",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
        "replyTo": plan_opt_str(params, "threadId"),
        "filename": plan_str(params, "filename"),
    });
    if let Some(content) = plan_opt_str(params, "content") {
        request["content"] = json!(content);
    }
    json!({"request": request})
}

fn parse_snowflake(text: &str) -> Option<u128> {
    if text.is_empty() || !text.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    text.parse::<u128>().ok()
}

fn list_messages_plan(params: &Value) -> Value {
    json!({"request": {
        "op": "listMessages",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
        "after": plan_str(params, "after"),
        "limit": params.get("limit").and_then(|entry| entry.as_u64()).unwrap_or(100),
    }})
}

fn member_plan(params: &Value) -> Value {
    json!({"request": {
        "op": "member",
        "guildId": plan_str(params, "guildId"),
        "userId": plan_str(params, "userId"),
    }})
}

fn channel_plan(params: &Value) -> Value {
    json!({"request": {
        "op": "channel",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
    }})
}

fn list_channels_plan(params: &Value) -> Value {
    json!({"request": {"op": "listChannels", "guildId": plan_str(params, "guildId")}})
}

fn list_roles_plan(params: &Value) -> Value {
    json!({"request": {"op": "listRoles", "guildId": plan_str(params, "guildId")}})
}

fn plan_params(method: &str, input: &Value) -> Value {
    let (names, nulls): (&[&str], &[&str]) = match method {
        "postPlan" => (
            &["guildId", "channelId", "threadId", "text", "buttons", "embeds", "prefix", "textLimit"],
            &["embeds"],
        ),
        "editPlan" => (
            &["guildId", "channelId", "messageId", "text", "buttons", "prefix", "textLimit"],
            &[],
        ),
        "deletePlan" => (&["guildId", "channelId", "messageId"], &[]),
        "reactPlan" => (&["guildId", "channelId", "messageId", "emoji", "on"], &[]),
        "statusReactPlan" => (&["guildId", "channelId", "messageId", "reaction", "on"], &[]),
        "interactionReplyPlan" => (&["guildId", "interactionId", "text", "textLimit"], &[]),
        "uploadPlan" => (&["guildId", "channelId", "threadId", "filename", "content"], &["content"]),
        "listMessagesPlan" => (&["guildId", "channelId", "after", "limit"], &[]),
        "memberPlan" => (&["guildId", "userId"], &[]),
        "channelPlan" => (&["guildId", "channelId"], &[]),
        "listChannelsPlan" => (&["guildId"], &[]),
        "listRolesPlan" => (&["guildId"], &[]),
        _ => (&[], &[]),
    };
    let record = input.as_object();
    let mut out = serde_json::Map::new();
    for name in names {
        let constant = match *name {
            "prefix" => Some(json!("openbot:")),
            "textLimit" => Some(json!(2_000)),
            "limit" => (method == "listMessagesPlan").then(|| json!(100)),
            _ => None,
        };
        let value = if let Some(constant) = constant {
            Some(constant)
        } else if nulls.contains(name) {
            Some(record.and_then(|values| values.get(*name)).cloned().unwrap_or(Value::Null))
        } else {
            record.and_then(|values| values.get(*name)).cloned()
        };
        if let Some(value) = value {
            out.insert((*name).to_string(), value);
        }
    }
    Value::Object(out)
}

fn epoch_ms(params: &Value) -> Option<u128> {
    params.get("epochMs").and_then(|entry| entry.as_str()).and_then(parse_snowflake)
}

fn snowflake_ms_value(ms: i64, epoch: u128, minus_one: bool) -> Result<u128, String> {
    if ms < 0 || (ms as u128) < epoch {
        return Err("ms before epoch".to_string());
    }
    let value = ((ms as u128) - epoch) << 22;
    Ok(if minus_one { value.saturating_sub(1) } else { value })
}

fn snowflake_at(params: &Value) -> Result<Value, String> {
    let ms = params.get("ms").and_then(|entry| entry.as_i64()).ok_or("invalid ms")?;
    let epoch = epoch_ms(params).ok_or("invalid epoch")?;
    let value = snowflake_ms_value(ms, epoch, params.get("minusOne").and_then(|entry| entry.as_bool()).unwrap_or(false))?;
    Ok(json!({"text": value.to_string()}))
}

fn preceding_cursor(params: &Value) -> Result<Value, String> {
    let before = parse_snowflake(&plan_str(params, "beforeId")).ok_or("invalid snowflake")?;
    let epoch = epoch_ms(params).ok_or("invalid epoch")?;
    let window = params.get("windowMs").and_then(|entry| entry.as_u64()).ok_or("invalid window")? as u128;
    let time = (before >> 22) + epoch;
    let start = time.checked_sub(window).ok_or("window before epoch")?;
    if start < epoch {
        return Err("window before epoch".to_string());
    }
    let value = ((start - epoch) << 22).saturating_sub(1);
    Ok(json!({"text": value.to_string()}))
}

#[derive(Deserialize)]
struct SlimMessage {
    id: String,
    #[serde(rename = "authorIsBot", default)]
    author_is_bot: bool,
    #[serde(rename = "replyToId", default)]
    reply_to_id: Option<String>,
}

#[derive(Deserialize)]
struct VisibleMessage {
    id: String,
    content: String,
    #[serde(rename = "authorIsBot", default)]
    author_is_bot: bool,
    #[serde(rename = "attachments", default)]
    attachments: u64,
    #[serde(rename = "embeds", default)]
    embeds: u64,
    #[serde(rename = "forwarded", default)]
    forwarded: bool,
}

fn slim_from_value(value: &Value) -> Result<SlimMessage, String> {
    if !value.is_object() {
        return Err("invalid message".to_string());
    }
    let id = required_text(value.get("id"))?;
    let author_is_bot = match value.get("authorIsBot") {
        None => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err("invalid message".to_string()),
    };
    let reply_to_id = match value.get("replyToId") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("invalid message".to_string()),
    };
    Ok(SlimMessage { id, author_is_bot, reply_to_id })
}

fn select_messages(
    kind: &str,
    thread_key: &str,
    before: u128,
    pages: &Value,
) -> Result<Vec<(usize, String, Value)>, String> {
    let raw_pages = pages.as_array().ok_or("invalid pages")?;
    let mut items: Vec<(usize, SlimMessage, Value)> = Vec::new();
    for page in raw_pages {
        let list = page.as_array().ok_or("invalid pages")?;
        for item in list {
            let index = items.len();
            let slim = slim_from_value(item)?;
            items.push((index, slim, item.clone()));
        }
    }
    items.sort_by_key(|left| parse_snowflake(&left.1.id));
    match kind {
        "chain" => {
            let mut bot_posts: HashSet<String> = HashSet::new();
            let mut selected: Vec<(usize, String, Value)> = Vec::new();
            for (index, message, value) in items {
                let Some(id_value) = parse_snowflake(&message.id) else { continue };
                if id_value >= before {
                    break;
                }
                if message.author_is_bot {
                    if message.reply_to_id.as_deref() != Some(thread_key) {
                        continue;
                    }
                    bot_posts.insert(message.id.clone());
                    selected.push((index, message.id, value));
                    continue;
                }
                let follows_bot = message
                    .reply_to_id
                    .as_ref()
                    .map(|reply| bot_posts.contains(reply))
                    .unwrap_or(false);
                if message.id == thread_key
                    || message.reply_to_id.as_deref() == Some(thread_key)
                    || follows_bot
                {
                    selected.push((index, message.id, value));
                }
            }
            Ok(selected)
        }
        "preceding" => {
            let mut selected: Vec<(usize, String, Value)> = items
                .into_iter()
                .filter(|(_, message, _)| {
                    parse_snowflake(&message.id).map(|value| value < before).unwrap_or(false)
                })
                .map(|(index, message, value)| (index, message.id, value))
                .collect();
            if selected.len() > PRECEDING_MESSAGES {
                selected = selected.split_off(selected.len() - PRECEDING_MESSAGES);
            }
            Ok(selected)
        }
        _ => Err(format!("unknown history kind {kind}")),
    }
}

fn chain_select(params: &Value) -> Result<Value, String> {
    let thread_key = plan_str(params, "threadKey");
    let before = parse_snowflake(&plan_str(params, "before")).ok_or("invalid snowflake")?;
    let selected = select_messages("chain", &thread_key, before, params.get("pages").unwrap_or(&Value::Null))?;
    Ok(json!({"ids": selected.into_iter().map(|(_, id, _)| id).collect::<Vec<_>>()}))
}

fn preceding_select(params: &Value) -> Result<Value, String> {
    let before = parse_snowflake(&plan_str(params, "before")).ok_or("invalid snowflake")?;
    let selected = select_messages("preceding", "", before, params.get("pages").unwrap_or(&Value::Null))?;
    Ok(json!({"ids": selected.into_iter().map(|(_, id, _)| id).collect::<Vec<_>>()}))
}

fn history_start(params: &Value) -> Result<Value, String> {
    let kind = plan_str(params, "kind");
    let before = plan_str(params, "before");
    match kind.as_str() {
        "chain" => {
            let thread_key = parse_snowflake(&plan_str(params, "threadKey")).ok_or("invalid snowflake")?;
            let cursor = thread_key.checked_sub(1).ok_or("invalid snowflake")?;
            Ok(json!({"cursor": cursor.to_string()}))
        }
        "preceding" => {
            let before_value = parse_snowflake(&before).ok_or("invalid snowflake")?;
            let time = (before_value >> 22) + DISCORD_EPOCH_MS;
            let start = time.checked_sub(PRECEDING_WINDOW_MS).ok_or("window before epoch")?;
            if start < DISCORD_EPOCH_MS {
                return Err("window before epoch".to_string());
            }
            let cursor = ((start - DISCORD_EPOCH_MS) << 22).saturating_sub(1);
            Ok(json!({"cursor": cursor.to_string()}))
        }
        _ => Err(format!("unknown history kind {kind}")),
    }
}

fn history_page(params: &Value) -> Result<Value, String> {
    let batch_length = params.get("batchLength").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let pages_used = params.get("pagesUsed").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let last_id = match params.get("lastId") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("invalid snowflake".to_string()),
    };
    let before = match params.get("before") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(parse_snowflake(text).ok_or("invalid snowflake")?),
        Some(_) => return Err("invalid snowflake".to_string()),
    };
    let complete = last_id.is_none() || batch_length < LIST_MESSAGES_LIMIT;
    let reached_before = before.is_some_and(|before_value| {
        last_id
            .as_deref()
            .and_then(parse_snowflake)
            .map(|value| value >= before_value)
            .unwrap_or(false)
    });
    let done = complete || reached_before || pages_used >= HISTORY_PAGES;
    Ok(json!({"done": done, "cursor": last_id}))
}

fn history_select(params: &Value) -> Result<Value, String> {
    let kind = plan_str(params, "kind");
    let before = parse_snowflake(&plan_str(params, "before")).ok_or("invalid snowflake")?;
    let thread_key = plan_str(params, "threadKey");
    let selected = select_messages(&kind, &thread_key, before, params.get("pages").unwrap_or(&Value::Null))?;
    Ok(json!({"indices": selected.into_iter().map(|(index, _, _)| index).collect::<Vec<_>>()}))
}

fn visible_select(params: &Value) -> Result<Value, String> {
    let messages: Vec<VisibleMessage> =
        serde_json::from_value(params.get("messages").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
    let exclude_bots = params.get("excludeBots").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let after = match params.get("afterId") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(parse_snowflake(text).ok_or("invalid snowflake")?),
        Some(_) => return Err("invalid snowflake".to_string()),
    };
    let mut ids: Vec<String> = Vec::new();
    for message in &messages {
        if exclude_bots && message.author_is_bot {
            continue;
        }
        if after.is_some_and(|after_value| !parse_snowflake(&message.id).map(|value| value > after_value).unwrap_or(false)) {
            continue;
        }
        if !discord_plain_text(&message.content).is_empty() || message.attachments > 0 || message.embeds > 0 || message.forwarded {
            ids.push(message.id.clone());
        }
    }
    Ok(json!({"ids": ids}))
}

fn history_visible_message(message: &Value, exclude_bots: bool, after: Option<u128>) -> Result<bool, String> {
    if !message.is_object() {
        return Err("invalid message".to_string());
    }
    let id = parse_snowflake(&required_text(message.get("id"))?).ok_or("invalid snowflake")?;
    if exclude_bots && message.get("authorIsBot").and_then(Value::as_bool).unwrap_or(false) {
        return Ok(false);
    }
    if after.is_some_and(|after_value| id <= after_value) {
        return Ok(false);
    }
    let content = message.get("content").and_then(Value::as_str).unwrap_or_default();
    let attachments = message
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    let embeds = message
        .get("embeds")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    let forwarded = message.get("forwarded").and_then(Value::as_bool).unwrap_or(false);
    Ok(!discord_plain_text(content).is_empty() || attachments || embeds || forwarded)
}

fn visible_messages(params: &Value) -> Result<Value, String> {
    let messages = params.get("messages").and_then(Value::as_array).ok_or("invalid messages")?;
    let exclude_bots = params.get("excludeBots").and_then(Value::as_bool).unwrap_or(false);
    let after = match params.get("afterId") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(parse_snowflake(text).ok_or("invalid snowflake")?),
        Some(_) => return Err("invalid snowflake".to_string()),
    };
    let mut indices: Vec<usize> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if history_visible_message(message, exclude_bots, after)? {
            indices.push(index);
        }
    }
    Ok(json!({"indices": indices}))
}

fn message_mention_ids(params: &Value) -> Result<Value, String> {
    let messages = params.get("messages").and_then(Value::as_array).ok_or("invalid messages")?;
    let mut ids: Vec<String> = Vec::new();
    for message in messages {
        if !message.is_object() {
            return Err("invalid message".to_string());
        }
        let mut parts: Vec<String> = vec![
            message
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        ];
        if let Some(embeds) = message.get("embeds").and_then(Value::as_array) {
            parts.extend(embeds.iter().filter_map(Value::as_str).map(|text| text.to_string()));
        }
        ids.extend(discord_mention_ids(&parts.join("\n")));
    }
    Ok(json!({"ids": ids}))
}

#[derive(Deserialize)]
struct EntryMessage {
    id: String,
    #[serde(rename = "authorName")]
    author_name: String,
    #[serde(rename = "authorIsBot")]
    author_is_bot: bool,
    content: String,
    #[serde(rename = "sentAt")]
    sent_at: String,
    #[serde(default)]
    attachments: Vec<Attachment>,
    #[serde(default)]
    embeds: Vec<String>,
    #[serde(default)]
    forwarded: bool,
}

fn entries(params: &Value) -> Result<Value, String> {
    let messages: Vec<EntryMessage> =
        serde_json::from_value(params.get("messages").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
    let names = mention_name_pairs(params);
    let contexts: Vec<String> = messages
        .iter()
        .map(|message| discord_context_text(&discord_plain_text(&message.content), &message.attachments, &message.embeds, message.forwarded))
        .collect();
    let named = apply_mention_names(&contexts, &names);
    let results: Vec<Value> = messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            let author_name = if message.author_is_bot {
                format!("{} (bot)", message.author_name)
            } else {
                message.author_name.clone()
            };
            let mut entry = json!({
                "id": message.id,
                "authorName": author_name,
                "text": named.get(index).cloned().unwrap_or_default(),
                "sentAt": message.sent_at,
            });
            if !message.attachments.is_empty() {
                entry["files"] = json!(message.attachments.iter().map(inbound_file).collect::<Vec<_>>());
            }
            entry
        })
        .collect();
    Ok(json!({"messages": results}))
}

#[derive(Deserialize, Serialize)]
struct RecentState {
    limit: u64,
    #[serde(rename = "nowMs")]
    now_ms: i64,
    #[serde(rename = "windowIndex")]
    window_index: usize,
    cursor: String,
    #[serde(rename = "callsUsed")]
    calls_used: u64,
    #[serde(rename = "readCount")]
    read_count: u64,
    complete: bool,
    #[serde(rename = "leftOut")]
    left_out: i64,
    none: bool,
}

fn recent_state(params: &Value) -> Result<RecentState, String> {
    serde_json::from_value(params.get("state").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())
}

fn recent_window_cursor(now_ms: i64, window_index: usize) -> Result<String, String> {
    let window = RECENT_WINDOWS_MS.get(window_index).ok_or("invalid recent window")?;
    let ms = now_ms.checked_sub(*window).ok_or("ms before epoch")?;
    Ok(snowflake_ms_value(ms, DISCORD_EPOCH_MS, true)?.to_string())
}

fn recent_start(params: &Value) -> Result<Value, String> {
    let now_ms = params.get("nowMs").and_then(Value::as_i64).ok_or("invalid now")?;
    let limit = params.get("limit").and_then(Value::as_u64).ok_or("invalid limit")?;
    if matches!(params.get("threadKey"), Some(Value::String(text)) if !text.is_empty()) {
        let ms = now_ms.checked_add(CLOCK_MARGIN_MS).ok_or("ms before epoch")?;
        let before = snowflake_ms_value(ms, DISCORD_EPOCH_MS, false)?;
        return Ok(json!({"mode": "thread", "before": before.to_string()}));
    }
    let state = RecentState {
        limit,
        now_ms,
        window_index: 0,
        cursor: recent_window_cursor(now_ms, 0)?,
        calls_used: 0,
        read_count: 0,
        complete: false,
        left_out: 0,
        none: false,
    };
    Ok(json!({"mode": "channel", "state": state}))
}

fn recent_read(params: &Value) -> Result<Value, String> {
    let mut state = recent_state(params)?;
    let batch_length = params.get("batchLength").and_then(Value::as_u64).unwrap_or(0);
    let last_id = match params.get("lastId") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("invalid snowflake".to_string()),
    };
    state.calls_used += 1;
    state.read_count += batch_length;
    state.complete = last_id.is_none() || batch_length < LIST_MESSAGES_LIMIT;
    if let Some(last) = last_id {
        state.cursor = last;
    }
    let done = state.complete || state.calls_used >= RECENT_CALLS;
    Ok(json!({"state": state, "done": done}))
}

fn recent_window(params: &Value) -> Result<Value, String> {
    let mut state = recent_state(params)?;
    let has_visible = params.get("hasVisible").and_then(Value::as_bool).unwrap_or(false);
    let visible_count = params.get("visibleCount").and_then(Value::as_u64).unwrap_or(0);
    let use_visible = state.complete || !has_visible;
    if !use_visible {
        return Ok(json!({"state": state, "useVisible": false, "breakAfter": true}));
    }
    state.left_out = state.read_count as i64 - visible_count as i64;
    let is_last_window = state.window_index + 1 >= RECENT_WINDOWS_MS.len();
    state.none = state.complete && state.read_count == 0 && is_last_window;
    let break_after = !state.complete
        || visible_count >= state.limit
        || state.calls_used >= RECENT_CALLS
        || is_last_window;
    if !break_after {
        state.window_index += 1;
        state.read_count = 0;
        state.complete = false;
        state.cursor = recent_window_cursor(state.now_ms, state.window_index)?;
    }
    Ok(json!({"state": state, "useVisible": true, "breakAfter": break_after}))
}

fn left_out_note_text(count: i64) -> String {
    let messages = if count == 1 {
        "1 message of this channel has no text or files that OpenBot can read, so it is left out.".to_string()
    } else {
        format!("{count} messages of this channel have no text or files that OpenBot can read, so they are left out.")
    };
    format!("{messages} Possible causes: Discord gives OpenBot the text of a message only when the message mentions OpenBot, or the message is a system message, such as a member join. A person can mention OpenBot in a message so that OpenBot can read it.")
}

fn recent_result(params: &Value) -> Result<Value, String> {
    let state = recent_state(params)?;
    let messages = params.get("messages").and_then(Value::as_array).ok_or("invalid messages")?;
    let mut parsed: Vec<(u128, usize)> = Vec::with_capacity(messages.len());
    for (index, message) in messages.iter().enumerate() {
        if !message.is_object() {
            return Err("invalid message".to_string());
        }
        let id = message.get("id").and_then(Value::as_str).ok_or("invalid message")?;
        parsed.push((parse_snowflake(id).ok_or("invalid snowflake")?, index));
    }
    parsed.sort_by_key(|entry| entry.0);
    let indices: Vec<usize> = if state.limit == 0 || (parsed.len() as u64) <= state.limit {
        parsed.into_iter().map(|(_, index)| index).collect()
    } else {
        let skip = parsed.len() - state.limit as usize;
        parsed.into_iter().skip(skip).map(|(_, index)| index).collect()
    };
    let note = if state.none {
        Value::String(NO_RECENT_MESSAGES.to_string())
    } else if state.left_out > 0 && (indices.len() as u64) < state.limit {
        Value::String(left_out_note_text(state.left_out))
    } else {
        Value::Null
    };
    Ok(json!({"indices": indices, "note": note}))
}

fn upload_text_plan(params: &Value) -> Result<Value, String> {
    let markdown = plan_str(params, "markdown");
    let chunks = chunk_markdown(&markdown, CHUNK_CHARACTERS);
    let content = if chunks.len() == 1 {
        chunks.into_iter().next().unwrap_or_default()
    } else {
        String::new()
    };
    if trim_is_empty(&content) {
        return Ok(json!({"request": Value::Null}));
    }
    Ok(json!({"request": {
        "op": "upload",
        "guildId": plan_str(params, "guildId"),
        "channelId": plan_str(params, "channelId"),
        "replyTo": plan_opt_str(params, "threadId"),
        "filename": plan_str(params, "filename"),
        "content": content,
    }}))
}

fn places_result(params: &Value) -> Result<Value, String> {
    let decoded = channels_decode(params)?;
    let mapped = places_map(&json!({
        "channels": decoded.get("channels").cloned().unwrap_or(Value::Null),
        "omitted": decoded.get("omitted").cloned().unwrap_or(Value::Null),
    }))?;
    let mut result = json!({"places": mapped.get("places").cloned().unwrap_or(Value::Null)});
    if let Some(note) = mapped.get("note").and_then(Value::as_str) {
        result["note"] = json!(note);
    }
    Ok(result)
}

fn cdn_allowed_origins(params: &Value) -> Vec<String> {
    match params.get("allowedOrigins") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
            .collect(),
        _ => CDN_ORIGINS.iter().map(|origin| (*origin).to_string()).collect(),
    }
}

fn cdn_url_allowed(params: &Value) -> Result<Value, String> {
    let url = params.get("url").and_then(Value::as_str).ok_or("invalid url")?;
    let allowed = cdn_allowed_origins(params);
    let allowed_flag = match url_origin(url) {
        Some(origin) => allowed.iter().any(|entry| entry.eq_ignore_ascii_case(&origin)),
        None => false,
    };
    Ok(json!({"allowed": allowed_flag}))
}

fn cdn_response(params: &Value) -> Result<Value, String> {
    let url = params.get("url").and_then(Value::as_str).ok_or("invalid url")?;
    let status = params.get("status").and_then(Value::as_u64).ok_or("invalid status")?;
    let has_body = params.get("hasBody").and_then(Value::as_bool).unwrap_or(false);
    let location = match params.get("location") {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    let content_length = params.get("contentLength").and_then(Value::as_f64).unwrap_or(0.0);
    let max_bytes = params.get("maxBytes").and_then(Value::as_f64).ok_or("invalid max bytes")?;
    let redirects = params.get("redirects").and_then(Value::as_u64).unwrap_or(0);
    if (300..400).contains(&status) {
        return match location {
            Some(location) if redirects < REDIRECT_LIMIT => {
                Ok(json!({"action": "redirect", "url": resolve_redirect(url, &location)}))
            }
            _ => Ok(json!({"action": "error", "code": "redirect"})),
        };
    }
    if !(200..300).contains(&status) || !has_body {
        return Ok(json!({"action": "error", "code": format!("http_{status}")}));
    }
    if content_length > max_bytes {
        return Ok(json!({"action": "error", "code": "too_large"}));
    }
    Ok(json!({"action": "ok"}))
}

fn page_step(params: &Value) -> Result<Value, String> {
    let batch_length = params.get("batchLength").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let list_limit = params.get("listLimit").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let pages_used = params.get("pagesUsed").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let pages_limit = params.get("pagesLimit").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let last_id = match params.get("lastId") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err("invalid snowflake".to_string()),
    };
    let before = match params.get("before") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(parse_snowflake(text).ok_or("invalid snowflake")?),
        Some(_) => return Err("invalid snowflake".to_string()),
    };
    let complete = last_id.is_none() || batch_length < list_limit;
    let reached_before = before.is_some_and(|before_value| {
        last_id
            .as_deref()
            .and_then(parse_snowflake)
            .map(|value| value >= before_value)
            .unwrap_or(false)
    });
    let done = complete || reached_before || pages_used >= pages_limit;
    Ok(json!({"complete": complete, "done": done, "cursor": last_id}))
}

fn recent_window_step(params: &Value) -> Result<Value, String> {
    let complete = params.get("complete").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let has_visible = params.get("hasVisible").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let visible_count = params.get("visibleCount").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let read_length = params.get("readLength").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let is_last_window = params.get("isLastWindow").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let calls_used = params.get("callsUsed").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let calls_limit = params.get("callsLimit").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let limit = params.get("limit").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let use_visible = !(!complete && has_visible);
    let none = use_visible && complete && read_length == 0 && is_last_window;
    let break_after = !use_visible || !complete || visible_count >= limit || calls_used >= calls_limit;
    Ok(json!({"useVisible": use_visible, "none": none, "breakAfter": break_after}))
}

const CHUNK_FENCE: &str = "```";

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn js_trim_char(ch: char) -> bool {
    matches!(ch, '\t'..='\r' | ' ' | '\u{00a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

fn trim_is_empty(text: &str) -> bool {
    text.chars().all(js_trim_char)
}

fn hard_split(line: &str, size: usize) -> Vec<String> {
    if size == 0 {
        return vec![line.to_string()];
    }
    let units: Vec<u16> = line.encode_utf16().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0;
    while index < units.len() {
        let mut end = (index + size).min(units.len());
        if end - index > 1 && end < units.len() {
            let before = units[end - 1];
            let after = units[end];
            if (0xd800..=0xdbff).contains(&before) && (0xdc00..=0xdfff).contains(&after) {
                end -= 1;
            }
        }
        parts.push(String::from_utf16_lossy(&units[index..end]));
        index = end;
    }
    parts
}

fn chunk_markdown(text: &str, limit: usize) -> Vec<String> {
    let reserve = CHUNK_FENCE.len() + 1;
    let threshold = limit.saturating_sub(reserve * 2);
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_fence = false;
    for line in text.split('\n') {
        let pieces: Vec<String> = if threshold > 0 && utf16_len(line) > threshold {
            hard_split(line, threshold)
        } else {
            vec![line.to_string()]
        };
        for piece in pieces {
            let next = if current.is_empty() { piece.clone() } else { format!("{current}\n{piece}") };
            if utf16_len(&next) + if in_fence { reserve } else { 0 } > limit {
                if !trim_is_empty(&current) {
                    chunks.push(if in_fence { format!("{current}\n{CHUNK_FENCE}") } else { current.clone() });
                    current = if in_fence { CHUNK_FENCE.to_string() } else { String::new() };
                }
                current = if current.is_empty() { piece.clone() } else { format!("{current}\n{piece}") };
            } else {
                current = next;
            }
        }
        if line.trim_start_matches(js_trim_char).starts_with(CHUNK_FENCE) {
            in_fence = !in_fence;
        }
    }
    if !trim_is_empty(&current) && current != CHUNK_FENCE {
        chunks.push(current);
    }
    if chunks.is_empty() { vec![String::new()] } else { chunks }
}

enum DownloadError {
    Code(String),
    Io(String),
}

fn url_origin(value: &str) -> Option<String> {
    let (scheme_raw, rest) = value.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme.is_empty() {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let after_user = authority.rsplit('@').next().unwrap_or_default();
    let (host, port) = if let Some(stripped) = after_user.strip_prefix('[') {
        let end = stripped.find(']')?;
        let host = stripped[..end].to_ascii_lowercase();
        let tail = &stripped[end + 1..];
        let port = tail.strip_prefix(':').and_then(|text| text.parse::<u64>().ok());
        (host, port)
    } else {
        match after_user.split_once(':') {
            Some((host, port)) => (host.to_ascii_lowercase(), port.parse::<u64>().ok()),
            None => (after_user.to_ascii_lowercase(), None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let is_default_port = (scheme == "https" && port == Some(443)) || (scheme == "http" && port == Some(80));
    match port {
        Some(port) if !is_default_port => Some(format!("{scheme}://{host}:{port}")),
        _ => Some(format!("{scheme}://{host}")),
    }
}

fn trusted_origin(url: &str, allowed: &[String]) -> bool {
    match url_origin(url) {
        Some(origin) => allowed.iter().any(|entry| entry.eq_ignore_ascii_case(&origin)),
        None => false,
    }
}

fn resolve_redirect(current: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_string();
    }
    let scheme = current.split("://").next().unwrap_or("https");
    if let Some(rest) = location.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if location.starts_with('/') {
        let authority = current.split("://").nth(1).unwrap_or_default().split(['/', '?', '#']).next().unwrap_or_default();
        return format!("{scheme}://{authority}{location}");
    }
    if location.starts_with('?') {
        let base = current.split(['?', '#']).next().unwrap_or(current);
        return format!("{base}{location}");
    }
    let base = current.split(['?', '#']).next().unwrap_or(current);
    match base.rfind('/') {
        Some(index) => format!("{}{}", &base[..=index], location),
        None => location.to_string(),
    }
}

enum DownloadSink<'a> {
    File(&'a str),
    Memory,
}

enum SinkWriter {
    File(std::fs::File),
    Memory(Vec<u8>),
}

impl Write for SinkWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            SinkWriter::File(file) => file.write(buf),
            SinkWriter::Memory(bytes) => bytes.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            SinkWriter::File(file) => file.flush(),
            SinkWriter::Memory(bytes) => bytes.flush(),
        }
    }
}

enum AttemptOk {
    Written(u64),
    Bytes(Vec<u8>),
}

fn download_attempt(
    agent: &ureq::Agent,
    initial_url: &str,
    sink: DownloadSink<'_>,
    max_bytes: u64,
    allowed: &[String],
    opened: &mut bool,
) -> Result<AttemptOk, DownloadError> {
    let mut current = initial_url.to_string();
    for redirects in 0.. {
        if !trusted_origin(&current, allowed) {
            return Err(DownloadError::Code("untrusted_file_url".to_string()));
        }
        let mut response = agent
            .get(&current)
            .call()
            .map_err(|error| DownloadError::Io(error.to_string()))?;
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
                _ => return Err(DownloadError::Code("redirect".to_string())),
            }
        }
        if !(200..300).contains(&status) {
            return Err(DownloadError::Code(format!("http_{status}")));
        }
        let declared = response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|text| text.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if declared > max_bytes {
            return Err(DownloadError::Code("too_large".to_string()));
        }
        let mut writer = match &sink {
            DownloadSink::File(path) => {
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create(true).truncate(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let file = options.open(path).map_err(|error| DownloadError::Io(error.to_string()))?;
                *opened = true;
                SinkWriter::File(file)
            }
            DownloadSink::Memory => SinkWriter::Memory(Vec::with_capacity(max_bytes.min(1024 * 1024) as usize)),
        };
        let written = {
            use std::io::Read;
            let mut limited = response.body_mut().as_reader().take(max_bytes.saturating_add(1));
            std::io::copy(&mut limited, &mut writer)
        }
        .map_err(|error| DownloadError::Io(error.to_string()))?;
        if written > max_bytes {
            return Err(DownloadError::Code("too_large".to_string()));
        }
        return Ok(match writer {
            SinkWriter::File(_) => AttemptOk::Written(written),
            SinkWriter::Memory(bytes) => AttemptOk::Bytes(bytes),
        });
    }
    Err(DownloadError::Code("redirect".to_string()))
}

fn download_request(params: &Value) -> (String, u64, Vec<String>, ureq::Agent) {
    let url = params.get("url").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let max_bytes = params.get("maxBytes").and_then(|entry| entry.as_u64()).unwrap_or(0);
    let mut allowed: Vec<String> = params
        .get("allowedOrigins")
        .and_then(|entry| entry.as_array())
        .map(|array| array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    if allowed.is_empty() {
        allowed = vec![
            "https://cdn.discordapp.com".to_string(),
            "https://media.discordapp.net".to_string(),
        ];
    }
    let agent = ureq::Agent::new_with_config(
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .build(),
    );
    (url, max_bytes, allowed, agent)
}

fn download_file(params: &Value) -> Result<Value, String> {
    let destination = params.get("destination").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
    let (url, max_bytes, allowed, agent) = download_request(params);
    let mut opened = false;
    let outcome = download_attempt(&agent, &url, DownloadSink::File(&destination), max_bytes, &allowed, &mut opened);
    match outcome {
        Ok(AttemptOk::Written(written)) => Ok(json!({"tag": "ok", "bytesWritten": written})),
        Ok(AttemptOk::Bytes(_)) => Ok(json!({"tag": "io", "message": "unexpected memory outcome"})),
        Err(DownloadError::Code(code)) => {
            if opened {
                let _ = std::fs::remove_file(&destination);
            }
            Ok(json!({"tag": "error", "code": code}))
        }
        Err(DownloadError::Io(message)) => {
            if opened {
                let _ = std::fs::remove_file(&destination);
            }
            Ok(json!({"tag": "io", "message": message}))
        }
    }
}

fn download_bytes(params: &Value) -> Result<Value, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let (url, max_bytes, allowed, agent) = download_request(params);
    let mut opened = false;
    match download_attempt(&agent, &url, DownloadSink::Memory, max_bytes, &allowed, &mut opened) {
        Ok(AttemptOk::Bytes(bytes)) => Ok(json!({"tag": "ok", "bytesBase64": STANDARD.encode(bytes)})),
        Ok(AttemptOk::Written(_)) => Ok(json!({"tag": "io", "message": "unexpected file outcome"})),
        Err(DownloadError::Code(code)) => Ok(json!({"tag": "error", "code": code})),
        Err(DownloadError::Io(message)) => Ok(json!({"tag": "io", "message": message})),
    }
}

fn rate_limit_step(params: &Value) -> Result<Value, String> {
    let is_api_error = params.get("isApiError").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let code = params.get("code").and_then(|entry| entry.as_str()).unwrap_or_default();
    let retry_after_ms = params.get("retryAfterMs").and_then(|entry| entry.as_f64());
    let attempt = params.get("attempt").and_then(|entry| entry.as_i64()).unwrap_or(0);
    let retries = params.get("retries").and_then(|entry| entry.as_i64()).unwrap_or(RATE_LIMIT_RETRIES);
    let wait_limit_ms = params
        .get("waitLimitMs")
        .and_then(|entry| entry.as_f64())
        .unwrap_or(RATE_LIMIT_WAIT_LIMIT_MS);
    let notice_ms = params
        .get("noticeMs")
        .and_then(|entry| entry.as_f64())
        .unwrap_or(RATE_LIMIT_NOTICE_MS);
    let wait_ms = retry_after_ms.unwrap_or(1000.0);
    if !is_api_error || code != "rate_limited" || attempt >= retries || wait_ms > wait_limit_ms {
        return Ok(json!({"action": "fail", "waitMs": 0, "notice": false}));
    }
    Ok(json!({"action": "retry", "waitMs": wait_ms, "notice": wait_ms > notice_ms}))
}

fn post_answer_step(params: &Value) -> Result<Value, String> {
    let phase = params.get("phase").and_then(|entry| entry.as_str()).unwrap_or_default();
    match phase {
        "start" => {
            let has_replace = params.get("hasReplace").and_then(|entry| entry.as_bool()).unwrap_or(false);
            Ok(json!({"action": if has_replace { "edit" } else { "post" }}))
        }
        "editResult" => {
            let success = params.get("success").and_then(|entry| entry.as_bool()).unwrap_or(false);
            Ok(json!({"action": if success { "keep" } else { "deleteAndPost" }}))
        }
        _ => Err(format!("unknown phase {phase}")),
    }
}

fn refused_step(params: &Value) -> Result<Value, String> {
    let is_api_error = params.get("isApiError").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let code = params.get("code").and_then(|entry| entry.as_str()).unwrap_or_default();
    let possibly_posted: Vec<String> = match params.get("possiblyPostedCodes").and_then(|entry| entry.as_array()) {
        Some(array) => array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect(),
        None => POSSIBLY_POSTED_CODES.iter().map(|entry| (*entry).to_string()).collect(),
    };
    let http_prefix = params
        .get("httpPrefix")
        .and_then(|entry| entry.as_str())
        .unwrap_or("http_5");
    let refused = is_api_error && !possibly_posted.iter().any(|entry| *entry == code) && !code.starts_with(http_prefix);
    Ok(json!({"refused": refused}))
}

fn name_decode(params: &Value) -> Result<Value, String> {
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    if !payload.is_object() {
        return Err("invalid name".to_string());
    }
    let name = payload
        .get("name")
        .and_then(|entry| entry.as_str())
        .ok_or("invalid name")?;
    Ok(json!({"name": name}))
}

fn discord_route(params: &Value) -> Value {
    let kind = params.get("kind").and_then(|entry| entry.as_str()).unwrap_or_default();
    let duplicate = params.get("duplicate").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let route = if kind == "removed" {
        "invalidToken"
    } else if duplicate {
        "skip"
    } else if kind == "interaction" {
        "parseInteraction"
    } else {
        "parseMessage"
    };
    json!({"route": route})
}

fn omitted_places_text(count: i64) -> String {
    format!("This server has {count} more places that this list leaves out: the oldest threads first. messaging_post also takes the id of a place that is not listed, such as the last number of its Discord link. messaging_history reads only listed places.")
}

fn places_map(params: &Value) -> Result<Value, String> {
    let omitted = params.get("omitted").and_then(|entry| entry.as_i64()).unwrap_or(0);
    let places: Vec<Value> = params
        .get("channels")
        .and_then(|entry| entry.as_array())
        .map(|array| {
            array
                .iter()
                .map(|channel| {
                    let id = channel.get("id").and_then(|entry| entry.as_str()).unwrap_or_default();
                    let name = channel.get("name").and_then(|entry| entry.as_str()).unwrap_or_default();
                    let kind = channel.get("kind").and_then(|entry| entry.as_str()).unwrap_or_default();
                    let display = if kind == "channel" { format!("#{name}") } else { name.to_string() };
                    json!({"id": id, "name": display, "kind": kind})
                })
                .collect()
        })
        .unwrap_or_default();
    let note = if omitted > 0 { omitted_places_text(omitted) } else { String::new() };
    Ok(json!({"places": places, "note": if omitted > 0 { Value::String(note) } else { Value::Null }}))
}

fn left_out_note(params: &Value) -> Result<Value, String> {
    let count = params.get("count").and_then(|entry| entry.as_i64()).unwrap_or(0);
    Ok(json!({"note": left_out_note_text(count)}))
}

fn sorted_ids(params: &Value) -> Result<Value, String> {
    let ids = text_list_params(params, "ids");
    let mut parsed: Vec<(u128, String)> = Vec::with_capacity(ids.len());
    for id in &ids {
        let value = parse_snowflake(id).ok_or("invalid snowflake")?;
        parsed.push((value, id.clone()));
    }
    parsed.sort_by_key(|entry| entry.0);
    Ok(json!({"ids": parsed.into_iter().map(|entry| entry.1).collect::<Vec<_>>()}))
}

fn snowflake_text(value: Option<&Value>) -> Result<String, String> {
    let text = value.and_then(|entry| entry.as_str()).ok_or("invalid snowflake")?;
    if text.is_empty() || text.len() > 24 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("invalid snowflake".to_string());
    }
    Ok(text.to_string())
}

fn required_text(value: Option<&Value>) -> Result<String, String> {
    value
        .and_then(|entry| entry.as_str())
        .map(|text| text.to_string())
        .ok_or("invalid text".to_string())
}

fn https_url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    if rest.is_empty() || rest.chars().any(|ch| ch == ' ' || ch.is_control()) {
        return false;
    }
    !rest.split(['/', '?', '#']).next().unwrap_or_default().is_empty()
}

fn history_attachment(value: &Value) -> Result<Value, String> {
    if !value.is_object() {
        return Err("invalid attachment".to_string());
    }
    let size_value = value.get("size").ok_or("invalid attachment size")?;
    let size = if let Some(integer) = size_value.as_i64() {
        if integer < 0 {
            return Err("invalid attachment size".to_string());
        }
        integer
    } else if let Some(float) = size_value.as_f64() {
        if float < 0.0 || float.fract() != 0.0 || float > 9_007_199_254_740_992.0 {
            return Err("invalid attachment size".to_string());
        }
        float as i64
    } else {
        return Err("invalid attachment size".to_string());
    };
    let url = required_text(value.get("url"))?;
    if !https_url(&url) {
        return Err("invalid attachment url".to_string());
    }
    let content_type = match value.get("contentType") {
        Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => json!(text),
        _ => return Err("invalid attachment contentType".to_string()),
    };
    Ok(json!({
        "id": snowflake_text(value.get("id"))?,
        "filename": required_text(value.get("filename"))?,
        "contentType": content_type,
        "size": size,
        "url": url,
    }))
}

fn history_decode(params: &Value) -> Result<Value, String> {
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    if !payload.is_object() {
        return Err("invalid history".to_string());
    }
    let entries = payload
        .get("messages")
        .and_then(|entry| entry.as_array())
        .ok_or("invalid history")?;
    if entries.len() > 100 {
        return Err("invalid history".to_string());
    }
    let mut messages: Vec<Value> = Vec::new();
    for entry in entries {
        if !entry.is_object() {
            return Err("invalid history message".to_string());
        }
        let author_is_bot = entry
            .get("authorIsBot")
            .and_then(|value| value.as_bool())
            .ok_or("invalid history message")?;
        let reply_to_id = match entry.get("replyToId") {
            Some(Value::Null) => Value::Null,
            other => json!(snowflake_text(other)?),
        };
        let attachments = match entry.get("attachments") {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                if items.len() > 10 {
                    return Err("invalid attachments".to_string());
                }
                let mut decoded = Vec::new();
                for item in items {
                    decoded.push(history_attachment(item)?);
                }
                decoded
            }
            Some(_) => return Err("invalid attachments".to_string()),
        };
        let embeds = match entry.get("embeds") {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                if items.len() > 10 {
                    return Err("invalid embeds".to_string());
                }
                let mut decoded = Vec::new();
                for item in items {
                    let text = required_text(Some(item))?;
                    if utf16_len(&text) > 16_000 {
                        return Err("invalid embeds".to_string());
                    }
                    decoded.push(text);
                }
                decoded
            }
            Some(_) => return Err("invalid embeds".to_string()),
        };
        let forwarded = match entry.get("forwarded") {
            None => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return Err("invalid forwarded".to_string()),
        };
        messages.push(json!({
            "id": snowflake_text(entry.get("id"))?,
            "authorId": snowflake_text(entry.get("authorId"))?,
            "authorName": required_text(entry.get("authorName"))?,
            "authorIsBot": author_is_bot,
            "content": required_text(entry.get("content"))?,
            "replyToId": reply_to_id,
            "sentAt": required_text(entry.get("sentAt"))?,
            "attachments": attachments,
            "embeds": embeds,
            "forwarded": forwarded,
        }));
    }
    Ok(json!({"messages": messages}))
}

fn safe_nonnegative_int(value: &Value) -> Result<i64, String> {
    if let Some(integer) = value.as_i64() {
        if (0..=9_007_199_254_740_991).contains(&integer) {
            return Ok(integer);
        }
        return Err("invalid integer".to_string());
    }
    if let Some(float) = value.as_f64()
        && float >= 0.0
        && float.fract() == 0.0
        && float <= 9_007_199_254_740_991.0
    {
        return Ok(float as i64);
    }
    Err("invalid integer".to_string())
}

fn channels_decode(params: &Value) -> Result<Value, String> {
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    if !payload.is_object() {
        return Err("invalid channels".to_string());
    }
    let entries = payload
        .get("channels")
        .and_then(|entry| entry.as_array())
        .ok_or("invalid channels")?;
    if entries.len() > 500 {
        return Err("invalid channels".to_string());
    }
    let omitted = match payload.get("omitted") {
        None => 0,
        Some(value) => safe_nonnegative_int(value)?,
    };
    let mut channels: Vec<Value> = Vec::new();
    for entry in entries {
        if !entry.is_object() {
            return Err("invalid channel".to_string());
        }
        let kind = entry.get("kind").and_then(|value| value.as_str()).unwrap_or_default();
        if kind != "channel" && kind != "thread" {
            return Err("invalid channel kind".to_string());
        }
        channels.push(json!({
            "id": snowflake_text(entry.get("id"))?,
            "name": required_text(entry.get("name"))?,
            "kind": kind,
        }));
    }
    Ok(json!({"channels": channels, "omitted": omitted}))
}

fn roles_decode(params: &Value) -> Result<Value, String> {
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    if !payload.is_object() {
        return Err("invalid roles".to_string());
    }
    let entries = payload
        .get("roles")
        .and_then(|entry| entry.as_array())
        .ok_or("invalid roles")?;
    if entries.len() > 250 {
        return Err("invalid roles".to_string());
    }
    let mut roles: Vec<Value> = Vec::new();
    for entry in entries {
        if !entry.is_object() {
            return Err("invalid role".to_string());
        }
        roles.push(json!({
            "id": snowflake_text(entry.get("id"))?,
            "name": required_text(entry.get("name"))?,
        }));
    }
    Ok(json!({"roles": roles}))
}

fn message_id_decode(params: &Value) -> Result<Value, String> {
    let payload = params.get("payload").cloned().unwrap_or(Value::Null);
    if !payload.is_object() {
        return Err("invalid message id".to_string());
    }
    Ok(json!({"messageId": snowflake_text(payload.get("messageId"))?}))
}

fn dispatch(method: &str, params: Value) -> Result<Value, String> {
    match method {
        "inboundMessage" => {
            let message: InboundMessageInput = serde_json::from_value(params.get("message").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
            Ok(json!({"message": discord_inbound_message(&message)}))
        }
        "inboundAction" => {
            let interaction: InboundInteractionInput = serde_json::from_value(params.get("interaction").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
            let prefix = params.get("prefix").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            Ok(json!({"action": discord_inbound_action(&interaction, &prefix)}))
        }
        "mentionIds" => {
            let text = params.get("text").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            Ok(json!({"ids": discord_mention_ids(&text)}))
        }
        "mentionIdsBatch" => {
            let texts: Vec<String> = params.get("texts").and_then(|entry| entry.as_array()).map(|array| array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect()).unwrap_or_default();
            let mut ids: Vec<String> = Vec::new();
            for text in &texts {
                ids.extend(discord_mention_ids(text));
            }
            Ok(json!({"ids": ids}))
        }
        "plainText" => {
            let text = params.get("text").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            Ok(json!({"text": discord_plain_text(&text)}))
        }
        "postAnswerStep" => post_answer_step(&params),
        "refusedStep" => refused_step(&params),
        "placesMap" => places_map(&params),
        "leftOutNote" => left_out_note(&params),
        "nameDecode" => name_decode(&params),
        "discordRoute" => Ok(discord_route(&params)),
        "sortedIds" => sorted_ids(&params),
        "historyDecode" => history_decode(&params),
        "channelsDecode" => channels_decode(&params),
        "rolesDecode" => roles_decode(&params),
        "messageIdDecode" => message_id_decode(&params),
        "applyMentionNames" => {
            let texts = text_list_params(&params, "texts");
            let names = mention_name_pairs(&params);
            Ok(json!({"texts": apply_mention_names(&texts, &names)}))
        }
        "contextText" => {
            let text = params.get("text").and_then(|entry| entry.as_str()).unwrap_or_default().to_string();
            let attachments: Vec<Attachment> = serde_json::from_value(params.get("attachments").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
            let embeds: Vec<String> = params.get("embeds").and_then(|entry| entry.as_array()).map(|array| array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect()).unwrap_or_default();
            let forwarded = params.get("forwarded").and_then(|entry| entry.as_bool()).unwrap_or(false);
            Ok(json!({"text": discord_context_text(&text, &attachments, &embeds, forwarded)}))
        }
        "contextTexts" => {
            let items: Vec<ContextItemInput> = serde_json::from_value(params.get("items").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
            let texts: Vec<String> = items.iter().map(|item| discord_context_text(&discord_plain_text(&item.content), &item.attachments, &item.embeds, item.forwarded)).collect();
            Ok(json!({"texts": texts}))
        }
        "inboundFile" => {
            let attachment: Attachment = serde_json::from_value(params.get("attachment").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
            Ok(json!({"file": inbound_file(&attachment)}))
        }
        "inboundFilesBatch" => {
            let lists: Vec<Vec<Attachment>> = serde_json::from_value(params.get("lists").cloned().unwrap_or(Value::Null)).map_err(|error| error.to_string())?;
            let files: Vec<Vec<Value>> = lists.iter().map(|list| list.iter().map(inbound_file).collect()).collect();
            Ok(json!({"files": files}))
        }
        "listMessagesPlan" => Ok(list_messages_plan(&plan_params("listMessagesPlan", &params))),
        "memberPlan" => Ok(member_plan(&plan_params("memberPlan", &params))),
        "channelPlan" => Ok(channel_plan(&plan_params("channelPlan", &params))),
        "listChannelsPlan" => Ok(list_channels_plan(&plan_params("listChannelsPlan", &params))),
        "listRolesPlan" => Ok(list_roles_plan(&plan_params("listRolesPlan", &params))),
        "snowflakeAt" => snowflake_at(&params),
        "precedingCursor" => preceding_cursor(&params),
        "chainSelect" => chain_select(&params),
        "precedingSelect" => preceding_select(&params),
        "visibleSelect" => visible_select(&params),
        "pageStep" => page_step(&params),
        "recentWindowStep" => recent_window_step(&params),
        "downloadFile" => download_file(&params),
        "downloadBytes" => download_bytes(&params),
        "rateLimitStep" => rate_limit_step(&params),
        "chunks" => {
            let limit = params
                .get("limit")
                .and_then(|entry| entry.as_u64())
                .unwrap_or(CHUNK_CHARACTERS as u64) as usize;
            Ok(json!({"chunks": chunk_markdown(&plan_str(&params, "text"), limit)}))
        }
        "placesResult" => places_result(&params),
        "uploadTextPlan" => upload_text_plan(&params),
        "historyStart" => history_start(&params),
        "historyPage" => history_page(&params),
        "historySelect" => history_select(&params),
        "visibleMessages" => visible_messages(&params),
        "messageMentionIds" => message_mention_ids(&params),
        "entries" => entries(&params),
        "recentStart" => recent_start(&params),
        "recentRead" => recent_read(&params),
        "recentWindow" => recent_window(&params),
        "recentResult" => recent_result(&params),
        "cdnUrlAllowed" => cdn_url_allowed(&params),
        "cdnResponse" => cdn_response(&params),
        "postPlan" => Ok(post_plan(&plan_params("postPlan", &params))),
        "editPlan" => Ok(edit_plan(&plan_params("editPlan", &params))),
        "deletePlan" => Ok(delete_plan(&plan_params("deletePlan", &params))),
        "reactPlan" => {
            let plan = plan_params("reactPlan", &params);
            Ok(react_plan(&plan, plan_str(&plan, "emoji")))
        }
        "statusReactPlan" => status_react_plan(&plan_params("statusReactPlan", &params)),
        "interactionReplyPlan" => Ok(interaction_reply_plan(&plan_params("interactionReplyPlan", &params))),
        "uploadPlan" => Ok(upload_plan(&plan_params("uploadPlan", &params))),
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
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        let id = request.get("id").and_then(|value| value.as_u64()).unwrap_or(0);
        let method = request.get("method").and_then(|value| value.as_str()).unwrap_or_default().to_string();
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
