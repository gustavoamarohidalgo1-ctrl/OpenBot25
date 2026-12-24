use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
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

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

fn is_chat_message(
    author: &str,
    text: &str,
    item_type: Option<&str>,
    exclusions: &[&str],
    visual_prefix: &str,
) -> bool {
    if !matches!(author, "user" | "assistant" | "agent") || text.chars().all(is_js_space) {
        return false;
    }
    match item_type {
        None => true,
        Some(kind) => !exclusions.contains(&kind) && !kind.starts_with(visual_prefix),
    }
}

fn run_chat_transcript(request: &Value) -> Option<Value> {
    let agent_name = request.get("agentName")?.as_str()?;
    let budget = request.get("budget")?.as_u64()? as usize;
    let message_characters = request.get("messageCharacters")?.as_u64()? as usize;
    let visual_prefix = request.get("visualPrefix")?.as_str()?;
    let exclusions: Vec<&str> = request
        .get("exclusions")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    let messages = request.get("messages")?.as_array()?;

    let mut entries: Vec<Value> = Vec::new();
    let mut characters: usize = 0;

    for raw in messages.iter().rev() {
        let record = raw.as_object()?;
        let author = record.get("author")?.as_str()?;
        let text_raw = record.get("text")?.as_str()?;
        let item_type = record.get("itemType").and_then(Value::as_str);
        if !is_chat_message(author, text_raw, item_type, &exclusions, visual_prefix) {
            continue;
        }
        let text = cut_utf16(text_raw, message_characters);
        let len = utf16_len(text);
        if characters + len > budget {
            break;
        }
        characters += len;
        let from = if author == "user" {
            record
                .get("senderMemberName")
                .and_then(Value::as_str)
                .unwrap_or("User")
        } else if record.get("senderAgentId").and_then(Value::as_str).is_some() {
            "Another agent"
        } else {
            agent_name
        };
        let mut entry = Map::new();
        entry.insert("from".to_string(), Value::String(from.to_string()));
        entry.insert("text".to_string(), Value::String(text.to_string()));
        entries.push(Value::Object(entry));
    }
    entries.reverse();
    Some(json!({ "entries": entries }))
}

fn run_earlier_turns(request: &Value) -> Option<Value> {
    let message_characters = request.get("messageCharacters")?.as_u64()? as usize;
    let earlier_characters = request.get("earlierCharacters")?.as_u64()? as usize;
    let turns = request.get("turns")?.as_array()?;

    let mut kept: Vec<Value> = Vec::new();
    let mut characters: usize = 0;
    for raw in turns.iter().rev() {
        let record = raw.as_object()?;
        let question = cut_utf16(record.get("question")?.as_str()?, message_characters);
        let answer = cut_utf16(record.get("answer")?.as_str()?, message_characters);
        let len = utf16_len(question) + utf16_len(answer);
        if characters + len > earlier_characters {
            break;
        }
        characters += len;
        kept.push(json!({ "question": question, "answer": answer }));
    }
    kept.reverse();
    Some(json!({ "turns": kept }))
}

fn run_side_question_prompt(request: &Value) -> Option<Value> {
    let personality = request.get("personality")?.as_str()?;
    let profile_json = request.get("profileJson")?.as_str()?;
    let instructions: Vec<&str> = request
        .get("instructions")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let transcript_json = request.get("transcriptJson")?.as_str()?;
    let earlier_json = request.get("earlierJson")?.as_str()?;
    let question_json = request.get("questionJson")?.as_str()?;
    let has_earlier = request
        .get("earlier")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());

    let mut lines: Vec<&str> = vec![
        personality,
        "<agent_profile>",
        profile_json,
        "</agent_profile>",
    ];
    lines.extend(instructions);
    lines.push("<chat>");
    lines.push(transcript_json);
    lines.push("</chat>");
    if has_earlier {
        lines.push("<earlier_side_questions>");
        lines.push(earlier_json);
        lines.push("</earlier_side_questions>");
    }
    lines.push("<side_question>");
    lines.push(question_json);
    lines.push("</side_question>");
    Some(json!({ "value": lines.join("\n") }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "chatTranscript" => run_chat_transcript(request),
        "earlierTurns" => run_earlier_turns(request),
        "sideQuestionPrompt" => run_side_question_prompt(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_side_question_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_utf8_transcript_within_budget_and_excludes_visuals() {
        let res = handle(&json!({
            "op": "chatTranscript",
            "agentName": "Mina",
            "budget": 100,
            "messageCharacters": 10,
            "visualPrefix": "visual_",
            "exclusions": ["commentary"],
            "messages": [
                { "author": "user", "text": "Hola café mundo", "itemType": null, "senderMemberName": "Ana", "senderAgentId": null },
                { "author": "assistant", "text": "skip me", "itemType": "visual_card", "senderMemberName": null, "senderAgentId": null },
                { "author": "assistant", "text": "Respuesta", "itemType": null, "senderMemberName": null, "senderAgentId": null }
            ]
        }))
        .expect("chatTranscript");
        let entries = res["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["from"], "Ana");
        assert_eq!(entries[0]["text"], "Hola café ");
        assert_eq!(entries[1]["from"], "Mina");
    }

    #[test]
    fn renders_side_question_prompt_with_and_without_earlier() {
        let res = handle(&json!({
            "op": "sideQuestionPrompt",
            "personality": "Helper",
            "profileJson": "{}",
            "instructions": ["<instructions>", "keep", "</instructions>"],
            "transcriptJson": "[]",
            "earlier": [{ "question": "q", "answer": "a" }],
            "earlierJson": "[{\"question\":\"q\",\"answer\":\"a\"}]",
            "questionJson": "\"¿Qué cambió?\""
        }))
        .expect("sideQuestionPrompt");
        let prompt = res["value"].as_str().unwrap();
        assert!(prompt.contains("<earlier_side_questions>"));
        assert!(prompt.contains("¿Qué cambió?"));
    }
}
