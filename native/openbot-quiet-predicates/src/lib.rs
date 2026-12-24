use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}


fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}



fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}


fn trim_js(text: &str) -> &str {
    text.trim_matches(|character| is_js_whitespace(character))
}


fn quiet_teammate(
    sender_kind: &str,
    sender_agent_id: &str,
    recipient_agent_id: &str,
    expects_reply: bool,
    has_reply_to: bool,
    follows_up: bool,
) -> bool {
    sender_kind == "agent"
        && sender_agent_id != recipient_agent_id
        && !expects_reply
        && (!has_reply_to || follows_up)
}


fn answered_request(
    sender_kind: &str,
    expects_reply: bool,
    has_reply_to: bool,
    reply_to_id: Option<&str>,
) -> String {
    if sender_kind == "agent" && !expects_reply && has_reply_to {
        reply_to_id.unwrap_or("").to_string()
    } else {
        String::new()
    }
}


fn may_become_no_update(text: &str) -> bool {
    let answer = trim_js(text);
    "[[no-update]]".starts_with(answer) || "[silent]".starts_with(&answer.to_lowercase())
}

fn is_stripped(character: char) -> bool {
    is_js_whitespace(character) || !character.is_alphanumeric()
}

fn filler_phrase(text: &str) -> String {
    let stripped = text.trim_matches(|character| is_stripped(character));
    let mut result = String::new();
    let mut in_run = false;
    for character in stripped.chars() {
        if is_js_whitespace(character) {
            if !in_run {
                result.push(' ');
                in_run = true;
            }
        } else {
            result.push(character);
            in_run = false;
        }
    }
    result.to_lowercase()
}

fn is_filler(text: &str) -> bool {
    let phrase = filler_phrase(text);
    matches!(
        phrase.as_str(),
        "empty" | "no output" | "no reply" | "no_reply" | "no response" | "no text"
    )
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

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn is_work_note(item_type: &str) -> bool {
    item_type == "commentary" || item_type == "plan" || item_type == "subagents"
}

fn flag(record: &serde_json::Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn drop_no_update_json(turn_id: &str, messages: &[Value]) -> String {
    let mut remove: Vec<Value> = Vec::new();
    for (index, message) in messages.iter().enumerate().rev() {
        let Some(record) = message.as_object() else {
            continue;
        };
        let own = record.get("author").and_then(Value::as_str) == Some("assistant")
            && record.get("turnId").and_then(Value::as_str) == Some(turn_id);
        if own && flag(record, "isTextAnswer") && flag(record, "isNoUpdate") {
            remove.push(Value::from(index as u64));
        }
    }
    let removed_any = !remove.is_empty();
    let removed_indexes: Vec<u64> = remove
        .iter()
        .filter_map(|entry| entry.as_u64())
        .collect();
    let remaining_has_content = messages.iter().enumerate().any(|(index, message)| {
        if removed_indexes.iter().any(|removed| *removed as usize == index) {
            return false;
        }
        let Some(record) = message.as_object() else {
            return false;
        };
        let own = record.get("author").and_then(Value::as_str) == Some("assistant")
            && record.get("turnId").and_then(Value::as_str) == Some(turn_id);
        own && !flag(record, "isWorkNote") && flag(record, "carriesContent")
    });
    serde_json::json!({
        "removeIndexes": remove,
        "result": removed_any && !remaining_has_content,
    })
    .to_string()
}

fn settle_quiet_json(turn_id: &str, messages: &[Value]) -> String {
    let mut answers: Vec<usize> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let Some(record) = message.as_object() else {
            continue;
        };
        let own = record.get("author").and_then(Value::as_str) == Some("assistant")
            && record.get("turnId").and_then(Value::as_str) == Some(turn_id);
        if own && !flag(record, "isWorkNote") {
            answers.push(index);
        }
    }
    let blocked = answers.iter().any(|index| {
        messages[*index]
            .as_object()
            .is_some_and(|record| !flag(record, "isTextAnswer"))
    });
    if blocked {
        return serde_json::json!({ "ok": false, "indexes": [] }).to_string();
    }
    let indexes: Vec<Value> = answers.iter().map(|index| Value::from(*index as u64)).collect();
    serde_json::json!({ "ok": true, "indexes": indexes }).to_string()
}

fn settle_routine_json(no_update_called: bool, turn_id: &str, quiet_item_type: &str, messages: &[Value]) -> String {
    let record_of = record_of_message;
    let own_turn: Vec<bool> = messages
        .iter()
        .map(|message| {
            record_of(message).is_some_and(|record| {
                record.get("author").and_then(Value::as_str) == Some("assistant")
                    && record.get("turnId").and_then(Value::as_str) == Some(turn_id)
            })
        })
        .collect();
    let markers: Vec<bool> = messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            own_turn[index]
                && record_of(message).is_some_and(|record| flag(record, "isTextAnswer"))
                && (no_update_called
                    || record_of(message).is_some_and(|record| flag(record, "isNoUpdateAnswer")))
        })
        .collect();
    let any_marker = markers.iter().any(|flag_value| *flag_value);
    if !any_marker && !no_update_called {
        return serde_json::json!({ "result": false, "messages": messages }).to_string();
    }
    let reported = messages.iter().enumerate().any(|(index, message)| {
        !markers[index]
            && own_turn[index]
            && record_of(message).is_some_and(|record| !flag(record, "isWorkNote") && flag(record, "carriesContent"))
    });
    let dropped: Vec<bool> = messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            if reported {
                markers[index]
            } else {
                record_of(message).is_some_and(|record| flag(record, "isOwnTurn") && !flag(record, "keptQuiet") && !flag(record, "narrationShown"))
            }
        })
        .collect();
    let mut out_messages: Vec<Value> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if dropped[index] {
            continue;
        }
        if !reported && own_turn[index] {
            let mut updated = message.clone();
            if let Some(record) = updated.as_object_mut() {
                record.insert("itemType".to_string(), Value::String(quiet_item_type.to_string()));
            }
            out_messages.push(updated);
        } else {
            out_messages.push(message.clone());
        }
    }
    serde_json::json!({ "result": !reported, "messages": out_messages }).to_string()
}

