use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
}

fn b64_lenient_decode(text: &str) -> Vec<u8> {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch == '=' {
            break;
        }
        let value = match ch {
            'A'..='Z' => u32::from(ch as u8 - b'A'),
            'a'..='z' => u32::from(ch as u8 - b'a') + 26,
            '0'..='9' => u32::from(ch as u8 - b'0') + 52,
            '+' => 62,
            '/' => 63,
            _ => continue,
        };
        bits = (bits << 6) | value;
        bit_count += 6;
        if bit_count >= 8 {
            bit_count -= 8;
            out.push((bits >> bit_count) as u8);
        }
    }
    out
}

fn b64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(*chunk.get(1).unwrap_or(&0));
        let third = u32::from(*chunk.get(2).unwrap_or(&0));
        let combined = (first << 16) | (second << 8) | third;
        out.push(ALPHABET[(combined >> 18) as usize & 63] as char);
        out.push(ALPHABET[(combined >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(combined >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[combined as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn user_part(jid: &str) -> &str {
    let before_at = jid.split('@').next().unwrap_or("");
    before_at.split(':').next().unwrap_or("")
}

fn table_get<'a>(table: &'a Value, key: &str) -> Option<&'a str> {
    table.get(key).and_then(Value::as_str)
}

const SAVED_HISTORY_NOTE: &str = "WhatsApp sends no older messages to OpenBot. OpenBot has only the messages that it received after the number was linked and the chat was allowed, for 90 days, also those that the user sent from the phone or another linked device. An outgoing message is from this number: the user, or OpenBot. Fewer messages here does not mean that the connection has a problem: tell the user what OpenBot can read.";
const FILE_BYTES_LIMIT: f64 = 64.0 * 1024.0 * 1024.0;
const CAPTION_LIMIT: usize = 1024;
const EDIT_WINDOW_MS: f64 = 14.0 * 60_000.0;

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_list_field(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn masked_number(number: &str) -> String {
    let units: Vec<u16> = number.encode_utf16().collect();
    if units.len() <= 4 {
        return number.to_string();
    }
    let bullets = "•".repeat(units.len() - 4);
    let tail = String::from_utf16_lossy(&units[units.len() - 4..]);
    format!("+{bullets}{tail}")
}

fn user_jid(number: &str) -> String {
    format!("{number}@s.whatsapp.net")
}

fn identity_parts(me_id: Option<&str>, me_lid: Option<&str>) -> Option<(String, Option<String>)> {
    let number = me_id.filter(|candidate| !candidate.is_empty()).map(user_part);
    let number = number.filter(|candidate| !candidate.is_empty())?;
    let lid = me_lid
        .filter(|candidate| !candidate.is_empty())
        .map(|value| format!("{}@lid", user_part(value)));
    Some((number.to_string(), lid))
}

fn number_forms(number: &str) -> Vec<String> {
    let digits: Vec<char> = number.chars().collect();
    let all_digits = !digits.is_empty() && digits.iter().all(|ch| ch.is_ascii_digit());
    if all_digits && number.starts_with("55") {
        let area_ok = matches!(digits.get(2), Some('1'..='9'))
            && matches!(digits.get(3), Some('1'..='9'));
        if area_ok && digits.len() == 13 && digits[4] == '9' && matches!(digits[5], '6'..='9') {
            let area: String = digits[2..4].iter().collect();
            let local: String = digits[5..].iter().collect();
            return vec![number.to_string(), format!("55{area}{local}")];
        }
        if area_ok && digits.len() == 12 && matches!(digits[4], '6'..='9') {
            let area: String = digits[2..4].iter().collect();
            let local: String = digits[4..].iter().collect();
            return vec![number.to_string(), format!("55{area}9{local}")];
        }
    }
    if all_digits && number.starts_with("52") {
        if digits.len() == 13 && digits[2] == '1' && matches!(digits[3], '2'..='9') {
            let local: String = digits[3..].iter().collect();
            return vec![number.to_string(), format!("52{local}")];
        }
        if digits.len() == 12 && matches!(digits[2], '2'..='9') {
            let local: String = digits[2..].iter().collect();
            return vec![number.to_string(), format!("521{local}")];
        }
    }
    vec![number.to_string()]
}

fn any_form_in(number: &str, list: &[String]) -> bool {
    number_forms(number)
        .iter()
        .any(|form| list.iter().any(|entry| entry == form))
}

fn reply_thread_key(reply: Option<&str>) -> String {
    match reply {
        None => "dm".to_string(),
        Some(value) => value.split(':').next().unwrap_or("").to_string(),
    }
}

fn quote_id(reply: Option<&str>) -> Option<String> {
    let value = reply?;
    let mut parts = value.split(':');
    let key = parts.next().unwrap_or("");
    let reply_to = parts.next().unwrap_or("");
    if !reply_to.is_empty() {
        Some(reply_to.to_string())
    } else if !key.is_empty() && key != "dm" {
        Some(key.to_string())
    } else {
        None
    }
}

fn clean_phone_number(raw: &str) -> Option<String> {
    let digits: String = raw
        .chars()
        .filter(|ch| !is_js_space(*ch) && !matches!(ch, '(' | ')' | '+' | '-'))
        .collect();
    if (5..=20).contains(&digits.len()) && digits.chars().all(|ch| ch.is_ascii_digit()) {
        Some(digits)
    } else {
        None
    }
}

fn place_id_for(place_id: &str, own_number: Option<&str>, contacts: &[String]) -> String {
    let mut parts = place_id.split('@');
    let user = parts.next().unwrap_or("");
    let domain = parts.next();
    if domain.is_some() && domain != Some("s.whatsapp.net") {
        return place_id.to_string();
    }
    let raw_user = user.split(':').next().unwrap_or("");
    let Some(number) = clean_phone_number(raw_user) else {
        return place_id.to_string();
    };
    let Some(own) = own_number else {
        return place_id.to_string();
    };
    let saved = number_forms(&number)
        .into_iter()
        .find(|form| form == own || contacts.contains(form));
    match saved {
        Some(form) => user_jid(&form),
        None => place_id.to_string(),
    }
}

fn element_plan(extension: &str, name: &str, mime_type: &str, size: f64) -> Result<Value, String> {
    if size == 0.0 || size > FILE_BYTES_LIMIT {
        return Ok(Value::Null);
    }
    let image = match extension {
        ".jpg" | ".jpeg" => Some("image/jpeg"),
        ".png" => Some("image/png"),
        ".webp" => Some("image/webp"),
        _ => None,
    };
    if let Some(image_mime) = image {
        return Ok(serde_json::json!({"kind": "image", "mimeType": image_mime}));
    }
    let document_mime = match extension {
        ".htm" | ".html" => "text/html",
        _ => mime_type,
    };
    let sliced = slice_utf16(name, 255)?;
    let file_name = if sliced.is_empty() {
        "file".to_string()
    } else {
        sliced
    };
    Ok(serde_json::json!({
        "kind": "document",
        "mimeType": document_mime,
        "fileName": file_name
    }))
}

fn message_key(channel: &str, message_id: &str, facts: Option<&Value>) -> Map<String, Value> {
    let from_me = facts
        .and_then(|value| value.get("fromMe"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let participant = facts
        .and_then(|value| value.get("participant"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let mut key = Map::new();
    key.insert("remoteJid".to_string(), Value::String(channel.to_string()));
    key.insert("id".to_string(), Value::String(message_id.to_string()));
    key.insert("fromMe".to_string(), Value::Bool(from_me));
    if let Some(participant) = participant {
        key.insert("participant".to_string(), Value::String(participant.to_string()));
    }
    key
}

fn target_channel<'a>(request: &'a Value) -> Option<&'a str> {
    request
        .get("target")
        .and_then(|target| field_str(target, "platformChannelId"))
        .or_else(|| field_str(request, "platformChannelId"))
        .or_else(|| field_str(request, "channel"))
}

fn content_with_mentions(text: &str, numbers: Option<&Vec<Value>>) -> Value {
    let mut content = Map::new();
    content.insert("text".to_string(), Value::String(text.to_string()));
    if let Some(numbers) = numbers {
        let mentions: Vec<Value> = numbers
            .iter()
            .filter_map(Value::as_str)
            .map(|number| Value::String(user_jid(number)))
            .collect();
        if !mentions.is_empty() {
            content.insert("mentions".to_string(), Value::Array(mentions));
        }
    }
    Value::Object(content)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "credentials" => {
            let store_id = field_str(&request, "storeId").unwrap_or("");
            let key_text = field_str(&request, "storeKey").unwrap_or("");
            let decoded = b64_lenient_decode(key_text);
            let flag = |key: &str| field_str(&request, key) != Some("0");
            let mut out = Map::new();
            out.insert("storeId".to_string(), Value::String(store_id.to_string()));
            out.insert("storeKeyBase64".to_string(), Value::String(b64_encode(&decoded)));
            out.insert("ownNumber".to_string(), Value::Bool(flag("ownNumber")));
            out.insert("workingMessage".to_string(), Value::Bool(flag("workingMessage")));
            out.insert("statusReactions".to_string(), Value::Bool(flag("statusReactions")));
            Ok(Value::Object(out))
        }
        "identity" => {
            let Some((number, lid)) = identity_parts(
                field_str(&request, "meId"),
                field_str(&request, "meLid"),
            ) else {
                return object_or_null_result(None);
            };
            let mut out = Map::new();
            out.insert("number".to_string(), Value::String(number));
            out.insert(
                "lid".to_string(),
                lid.map_or(Value::Null, Value::String),
            );
            object_or_null_result(Some(out))
        }
        "workspaceIdentity" => {
            let workspace =
                if let Some((number, _lid)) =
                    identity_parts(field_str(&request, "meId"), field_str(&request, "meLid"))
                {
                    let masked = masked_number(&number);
                    let name = field_str(&request, "name")
                        .map(js_trim)
                        .filter(|value| !value.is_empty());
                    let workspace_name = match name {
                        Some(name) => format!("{name} ({masked})"),
                        None => masked,
                    };
                    let mut item = Map::new();
                    item.insert("workspaceId".to_string(), Value::String(number.clone()));
                    item.insert("workspaceName".to_string(), Value::String(workspace_name));
                    item.insert("botUserId".to_string(), Value::String(number));
                    item.insert("appId".to_string(), Value::String("whatsapp".to_string()));
                    item.insert("missingScopes".to_string(), Value::Array(Vec::new()));
                    Value::Object(item)
                } else {
                    Value::Null
                };
            let mut out = Map::new();
            out.insert("workspace".to_string(), workspace);
            Ok(Value::Object(out))
        }
        "maskedNumber" => {
            let number = field_str(&request, "number").ok_or_else(invalid)?;
            string_result(masked_number(number))
        }
        "userPart" => {
            let jid = field_str(&request, "jid").ok_or_else(invalid)?;
            string_result(user_part(jid).to_string())
        }
        "unconfirmed" => nullable_string_result(
            field_bool(&request, "isUnconfirmed")
                .unwrap_or(false)
                .then(|| field_str(&request, "messageId").map(str::to_string))
                .flatten(),
        ),
        "workspaceId" => {
            let token = field_str(&request, "token").ok_or_else(invalid)?;
            let digest = Sha256::digest(token.as_bytes());
            let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            string_result(format!("wa-{}", &hex[..24]))
        }
        "outboundFile" => {
            let extension = field_str(&request, "extension").ok_or_else(invalid)?;
            let images = request.get("images").ok_or_else(invalid)?;
            let videos = request.get("videos").ok_or_else(invalid)?;
            let audios = request.get("audios").ok_or_else(invalid)?;
            let documents = request.get("documents").ok_or_else(invalid)?;
            let num = |key: &str| request.get(key).and_then(Value::as_f64).ok_or_else(invalid);
            let (kind, mime_type, limit) = if let Some(mime) = table_get(images, extension) {
                ("image", mime.to_string(), num("imageBytes")?)
            } else if let Some(mime) = table_get(videos, extension) {
                ("video", mime.to_string(), num("fileBytes")?)
            } else if let Some(mime) = table_get(audios, extension) {
                ("audio", mime.to_string(), num("fileBytes")?)
            } else {
                (
                    "document",
                    table_get(documents, extension).map_or_else(
                        || "application/octet-stream".to_string(),
                        str::to_string,
                    ),
                    num("fileBytes")?,
                )
            };
            let mut out = Map::new();
            out.insert("kind".to_string(), Value::String(kind.to_string()));
            out.insert("mimeType".to_string(), Value::String(mime_type));
            out.insert(
                "limit".to_string(),
                serde_json::to_value(limit).map_err(|_| invalid())?,
            );
            Ok(Value::Object(out))
        }
        "outboundMessage" => {
            let kind = field_str(&request, "kind").ok_or_else(invalid)?;
            let id = field_str(&request, "id").ok_or_else(invalid)?;
            let name = field_str(&request, "name").unwrap_or("");
            let caption = field_str(&request, "caption").unwrap_or("");
            let mut payload = Map::new();
            payload.insert("id".to_string(), Value::String(id.to_string()));
            let mut out = Map::new();
            match kind {
                "image" | "video" => {
                    if !caption.is_empty() {
                        payload.insert("caption".to_string(), Value::String(caption.to_string()));
                    }
                    out.insert("type".to_string(), Value::String(kind.to_string()));
                    out.insert(kind.to_string(), Value::Object(payload));
                }
                "audio" => {
                    out.insert("type".to_string(), Value::String("audio".to_string()));
                    out.insert("audio".to_string(), Value::Object(payload));
                }
                "document" => {
                    let sliced = slice_utf16(name, 255)?;
                    payload.insert(
                        "filename".to_string(),
                        Value::String(if sliced.is_empty() { "file".to_string() } else { sliced }),
                    );
                    if !caption.is_empty() {
                        payload.insert("caption".to_string(), Value::String(caption.to_string()));
                    }
                    out.insert("type".to_string(), Value::String("document".to_string()));
                    out.insert("document".to_string(), Value::Object(payload));
                }
                _ => return Err(invalid()),
            }
            object_or_null_result(Some(out))
        }
        "mediaOf" => {
            let fields = request
                .get("fields")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            for field in fields {
                if field_bool(field, "present").unwrap_or(false) {
                    let media_type = field_str(field, "type").ok_or_else(invalid)?;
                    let payload = field.get("payload").cloned().ok_or_else(invalid)?;
                    let mut out = Map::new();
                    out.insert("type".to_string(), Value::String(media_type.to_string()));
                    out.insert("payload".to_string(), payload);
                    return object_or_null_result(Some(out));
                }
            }
            object_or_null_result(None)
        }
        "inboundFile" => {
            let media_type = field_str(&request, "type").ok_or_else(invalid)?;
            let id = field_str(&request, "id").ok_or_else(invalid)?;
            let extensions = request.get("extensions").ok_or_else(invalid)?;
            let mime_raw = field_str(&request, "mimeType");
            let mime_type = mime_raw
                .map(|value| js_trim(value.split(';').next().unwrap_or("")))
                .filter(|trimmed| !trimmed.is_empty())
                .map_or_else(|| "application/octet-stream".to_string(), str::to_string);
            let base = if field_bool(&request, "voice").unwrap_or(false) {
                "voice-message"
            } else {
                media_type
            };
            let filename = field_str(&request, "filename").map(js_trim).filter(|trimmed| !trimmed.is_empty());
            let name = match filename {
                Some(name) => name.to_string(),
                None => format!(
                    "{base}{}",
                    table_get(extensions, &mime_type).unwrap_or("")
                ),
            };
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(id.to_string()));
            out.insert("name".to_string(), Value::String(name));
            out.insert("mimeType".to_string(), Value::String(mime_type));
            out.insert("size".to_string(), Value::from(0));
            out.insert("url".to_string(), Value::String(id.to_string()));
            Ok(Value::Object(out))
        }
        "savedName" => {
            let name = field_str(&request, "name").ok_or_else(invalid)?;
            let trimmed = js_trim(name);
            if !trimmed.is_empty() && trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
                string_result(String::new())
            } else {
                string_result(trimmed.to_string())
            }
        }
        "recent" => {
            let platform_channel_id = field_str(&request, "platformChannelId").ok_or_else(invalid)?;
            let own_number = field_str(&request, "ownNumber");
            let limit = request.get("limit").and_then(Value::as_f64).ok_or_else(invalid)?;
            let saved = request.get("saved").and_then(Value::as_array).ok_or_else(invalid)?;
            let own_chat = own_number.map_or(true, |own| platform_channel_id == user_jid(own));
            let mut messages = Vec::with_capacity(saved.len());
            for entry in saved {
                let mut fields = entry.as_object().ok_or_else(invalid)?.clone();
                let author = fields
                    .remove("authorId")
                    .and_then(|value| value.as_str().map(str::to_string))
                    .unwrap_or_default();
                let direction = if own_chat || author.is_empty() {
                    None
                } else if own_number == Some(author.as_str()) {
                    Some("outgoing")
                } else {
                    Some("incoming")
                };
                if let Some(direction) = direction {
                    fields.insert("direction".to_string(), Value::String(direction.to_string()));
                }
                messages.push(Value::Object(fields));
            }
            let mut out = Map::new();
            if (saved.len() as f64) < limit {
                out.insert(
                    "note".to_string(),
                    Value::String(SAVED_HISTORY_NOTE.to_string()),
                );
            }
            out.insert("messages".to_string(), Value::Array(messages));
            Ok(Value::Object(out))
        }
        "filePlan" => {
            let extension = field_str(&request, "extension").ok_or_else(invalid)?;
            let name = field_str(&request, "name").ok_or_else(invalid)?;
            let mime_type = field_str(&request, "mimeType").unwrap_or("");
            let size = request.get("size").and_then(Value::as_f64).ok_or_else(invalid)?;
            let plan = element_plan(extension, name, mime_type, size)?;
            let mut out = Map::new();
            out.insert("plan".to_string(), plan);
            Ok(Value::Object(out))
        }
        "fileCaption" => {
            let chunks = request.get("chunks").and_then(Value::as_array).ok_or_else(invalid)?;
            let raw = if chunks.len() == 1 {
                chunks[0].as_str().ok_or_else(invalid)?
            } else {
                ""
            };
            let caption = if raw.is_empty() || raw.encode_utf16().count() > CAPTION_LIMIT {
                None
            } else {
                Some(raw.to_string())
            };
            nullable_string_result(caption)
        }
        "postStops" => {
            let message = field_str(&request, "message").unwrap_or("");
            let stops = matches!(
                message,
                "place_not_allowed"
                    | "place_read_only"
                    | "no_account"
                    | "not_linked"
                    | "not_connected"
                    | "not_confirmed"
            );
            bool_result(stops)
        }
        "editWindow" => {
            let published = request
                .get("sentAt")
                .and_then(Value::as_f64)
                .zip(request.get("now").and_then(Value::as_f64))
                .is_some_and(|(sent_at, now)| now - sent_at <= EDIT_WINDOW_MS);
            bool_result(published)
        }
        "statusText" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let actions: Vec<&str> = request
                .get("buttons")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|button| field_str(button, "action")).collect())
                .unwrap_or_default();
            let mut parts = vec![text.to_string()];
            if actions.contains(&"accept")
                && actions.contains(&"decline")
                && let Some(menu) = field_str(&request, "approvalMenu").filter(|value| !value.is_empty())
            {
                parts.push(menu.to_string());
            }
            if actions.contains(&"stop")
                && let Some(menu) = field_str(&request, "stopMenu").filter(|value| !value.is_empty())
            {
                parts.push(menu.to_string());
            }
            string_result(parts.join("\n\n"))
        }
        "mentions" => {
            let numbers = request.get("numbers").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut out = Map::new();
            if !numbers.is_empty() {
                let mut mentions = Vec::with_capacity(numbers.len());
                for number in numbers {
                    let text = number.as_str().ok_or_else(invalid)?;
                    mentions.push(Value::String(user_jid(text)));
                }
                out.insert("mentions".to_string(), Value::Array(mentions));
            }
            Ok(Value::Object(out))
        }
        "placeCheck" => {
            let chat_jid = field_str(&request, "chatJid").ok_or_else(invalid)?;
            let own_number = field_str(&request, "ownNumber").ok_or_else(invalid)?;
            let contacts = string_list_field(&request, "contacts");
            let groups = string_list_field(&request, "groups");
            let read_only = string_list_field(&request, "readOnly");
            let is_group = chat_jid.ends_with("@g.us");
            let user = user_part(chat_jid);
            let allowed = if is_group {
                groups.iter().any(|group| group == chat_jid)
            } else {
                user == own_number || any_form_in(user, &contacts)
            };
            let read_only_chat = if read_only.is_empty() {
                false
            } else if is_group {
                read_only.iter().any(|group| group == chat_jid)
            } else {
                any_form_in(user, &read_only)
            };
            let error = if !allowed {
                Value::String("place_not_allowed".to_string())
            } else if read_only_chat {
                Value::String("place_read_only".to_string())
            } else {
                Value::Null
            };
            let account = if !is_group
                && user != own_number
                && chat_jid.ends_with("@s.whatsapp.net")
            {
                Value::String(user.to_string())
            } else {
                Value::Null
            };
            let mut out = Map::new();
            out.insert("error".to_string(), error);
            out.insert("account".to_string(), account);
            Ok(Value::Object(out))
        }
        "answerPlan" => {
            let channel = target_channel(&request).ok_or_else(invalid)?;
            let chunks = request.get("chunks").and_then(Value::as_array).ok_or_else(invalid)?;
            let numbers = request.get("numbers").and_then(Value::as_array);
            let chunk_text = |index: usize| chunks.get(index).and_then(Value::as_str).unwrap_or("");
            let chunk_numbers = |index: usize| -> Option<&Vec<Value>> {
                numbers
                    .and_then(|all| all.get(index))
                    .and_then(Value::as_array)
            };
            let replace = field_str(&request, "replaceMessageId").filter(|value| !value.is_empty());
            let sent_at = request.get("sentAt").and_then(Value::as_f64);
            let now = request.get("now").and_then(Value::as_f64);
            let edit_allowed = replace.is_some()
                && chunk_numbers(0).is_none_or(Vec::is_empty)
                && sent_at
                    .zip(now)
                    .is_some_and(|(sent, current)| current - sent <= EDIT_WINDOW_MS);
            let first = chunk_text(0);
            let edit = if edit_allowed {
                let mut key = Map::new();
                key.insert("remoteJid".to_string(), Value::String(channel.to_string()));
                key.insert(
                    "id".to_string(),
                    Value::String(replace.unwrap_or_default().to_string()),
                );
                key.insert("fromMe".to_string(), Value::Bool(true));
                let mut content = Map::new();
                content.insert("text".to_string(), Value::String(first.to_string()));
                content.insert("edit".to_string(), Value::Object(key));
                Value::Object(content)
            } else {
                Value::Null
            };
            let mut rest = Vec::new();
            for index in 1..chunks.len() {
                rest.push(content_with_mentions(chunk_text(index), chunk_numbers(index)));
            }
            let mut out = Map::new();
            out.insert("edit".to_string(), edit);
            out.insert("first".to_string(), content_with_mentions(first, chunk_numbers(0)));
            out.insert("rest".to_string(), Value::Array(rest));
            out.insert("partial".to_string(), Value::Bool(replace.is_some()));
            Ok(Value::Object(out))
        }
        "places" => {
            let own_number = field_str(&request, "ownNumber").ok_or_else(invalid)?;
            let own_name = field_str(&request, "ownName").ok_or_else(invalid)?;
            let read_only = string_list_field(&request, "readOnly");
            let mut places = Vec::new();
            let mut own = Map::new();
            own.insert("id".to_string(), Value::String(user_jid(own_number)));
            own.insert("name".to_string(), Value::String(own_name.to_string()));
            own.insert("kind".to_string(), Value::String("chat".to_string()));
            places.push(Value::Object(own));
            let contacts = request.get("contacts").and_then(Value::as_array).ok_or_else(invalid)?;
            for contact in contacts {
                let id = field_str(contact, "id").ok_or_else(invalid)?;
                let saved = field_str(contact, "savedName").unwrap_or("");
                let name = if !saved.is_empty() {
                    saved.to_string()
                } else {
                    match field_str(contact, "name") {
                        Some(name) => name.to_string(),
                        None => masked_number(id),
                    }
                };
                let mut place = Map::new();
                place.insert("id".to_string(), Value::String(user_jid(id)));
                place.insert("name".to_string(), Value::String(name));
                place.insert("kind".to_string(), Value::String("chat".to_string()));
                if read_only.iter().any(|entry| entry == id) {
                    place.insert("readOnly".to_string(), Value::Bool(true));
                }
                places.push(Value::Object(place));
            }
            let groups = request.get("groups").and_then(Value::as_array).ok_or_else(invalid)?;
            for group in groups {
                let id = field_str(group, "id").ok_or_else(invalid)?;
                let name = field_str(group, "name").ok_or_else(invalid)?;
                let mut place = Map::new();
                place.insert("id".to_string(), Value::String(id.to_string()));
                place.insert("name".to_string(), Value::String(name.to_string()));
                place.insert("kind".to_string(), Value::String("channel".to_string()));
                if read_only.iter().any(|entry| entry == id) {
                    place.insert("readOnly".to_string(), Value::Bool(true));
                }
                places.push(Value::Object(place));
            }
            let mut out = Map::new();
            out.insert("places".to_string(), Value::Array(places));
            Ok(Value::Object(out))
        }
        "placeId" => {
            let place_id = field_str(&request, "placeId").ok_or_else(invalid)?;
            let own_number = field_str(&request, "ownNumber");
            let contacts = string_list_field(&request, "contacts");
            string_result(place_id_for(place_id, own_number, &contacts))
        }
        "directChat" => {
            let channel = field_str(&request, "platformChannelId").ok_or_else(invalid)?;
            if channel.ends_with("@g.us") {
                return object_or_null_result(None);
            }
            let user = user_part(channel);
            if user.is_empty() {
                return object_or_null_result(None);
            }
            let mut chat = Map::new();
            chat.insert("userId".to_string(), Value::String(user.to_string()));
            chat.insert("threadKey".to_string(), Value::String("dm".to_string()));
            object_or_null_result(Some(chat))
        }
        "mention" => {
            let user_id = field_str(&request, "userId").ok_or_else(invalid)?;
            let value = if !user_id.is_empty() && user_id.chars().all(|ch| ch.is_ascii_digit()) {
                format!("@{user_id}")
            } else {
                user_id.to_string()
            };
            string_result(value)
        }
        "threadKey" => {
            let reply = field_str(&request, "replyThreadId");
            string_result(reply_thread_key(reply))
        }
        "threadKeyFor" => {
            let target = request.get("target");
            let chat_jid = target
                .and_then(|value| field_str(value, "platformChannelId"))
                .or_else(|| field_str(&request, "chatJid"))
                .ok_or_else(invalid)?;
            let reply = target
                .and_then(|value| field_str(value, "replyThreadId"))
                .or_else(|| field_str(&request, "replyThreadId"));
            let post_id = field_str(&request, "postId").ok_or_else(invalid)?;
            let value = if !chat_jid.ends_with("@g.us") {
                "dm".to_string()
            } else {
                match reply {
                    Some(reply) if !reply.is_empty() => reply_thread_key(Some(reply)),
                    _ => post_id.to_string(),
                }
            };
            string_result(value)
        }
        "quoteId" => {
            let reply = field_str(&request, "replyThreadId");
            nullable_string_result(quote_id(reply))
        }
        "quotedMessage" => {
            let channel = target_channel(&request).ok_or_else(invalid)?;
            let message_id = field_str(&request, "messageId").ok_or_else(invalid)?;
            let facts = request.get("facts");
            let key = message_key(channel, message_id, facts);
            let text = facts
                .and_then(|value| value.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut message = Map::new();
            message.insert("conversation".to_string(), Value::String(text.to_string()));
            let mut out = Map::new();
            out.insert("key".to_string(), Value::Object(key));
            out.insert("message".to_string(), Value::Object(message));
            Ok(Value::Object(out))
        }
        "reactContent" => {
            let channel = target_channel(&request).ok_or_else(invalid)?;
            let message_id = field_str(&request, "messageId").ok_or_else(invalid)?;
            let reaction = field_str(&request, "reaction").ok_or_else(invalid)?;
            let on = field_bool(&request, "on").unwrap_or(false);
            let key = message_key(channel, message_id, request.get("facts"));
            let text = if on {
                match reaction {
                    "received" => "👀",
                    "done" => "✅",
                    "failed" => "❌",
                    "stopped" => "🫡",
                    _ => "",
                }
            } else {
                ""
            };
            let mut react = Map::new();
            react.insert("text".to_string(), Value::String(text.to_string()));
            react.insert("key".to_string(), Value::Object(key));
            let mut out = Map::new();
            out.insert("react".to_string(), Value::Object(react));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_driver_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_driver_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
