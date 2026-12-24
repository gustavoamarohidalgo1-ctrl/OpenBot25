use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

fn required_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    match record.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(record: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn required_usize(request: &Value, field: &str) -> Result<usize, String> {
    let raw = match request.get(field) {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    usize::try_from(raw).map_err(|_| invalid())
}

fn string_array(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn cut_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

struct ChatMessage {
    author: String,
    text: String,
    item_type: Option<String>,
    sender_member_name: Option<String>,
    sender_agent_id: Option<String>,
}

fn is_chat_message(message: &ChatMessage, exclusions: &[String], visual_prefix: &str) -> bool {
    if !matches!(message.author.as_str(), "user" | "assistant" | "agent") {
        return false;
    }
    if message.text.chars().all(is_js_space) {
        return false;
    }
    match &message.item_type {
        None => true,
        Some(item_type) => {
            !exclusions.iter().any(|excluded| excluded == item_type)
                && !item_type.starts_with(visual_prefix)
        }
    }
}

fn chat_transcript(request: &Value) -> Result<Value, String> {
    let agent_name = required_string(
        request.as_object().ok_or_else(invalid)?,
        "agentName",
    )?;
    let budget = required_usize(request, "budget")?;
    let message_characters = required_usize(request, "messageCharacters")?;
    let visual_prefix = required_string(request.as_object().ok_or_else(invalid)?, "visualPrefix")?;
    let exclusions = string_array(request, "exclusions")?;
    let raw_messages = match request.get("messages") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut messages: Vec<ChatMessage> = Vec::with_capacity(raw_messages.len());
    for item in raw_messages {
        let Value::Object(record) = item else { return Err(invalid()) };
        messages.push(ChatMessage {
            author: required_string(record, "author")?,
            text: required_string(record, "text")?,
            item_type: optional_string(record, "itemType")?,
            sender_member_name: optional_string(record, "senderMemberName")?,
            sender_agent_id: optional_string(record, "senderAgentId")?,
        });
    }
    let mut entries: Vec<Value> = Vec::new();
    let mut characters: usize = 0;
    for message in messages.iter().rev() {
        if !is_chat_message(message, &exclusions, &visual_prefix) {
            continue;
        }
        let text = cut_utf16(&message.text, message_characters);
        let length = utf16_len(text);
        if characters + length > budget {
            break;
        }
        characters += length;
        let from = if message.author == "user" {
            message
                .sender_member_name
                .clone()
                .unwrap_or_else(|| "User".to_string())
        } else if message.sender_agent_id.is_some() {
            "Another agent".to_string()
        } else {
            agent_name.clone()
        };
        let mut entry = Map::new();
        entry.insert("from".to_string(), Value::String(from));
        entry.insert("text".to_string(), Value::String(text.to_string()));
        entries.push(Value::Object(entry));
    }
    entries.reverse();
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(entries));
    Ok(Value::Object(result))
}

fn earlier_turns(request: &Value) -> Result<Value, String> {
    let message_characters = required_usize(request, "messageCharacters")?;
    let earlier_characters = required_usize(request, "earlierCharacters")?;
    let raw_turns = match request.get("turns") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut turns: Vec<(String, String)> = Vec::with_capacity(raw_turns.len());
    for item in raw_turns {
        let Value::Object(record) = item else { return Err(invalid()) };
        turns.push((required_string(record, "question")?, required_string(record, "answer")?));
    }
    let mut kept: Vec<Value> = Vec::new();
    let mut characters: usize = 0;
    for (question_raw, answer_raw) in turns.iter().rev() {
        let question = cut_utf16(question_raw, message_characters);
        let answer = cut_utf16(answer_raw, message_characters);
        let length = utf16_len(question) + utf16_len(answer);
        if characters + length > earlier_characters {
            break;
        }
        characters += length;
        let mut turn = Map::new();
        turn.insert("question".to_string(), Value::String(question.to_string()));
        turn.insert("answer".to_string(), Value::String(answer.to_string()));
        kept.push(Value::Object(turn));
    }
    kept.reverse();
    let mut result = Map::new();
    result.insert("turns".to_string(), Value::Array(kept));
    Ok(Value::Object(result))
}

fn sq_op_chat_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let author = text_of("author");
    let author_ok = author == "user" || author == "assistant" || author == "agent";
    let item_type = record.get("itemType").and_then(Value::as_str).map(|text| text.to_string());
    let excluded: Vec<String> = vec![
        "commentary".to_string(),
        "question_prompt".to_string(),
        "agent_attachment".to_string(),
        text_of("welcomeType"),
        text_of("resumeType"),
        text_of("planType"),
        text_of("subagentsType"),
        text_of("quietType"),
    ];
    let type_ok = match &item_type {
        None => true,
        Some(kind) => {
            !excluded.iter().any(|known| kind == known)
                && !kind.starts_with(text_of("visualPrefix").as_str())
        }
    };
    let matched = author_ok && record.get("textNonempty") == Some(&Value::Bool(true)) && type_ok;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "chatMessage" => sq_op_chat_message(&request),
        "sideQuestionPrompt" => {
            let text_of = |record: &Map<String, Value>, key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let agent = request.get("agent").and_then(Value::as_object).cloned().unwrap_or_default();
            let personality = request.get("personality").and_then(Value::as_str).unwrap_or("").to_string();
            let profile_json = request.get("profileJson").and_then(Value::as_str).unwrap_or("").to_string();
            let instructions = request
                .get("instructions")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect::<Vec<String>>())
                .unwrap_or_default();
            let transcript_json = request.get("transcriptJson").and_then(Value::as_str).unwrap_or("").to_string();
            let earlier_json = request.get("earlierJson").and_then(Value::as_str).unwrap_or("").to_string();
            let question_json = request.get("questionJson").and_then(Value::as_str).unwrap_or("").to_string();
            let _ = text_of(&agent, "name");
            let mut lines: Vec<String> = vec![
                personality,
                "<agent_profile>".to_string(),
                profile_json,
                "</agent_profile>".to_string(),
            ];
            lines.extend(instructions);
            lines.push("<chat>".to_string());
            lines.push(transcript_json);
            lines.push("</chat>".to_string());
            let has_earlier = request.get("earlier").and_then(Value::as_array).is_some_and(|items| !items.is_empty());
            if has_earlier {
                lines.push("<earlier_side_questions>".to_string());
                lines.push(earlier_json);
                lines.push("</earlier_side_questions>".to_string());
            }
            lines.push("<side_question>".to_string());
            lines.push(question_json);
            lines.push("</side_question>".to_string());
            { let mut out = Map::new(); out.insert("value".to_string(), Value::String(lines.join("\n"))); Ok(Value::Object(out)) }
        }
        "earlierTurnLines" => {
            let answers = request
                .get("answers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let gaps = request.get("gaps").and_then(Value::as_array).cloned().unwrap_or_default();
            if answers.is_empty() && gaps.is_empty() {
                return { let mut out = Map::new(); out.insert("value".to_string(), Value::String("[]".to_string())); Ok(Value::Object(out)) };
            }
            let mut lines: Vec<String> = vec![
                String::new(),
                "OpenBot already continued this request automatically. The work of the earlier turns counts for the request.".to_string(),
            ];
            if !answers.is_empty() {
                lines.push("The agent's earlier answers to the user in this request, oldest first. The user already sees them:".to_string());
                lines.push("<earlier-answers>".to_string());
                let max_answers = request.get("maxAnswers").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
                let skip = answers.len().saturating_sub(max_answers);
                for (offset, answer) in answers.iter().skip(skip).enumerate() {
                    lines.push(format!("--- answer {} ---", offset + 1));
                    lines.push(answer.as_str().unwrap_or("").to_string());
                }
                lines.push("</earlier-answers>".to_string());
            }
            if !gaps.is_empty() {
                lines.push("What the earlier checks said was not done, oldest first:".to_string());
                lines.push("<earlier-checks>".to_string());
                for gap in &gaps {
                    lines.push(format!("- {}", gap.as_str().unwrap_or("")));
                }
                lines.push("</earlier-checks>".to_string());
            }
            let rendered = Value::Array(lines.into_iter().map(Value::String).collect());
            { let mut out = Map::new(); out.insert("value".to_string(), Value::String(rendered.to_string())); Ok(Value::Object(out)) }
        }
        "chatTranscript" => chat_transcript(&request),
        "earlierTurns" => earlier_turns(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_side_question_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_side_question_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