fn is_no_update_answer(text: &str) -> bool {
    let answer = trim_js(text);
    answer == "[[no-update]]" || answer.to_lowercase() == "[silent]"
}

fn text_is_text_answer(record: &Map<String, Value>) -> bool {
    let item_type = record.get("itemType").and_then(Value::as_str).unwrap_or("");
    let attachments_length = record.get("attachments").and_then(Value::as_array).map(|items| items.len()).unwrap_or(0);
    !is_work_note(item_type)
        && item_type != "question_prompt"
        && attachments_length == 0
        && record.get("imageGeneration").is_none_or(Value::is_null)
        && record.get("videoGeneration").is_none_or(Value::is_null)
}

fn text_carries_content(record: &Map<String, Value>) -> bool {
    let item_type = record.get("itemType").and_then(Value::as_str).unwrap_or("");
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let attachments_length = record.get("attachments").and_then(Value::as_array).map(|items| items.len()).unwrap_or(0);
    item_type == "question_prompt"
        || !text.trim().is_empty()
        || attachments_length > 0
        || record.get("imageGeneration").is_some_and(|value| !value.is_null())
        || record.get("videoGeneration").is_some_and(|value| !value.is_null())
}

fn text_kept_quiet(record: &Map<String, Value>) -> bool {
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    text_is_text_answer(record) && !trim_js(text).is_empty() && !is_no_update_answer(text)
}

