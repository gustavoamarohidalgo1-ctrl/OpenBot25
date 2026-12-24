use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const DISCORD_EPOCH_MS: i128 = 1_420_070_400_000;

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

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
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

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "buttons" => {
            let buttons = request
                .get("buttons")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let styles = request.get("styles").and_then(Value::as_object).ok_or_else(invalid)?;
            let mut out = Vec::new();
            for button in buttons {
                let record = button.as_object().ok_or_else(invalid)?;
                let custom_id = record
                    .get("customId")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let label = record.get("label").and_then(Value::as_str).ok_or_else(invalid)?;
                let style = match record.get("styleKey") {
                    Some(Value::String(key)) => styles
                        .get(key)
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(invalid)?,
                    _ => "secondary".to_string(),
                };
                let mut entry = Map::new();
                entry.insert("customId".to_string(), Value::String(custom_id.to_string()));
                entry.insert("label".to_string(), Value::String(label.to_string()));
                entry.insert("style".to_string(), Value::String(style));
                out.push(Value::Object(entry));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        "clipText" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0 && value.fract() == 0.0)
                .ok_or_else(invalid)? as usize;
            if utf16_len(text) > limit {
                string_result(format!("{}\u{2026}", slice_utf16(text, limit.saturating_sub(1))?))
            } else {
                string_result(text.to_string())
            }
        }
        "snowflakeAt" => {
            let milliseconds = request
                .get("milliseconds")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && value.fract() == 0.0)
                .ok_or_else(invalid)?;
            let value = (milliseconds as i128 - DISCORD_EPOCH_MS) << 22;
            string_result(value.to_string())
        }
        "snowflakeTime" => {
            let id = field_str(&request, "id").ok_or_else(invalid)?;
            let parsed: i128 = id.parse().map_err(|_| invalid())?;
            string_result(((parsed >> 22) + DISCORD_EPOCH_MS).to_string())
        }
        "slimMessage" => {
            let message = request.get("message").and_then(Value::as_object).ok_or_else(invalid)?;
            let mut out = Map::new();
            out.insert(
                "id".to_string(),
                Value::String(message.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string()),
            );
            out.insert(
                "authorIsBot".to_string(),
                Value::Bool(message.get("authorIsBot").and_then(Value::as_bool).ok_or_else(invalid)?),
            );
            out.insert(
                "replyToId".to_string(),
                match message.get("replyToId") {
                    Some(Value::String(text)) => Value::String(text.clone()),
                    Some(Value::Null) => Value::Null,
                    _ => return Err(invalid()),
                },
            );
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(out));
            Ok(Value::Object(result))
        }
        "selectedIndices" => {
            let item_ids = string_array(&request, "itemIds")?;
            let ids = string_array(&request, "ids")?;
            let mut indices = Vec::new();
            for id in &ids {
                if let Some(position) = item_ids.iter().rposition(|candidate| candidate == id) {
                    indices.push(Value::from(position as u64));
                }
            }
            let mut result = Map::new();
            result.insert("indices".to_string(), Value::Array(indices));
            Ok(Value::Object(result))
        }
        "trustedCdnUrl" => {
            let origin = field_str(&request, "origin");
            let allowed = string_array(&request, "allowedOrigins")?;
            bool_result(origin.is_some_and(|candidate| allowed.iter().any(|allowed| allowed == candidate)))
        }
        "lookupFailure" => {
            let kind = field_str(&request, "kind").ok_or_else(invalid)?;
            if !matches!(kind, "connection" | "api" | "other") {
                return Err(invalid());
            }
            let code = match request.get("code") {
                Some(Value::String(text)) => Value::String(text.clone()),
                _ => Value::Null,
            };
            let mut out = Map::new();
            out.insert("kind".to_string(), Value::String(kind.to_string()));
            out.insert("code".to_string(), code);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(out));
            Ok(Value::Object(result))
        }
        "responseMessages" => {
            let messages = match request.get("messages") {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter(|item| item.is_object())
                    .cloned()
                    .collect::<Vec<Value>>(),
                _ => Vec::new(),
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(messages));
            Ok(Value::Object(result))
        }
        "finalPostKind" => {
            let kind = field_str(&request, "type").unwrap_or("");
            let status = field_str(&request, "status").unwrap_or("");
            let follow_up = field_bool(&request, "followUp").unwrap_or(false);
            let answer_only = field_bool(&request, "answerOnly").unwrap_or(false);
            let teammate_request = field_bool(&request, "teammateRequest").unwrap_or(false);
            let has_answer = field_bool(&request, "hasAnswer").unwrap_or(false);
            let quiet_answer = field_bool(&request, "quietAnswer").unwrap_or(false);
            let teammate_result = field_bool(&request, "teammateResult").unwrap_or(false);
            let reacts = kind == "cancelled" || !follow_up;
            let reaction: Option<&str> = if reacts {
                if kind == "cancelled" || status == "interrupted" {
                    Some("stopped")
                } else if status == "failed" {
                    Some("failed")
                } else {
                    Some("done")
                }
            } else {
                None
            };
            let outcome = if kind == "cancelled" || status == "interrupted" {
                "stopped"
            } else if status == "failed" {
                "failed"
            } else if has_answer && (quiet_answer || teammate_result) {
                "none"
            } else if has_answer {
                "answer"
            } else if answer_only || teammate_request {
                "none"
            } else {
                "checkDelegated"
            };
            let mut result = Map::new();
            result.insert("kind".to_string(), Value::String(outcome.to_string()));
            result.insert(
                "reaction".to_string(),
                reaction.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            Ok(Value::Object(result))
        }
        "linkTarget" => {
            let channel = field_str(&request, "platformChannelId").ok_or_else(invalid)?;
            let thread = request.get("threadKey").cloned().unwrap_or(Value::Null);
            let mut target = Map::new();
            target.insert("platformChannelId".to_string(), Value::String(channel.to_string()));
            target.insert("replyThreadId".to_string(), thread);
            let mut result = Map::new();
            result.insert("target".to_string(), Value::Object(target));
            Ok(Value::Object(result))
        }
        "searchedNote" => {
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            let mut parts: Vec<String> = Vec::new();
            if let Some(note) = field_str(&request, "note")
                && !note.is_empty()
            {
                parts.push(note.to_string());
            }
            parts.push(format!("query and before searched only the newest {limit} messages."));
            string_result(parts.join(" "))
        }
        "tooLargeParts" => {
            let is_error = field_bool(&request, "isError").unwrap_or(false);
            let code = request.get("code").and_then(Value::as_str).map(str::to_string);
            let mut result = Map::new();
            result.insert("isError".to_string(), Value::Bool(is_error));
            result.insert("code".to_string(), code.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "isAnswer" => {
            let author = field_str(&request, "author").unwrap_or("");
            let item_type = field_str(&request, "itemType");
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let excluded = string_array(&request, "excludedItemTypes")?;
            let excluded_hit = item_type.is_some_and(|candidate| excluded.iter().any(|item| item == candidate));
            bool_result(author == "assistant" && !excluded_hit && !js_trim(text).is_empty())
        }
        "isTeammateMessage" => {
            let sender_kind = field_str(&request, "senderKind").unwrap_or("");
            let sender_agent_id = field_str(&request, "senderAgentId");
            let recipient = field_str(&request, "recipientAgentId");
            let result = sender_kind == "agent"
                && sender_agent_id.is_some()
                && sender_agent_id != recipient
                && (!field_bool(&request, "hasReplyTo").unwrap_or(false)
                    || field_bool(&request, "followsUp").unwrap_or(false));
            bool_result(result)
        }
        "withMentionNames" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let names = request
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let lookup = |id: &str| -> Option<String> {
                names.iter().find_map(|entry| {
                    let pair = entry.as_array()?;
                    if pair.len() == 2 && pair[0].as_str() == Some(id) {
                        pair[1].as_str().map(str::to_string)
                    } else {
                        None
                    }
                })
            };
            let chars: Vec<char> = text.chars().collect();
            let mut out = String::new();
            let mut index = 0usize;
            while index < chars.len() {
                if chars[index] == '@' {
                    let mut end = index + 1;
                    while end < chars.len() && chars[end].is_ascii_alphanumeric() {
                        end += 1;
                    }
                    if end > index + 1 {
                        let id: String = chars[index + 1..end].iter().collect();
                        match lookup(&id) {
                            Some(name) if !name.is_empty() => {
                                out.push('@');
                                out.push_str(&name);
                            }
                            _ => {
                                out.push('@');
                                out.push_str(&id);
                            }
                        }
                        index = end;
                        continue;
                    }
                }
                out.push(chars[index]);
                index += 1;
            }
            string_result(out)
        }
        "normalizeName" => {
            let name = field_str(&request, "name").ok_or_else(invalid)?;
            let mut collapsed = String::new();
            let mut in_space = false;
            for ch in name.chars() {
                if is_js_space(ch) {
                    if !in_space {
                        collapsed.push(' ');
                        in_space = true;
                    }
                } else {
                    collapsed.push(ch);
                    in_space = false;
                }
            }
            string_result(js_trim(&collapsed).to_string())
        }
        "decodeStatusPosts" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let connection_ids = string_array(&request, "connectionIds")?;
            let parsed: Value = serde_json::from_str(text).map_err(|_| invalid())?;
            let record = parsed.as_object().ok_or_else(invalid)?;
            if record.get("version").and_then(Value::as_f64) != Some(1.0) {
                return Err(invalid());
            }
            let posts = record.get("posts").and_then(Value::as_object).ok_or_else(invalid)?;
            let stops = record.get("stops").and_then(Value::as_object).ok_or_else(invalid)?;
            let valid_target = |value: &Value| -> bool {
                value.as_object().is_some_and(|target| {
                    target.get("platformChannelId").is_some_and(Value::is_string)
                        && (target.get("replyThreadId").is_some_and(Value::is_string)
                            || target.get("replyThreadId").is_some_and(Value::is_null))
                })
            };
            let valid_final = |value: &Value| -> bool {
                value.as_object().is_some_and(|final_record| {
                    final_record.get("answer").is_some_and(Value::is_boolean)
                        && final_record.get("text").is_some_and(Value::is_string)
                        && (final_record.get("reaction").is_some_and(Value::is_null)
                            || matches!(
                                final_record.get("reaction").and_then(Value::as_str),
                                Some("done") | Some("stopped") | Some("failed")
                            ))
                        && final_record
                            .get("replacesAnswer")
                            .is_none_or(|flag| flag.is_boolean())
                })
            };
            let mut post_entries = Vec::new();
            for (key, post) in posts {
                let Some(post_record) = post.as_object() else {
                    return Err(invalid());
                };
                let connection_id = post_record
                    .get("connectionId")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let target_ok = post_record.get("target").is_some_and(valid_target);
                let message_ok = post_record
                    .get("messageId")
                    .is_some_and(|value| value.is_string() || value.is_null());
                let token_ok = post_record
                    .get("stopToken")
                    .is_some_and(|value| value.is_string() || value.is_null());
                let final_ok = post_record.get("final").is_none_or(valid_final);
                if !target_ok || !message_ok || !token_ok || !final_ok {
                    return Err(invalid());
                }
                if connection_ids.iter().any(|candidate| candidate == connection_id) {
                    post_entries.push(Value::Array(vec![Value::String(key.clone()), post.clone()]));
                }
            }
            let mut stop_entries = Vec::new();
            for (token, stop) in stops {
                let Some(stop_record) = stop.as_object() else {
                    return Err(invalid());
                };
                for key in ["linkId", "authorId", "connectionId"] {
                    if !stop_record.get(key).is_some_and(Value::is_string) {
                        return Err(invalid());
                    }
                }
                let connection_id = stop_record
                    .get("connectionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if connection_ids.iter().any(|candidate| candidate == connection_id) {
                    stop_entries.push(Value::Array(vec![Value::String(token.clone()), stop.clone()]));
                }
            }
            let mut result = Map::new();
            result.insert("posts".to_string(), Value::Array(post_entries));
            result.insert("stops".to_string(), Value::Array(stop_entries));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_messaging_helpers_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_messaging_helpers_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