fn is_narration_item_id(id: &str, provider: Option<&str>) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let narration = id.rfind(":narration:").is_some_and(|at| digits(&id[at + 11..]));
    let text_seg = id.rfind(":text:").is_some_and(|at| digits(&id[at + 6..]));
    let assistant_exact = id.ends_with(":assistant");
    let assistant_num = id.rfind(":assistant:").is_some_and(|at| digits(&id[at + 11..]));
    if narration || text_seg || assistant_exact || assistant_num {
        return true;
    }
    provider == Some("codex")
        && id.strip_prefix("msg_").is_some_and(|rest| {
            !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn narration_key(text: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for ch in text.chars() {
        if is_js_whitespace(ch) {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(ch);
            in_run = false;
        }
    }
    trim_js(&out).to_string()
}

fn settle_routine_all(request: &Value) -> Result<Value, String> {
    use std::collections::HashSet;
    let no_update_called = field_bool(request, "noUpdateCalled").ok_or_else(|| "invalidRequest".to_string())?;
    let turn_id = field_str(request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
    let quiet_item_type = field_str(request, "quietItemType").ok_or_else(|| "invalidRequest".to_string())?;
    let provider = field_opt_str(request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
    let messages = request.get("messages").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let records: Vec<Option<&Map<String, Value>>> = messages.iter().map(|message| message.as_object()).collect();
    let own_turn: Vec<bool> = records
        .iter()
        .map(|record| {
            record.is_some_and(|entry| {
                entry.get("author").and_then(Value::as_str) == Some("assistant")
                    && entry.get("turnId").and_then(Value::as_str) == Some(turn_id)
            })
        })
        .collect();
    let text_answers: Vec<bool> = records.iter().map(|record| record.is_some_and(text_is_text_answer)).collect();
    let no_updates: Vec<bool> = records
        .iter()
        .map(|record| {
            record.is_some_and(|entry| {
                entry.get("text").and_then(Value::as_str).is_some_and(is_no_update_answer)
            })
        })
        .collect();
    let markers: Vec<bool> = (0..messages.len())
        .map(|index| own_turn[index] && text_answers[index] && (no_update_called || no_updates[index]))
        .collect();
    let reported_pre = markers.iter().any(|marker| *marker)
        && records.iter().enumerate().any(|(index, record)| {
            !markers[index]
                && own_turn[index]
                && record.is_some_and(|entry| !is_work_note(entry.get("itemType").and_then(Value::as_str).unwrap_or("")) && text_carries_content(entry))
        });
    let mut shown: HashSet<String> = HashSet::new();
    let mut synthesized: Vec<Value> = Vec::with_capacity(messages.len());
    for (index, record) in records.iter().enumerate() {
        let Some(record) = record else {
            return Err("invalidRequest".to_string());
        };
        let text = record.get("text").and_then(Value::as_str).unwrap_or("");
        let kept_quiet = text_kept_quiet(record);
        let narration_shown = !reported_pre
            && record.get("author").and_then(Value::as_str) == Some("assistant")
            && record.get("turnId").and_then(Value::as_str) == Some(turn_id)
            && !kept_quiet
            && record.get("itemType").and_then(Value::as_str) == Some("commentary")
            && record
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| is_narration_item_id(id, provider.as_deref()))
            && !is_no_update_answer(text)
            && {
                let key = narration_key(text);
                let content = key.chars().filter(|ch| ch.is_alphanumeric()).count();
                content >= 2 && shown.insert(key)
            };
        let mut descriptor = Map::new();
        descriptor.insert("index".to_string(), Value::from(index as i64));
        descriptor.insert(
            "author".to_string(),
            Value::String(record.get("author").and_then(Value::as_str).unwrap_or("").to_string()),
        );
        descriptor.insert(
            "turnId".to_string(),
            record.get("turnId").cloned().unwrap_or(Value::Null),
        );
        descriptor.insert("isTextAnswer".to_string(), Value::Bool(text_answers[index]));
        descriptor.insert("isNoUpdateAnswer".to_string(), Value::Bool(no_updates[index]));
        descriptor.insert(
            "isWorkNote".to_string(),
            Value::Bool(is_work_note(record.get("itemType").and_then(Value::as_str).unwrap_or(""))),
        );
        descriptor.insert("carriesContent".to_string(), Value::Bool(text_carries_content(record)));
        descriptor.insert("isOwnTurn".to_string(), Value::Bool(own_turn[index]));
        descriptor.insert("keptQuiet".to_string(), Value::Bool(kept_quiet));
        descriptor.insert("narrationShown".to_string(), Value::Bool(narration_shown));
        synthesized.push(Value::Object(descriptor));
    }
    string_result(settle_routine_json(no_update_called, turn_id, quiet_item_type, &synthesized))
}

fn record_of_message<'a>(message: &'a Value) -> Option<&'a Map<String, Value>> {
    message.as_object()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "quietTeammate" => {
            let sender_kind = field_str(&request, "senderKind").ok_or_else(|| "invalidRequest".to_string())?;
            let sender_agent_id = field_str(&request, "senderAgentId").ok_or_else(|| "invalidRequest".to_string())?;
            let recipient_agent_id = field_str(&request, "recipientAgentId").ok_or_else(|| "invalidRequest".to_string())?;
            let expects_reply = field_bool(&request, "expectsReply").ok_or_else(|| "invalidRequest".to_string())?;
            let has_reply_to = field_bool(&request, "hasReplyTo").ok_or_else(|| "invalidRequest".to_string())?;
            let follows_up = field_bool(&request, "followsUp").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(quiet_teammate(sender_kind, sender_agent_id, recipient_agent_id, expects_reply, has_reply_to, follows_up))
        }
        "answeredRequest" => {
            let sender_kind = field_str(&request, "senderKind").ok_or_else(|| "invalidRequest".to_string())?;
            let expects_reply = field_bool(&request, "expectsReply").ok_or_else(|| "invalidRequest".to_string())?;
            let has_reply_to = field_bool(&request, "hasReplyTo").ok_or_else(|| "invalidRequest".to_string())?;
            let reply_to_id = field_opt_str(&request, "replyToId").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(answered_request(sender_kind, expects_reply, has_reply_to, reply_to_id))
        }
        "mayBecomeNoUpdate" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(may_become_no_update(text))
        }
        "isFiller" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_filler(text))
        }
        "isNoUpdateAnswer" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let answer = trim_js(&text);
            bool_result(answer == "[[no-update]]" || answer.to_lowercase() == "[silent]")
        }
        "isWorkNote" => {
            let item_type = field_str(&request, "itemType").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_work_note(item_type))
        }
        "isTextAnswer" => {
            let item_type = field_str(&request, "itemType").ok_or_else(|| "invalidRequest".to_string())?;
            let attachments_length = field_number(&request, "attachmentsLength").ok_or_else(|| "invalidRequest".to_string())?;
            let has_image = field_bool(&request, "hasImage").ok_or_else(|| "invalidRequest".to_string())?;
            let has_video = field_bool(&request, "hasVideo").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(
                !is_work_note(item_type)
                    && item_type != "question_prompt"
                    && attachments_length == 0.0
                    && !has_image
                    && !has_video,
            )
        }
        "carriesContent" => {
            let item_type = field_str(&request, "itemType").ok_or_else(|| "invalidRequest".to_string())?;
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let attachments_length = field_number(&request, "attachmentsLength").ok_or_else(|| "invalidRequest".to_string())?;
            let has_image = field_bool(&request, "hasImage").ok_or_else(|| "invalidRequest".to_string())?;
            let has_video = field_bool(&request, "hasVideo").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(
                item_type == "question_prompt"
                    || !text.trim().is_empty()
                    || attachments_length > 0.0
                    || has_image
                    || has_video,
            )
        }
        "isNoUpdateMarker" => {
            let author = field_str(&request, "author").ok_or_else(|| "invalidRequest".to_string())?;
            let is_text_answer = field_bool(&request, "isTextAnswer").ok_or_else(|| "invalidRequest".to_string())?;
            let status = field_str(&request, "status").ok_or_else(|| "invalidRequest".to_string())?;
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let may_become = field_bool(&request, "mayBecome").ok_or_else(|| "invalidRequest".to_string())?;
            let is_no_update = field_bool(&request, "isNoUpdate").ok_or_else(|| "invalidRequest".to_string())?;
            let trimmed = text.trim();
            let result = if author != "assistant" || !is_text_answer {
                false
            } else if status == "streaming" {
                !trimmed.is_empty() && may_become
            } else {
                is_no_update
            };
            bool_result(result)
        }
        "quietRunSteps" => {
            let steps = request.get("steps").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let no_update_steps = request
                .get("noUpdateSteps")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let excluded: Vec<String> = no_update_steps
                .iter()
                .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
                .collect();
            let has_step = steps.iter().any(|step| {
                let record = step.as_object();
                let kind_ok = record.is_some_and(|found| found.get("kind").and_then(Value::as_str) == Some("tool"));
                let text_ok = record.is_some_and(|found| {
                    found
                        .get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|text| !text.trim().is_empty())
                });
                let id = record.and_then(|found| found.get("id").and_then(Value::as_str));
                let not_excluded = id.is_none_or(|value| !excluded.iter().any(|known| known == value));
                kind_ok && text_ok && not_excluded
            });
            if !has_step {
                string_result(String::new())
            } else {
                let turn_id = field_str(&request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
                let item_id = field_str(&request, "itemId").ok_or_else(|| "invalidRequest".to_string())?;
                let started_at = field_str(&request, "startedAt").ok_or_else(|| "invalidRequest".to_string())?;
                string_result(
                    serde_json::json!({
                        "id": item_id,
                        "turnId": turn_id,
                        "author": "assistant",
                        "itemType": "commentary",
                        "text": "",
                        "createdAt": started_at,
                        "status": "completed",
                    })
                    .to_string(),
                )
            }
        }
        "dropNoUpdate" => {
            let turn_id = field_str(&request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
            let raw_messages = request.get("messages").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            string_result(drop_no_update_json(turn_id, raw_messages))
        }
        "settleQuiet" => {
            let turn_id = field_str(&request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
            let raw_messages = request.get("messages").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            string_result(settle_quiet_json(turn_id, raw_messages))
        }
        "quietNarration" => {
            let author = field_str(&request, "author").ok_or_else(|| "invalidRequest".to_string())?;
            let item_type = field_str(&request, "itemType").ok_or_else(|| "invalidRequest".to_string())?;
            let is_narration = field_bool(&request, "isNarration").ok_or_else(|| "invalidRequest".to_string())?;
            let is_no_update = field_bool(&request, "isNoUpdate").ok_or_else(|| "invalidRequest".to_string())?;
            let shows = field_bool(&request, "shows").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(author == "assistant" && item_type == "commentary" && is_narration && !is_no_update && shows)
        }
        "settleRoutine" => {
            let no_update_called = field_bool(&request, "noUpdateCalled").ok_or_else(|| "invalidRequest".to_string())?;
            let raw_messages = request.get("messages").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let turn_id = field_str(&request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
            let quiet_item_type = field_str(&request, "quietItemType").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(settle_routine_json(no_update_called, turn_id, quiet_item_type, raw_messages))
        }
        "settleRoutineAll" => settle_routine_all(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_quiet_predicates_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_quiet_predicates_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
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
