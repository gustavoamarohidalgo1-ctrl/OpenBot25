use serde_json::{json, Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

const RELAY_VERBATIM_BYTES: usize = 600;
const RELAY_SUMMARY_WORDS: usize = 150;
const LONG_ANSWER_MARK: &str = "[long answer]";
const HEARD_LINE_LIMIT: usize = 20;
const VOICE_NAME_LIMIT: usize = 80;
const REASON_LIMIT: usize = 1_000;
const START_REASON_LIMIT: usize = 160;
const QUEUED_NOTICE: &str = "Your request is in the queue. The agent is still working on an earlier request. You hear the answer when the agent finishes.";
const LONG_ANSWER_FALLBACK: &str = "The agent gave a long answer. It is in the chat.";
const SAME_TURN_REPLY: &str = "The agent answered this request together with the previous one.";
const REFUSED_LOG: &str = "OpenAI refused the live voice call.";
const CONNECTION_LOST_LOG: &str = "Live voice lost its connection to OpenAI.";

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn string_list(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
}

fn slice_utf16(text: &str, limit: usize) -> String {
    let mut units = 0usize;
    let mut result = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        if units + width > limit {
            break;
        }
        units += width;
        result.push(character);
    }
    result
}

fn unauthorized_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("\\bstatus 401\\b|\\b401 Unauthorized\\b").expect("valid pattern"))
}

fn call_not_found_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("\\bstatus 404\\b[\\s\\S]*(?:\\/realtime\\/calls\\b|\\brealtime websocket handshake\\b)").expect("valid pattern"))
}

fn forbidden_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("^(?=[\\s\\S]*\\brealtime\\b)[\\s\\S]*(?:\\bstatus 403\\b|\\b403 Forbidden\\b)").expect("valid pattern"))
}

fn connection_lost_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("^(?![\\s\\S]*\\bcontent_filter\\b)(?:[\\s\\S]*\\bstream disconnected before completion\\b|transport_closed$)").expect("valid pattern"))
}

fn relay_delegation_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::Regex::new("<realtime_delegation>\\s*(?:<source>[^<]*</source>\\s*)?<input>([^<]*)</input>").expect("valid pattern")
    })
}

fn code_fence_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("```[\\s\\S]*?(```|$)").expect("valid pattern"))
}

fn tilde_fence_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("~~~[\\s\\S]*?(~~~|$)").expect("valid pattern"))
}

fn html_tag_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("<[^>\\n]+>").expect("valid pattern"))
}

fn image_link_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("!\\[[^\\]]*\\]\\([^)]*\\)").expect("valid pattern"))
}

fn link_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("\\[([^\\]]+)\\]\\([^)]*\\)").expect("valid pattern"))
}

fn url_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("https?://\\S+").expect("valid pattern"))
}

fn pipe_line_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("^\\s*\\|").expect("valid pattern"))
}

fn line_prefix_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::Regex::new("^\\s*(?:>\\s*)*(?:(?:#{1,6}|[-*+•◦▪‣⁃]|[0-9]+[.)])\\s+(?:\\[[ xX]\\]\\s+)?)?").expect("valid pattern")
    })
}

fn inline_code_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("`([^`]*)`").expect("valid pattern"))
}

fn mention_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("(^|[\\s(])@(?=[\\p{L}\\p{N}])").expect("valid pattern"))
}

fn strong_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("(\\*\\*|__|~~)(.+?)\\1").expect("valid pattern"))
}

fn emphasis_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::Regex::new("(^|[^\\p{L}\\p{N}])[*_](\\S(?:.*?\\S)?)[*_](?=$|[^\\p{L}\\p{N}])").expect("valid pattern")
    })
}

fn whitespace_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("\\s+").expect("valid pattern"))
}

fn sentence_end_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("[.!?…。！？]$").expect("valid pattern"))
}

fn colon_end_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("[:;,]$").expect("valid pattern"))
}

fn content_character_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("[\\p{L}\\p{N}]").expect("valid pattern"))
}

fn narration_item_id_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new(":(?:narration:[0-9]+|assistant(?::[0-9]+)?|text:[0-9]+)$").expect("valid pattern"))
}

fn codex_item_id_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("^msg_[0-9a-f]+$").expect("valid pattern"))
}

fn voice_name_space_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new("[\"\\s]+").expect("valid pattern"))
}

fn plain_kind(message: &str, other_accounts: bool) -> &'static str {
    if unauthorized_re().is_match(message).unwrap_or(false) {
        return if other_accounts { "chooseAccount" } else { "signIn" };
    }
    if call_not_found_re().is_match(message).unwrap_or(false) {
        return "unavailable";
    }
    if forbidden_re().is_match(message).unwrap_or(false) {
        return "refused";
    }
    ""
}

fn request_words(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut result = String::new();
    let mut in_run = false;
    for character in lowered.chars() {
        if character.is_alphanumeric() {
            result.push(character);
            in_run = false;
        } else if !in_run {
            result.push(' ');
            in_run = true;
        }
    }
    result.trim_matches(' ').to_string()
}

fn relay_request(text: &str) -> String {
    let mut last = String::new();
    for captured in relay_delegation_re().captures_iter(text).flatten() {
        if let Some(found) = captured.get(1) {
            let unescaped = found
                .as_str()
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&");
            let trimmed = js_trim(&unescaped);
            if !trimmed.is_empty() {
                last = trimmed.to_string();
            }
        }
    }
    if last.is_empty() { text.to_string() } else { last }
}

fn speech_text_from_markdown(markdown: &str) -> String {
    let mut text = code_fence_re().replace_all(markdown, "\n").into_owned();
    text = tilde_fence_re().replace_all(&text, "\n").into_owned();
    text = html_tag_re().replace_all(&text, " ").into_owned();
    text = image_link_re().replace_all(&text, " ").into_owned();
    text = link_re().replace_all(&text, "${1}").into_owned();
    text = url_re().replace_all(&text, " ").into_owned();
    let mut sentences: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        if pipe_line_re().is_match(raw).unwrap_or(false) {
            continue;
        }
        let mut line = line_prefix_re().replace(raw, "").into_owned();
        line = inline_code_re().replace_all(&line, "${1}").into_owned();
        line = mention_re().replace_all(&line, "${1}").into_owned();
        line = strong_re().replace_all(&line, "${2}").into_owned();
        line = emphasis_re().replace_all(&line, "${1}${2}").into_owned();
        line = whitespace_re().replace_all(&line, " ").into_owned();
        let trimmed = js_trim(&line);
        if !content_character_re().is_match(trimmed).unwrap_or(false) {
            continue;
        }
        if sentence_end_re().is_match(trimmed).unwrap_or(false) || colon_end_re().is_match(trimmed).unwrap_or(false) {
            sentences.push(trimmed.to_string());
        } else {
            sentences.push(format!("{trimmed}."));
        }
    }
    sentences.join(" ")
}

fn summary_rules() -> String {
    format!("its most important facts in {RELAY_SUMMARY_WORDS} words or fewer, in the language of the answer. Use only facts from the answer, and never add or change one. Write plain sentences without links, lists, formatting or code. End with one sentence that says that the full answer is in the chat. ")
}

fn relay_instructions() -> String {
    format!("You relay requests. For every user request, call ask_agent exactly once with the user's complete request in the user's own words, as the transcript gives them. Do not shorten or summarize it, and add no question of your own. Never answer on your own. The tool result is the agent's answer, and a voice says your reply aloud. If the first line of the result is {LONG_ANSWER_MARK}, the answer is too long for the voice: reply with {}If the result has no such first line, your reply is the complete result, word for word and nothing else: do not shorten it, and do not change its form.", summary_rules())
}

fn summary_prompt(answer: &str) -> String {
    format!("A voice says your reply aloud. The answer below is too long for the voice: reply with {}Reply with the summary only.\n\nAnswer:\n{}", summary_rules(), answer)
}

fn tool_result_value(success: bool, text: &str) -> Value {
    let output = if success {
        if text.len() > RELAY_VERBATIM_BYTES {
            format!("{LONG_ANSWER_MARK}\n{text}")
        } else {
            let spoken = speech_text_from_markdown(text);
            if spoken.is_empty() { text.to_string() } else { spoken }
        }
    } else {
        text.to_string()
    };
    json!({ "contentItems": [{ "type": "inputText", "text": output }], "success": success })
}

fn is_narration_item_id(id: Option<&str>, provider: Option<&str>) -> bool {
    let Some(id) = id else {
        return false;
    };
    if narration_item_id_re().is_match(id).unwrap_or(false) {
        return true;
    }
    provider == Some("codex") && codex_item_id_re().is_match(id).unwrap_or(false)
}

fn narration_key(text: &str) -> String {
    let collapsed = whitespace_re().replace_all(text, " ");
    js_trim(&collapsed).to_string()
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

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn lv_op_notification(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let method = text_of("method");
    let code = if !flag("hasSession") || !flag("isRealtime") || !flag("threadMatches") {
        "ignore"
    } else {
        match method.as_str() {
            "thread/realtime/sdp" => "sdp",
            "thread/realtime/error" => "error",
            "thread/realtime/closed" => "closed",
            "thread/realtime/transcript/delta" | "thread/realtime/transcript/done" => {
                let role = text_of("role");
                if role == "user" || role == "assistant" {
                    "transcript"
                } else {
                    "ignore"
                }
            }
            _ => "ignore",
        }
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn lv_op_request(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("methodOk") || !flag("threadMatches") || !flag("namespaceMatches") || !flag("toolMatches") {
        "respondError"
    } else if !flag("textPresent") {
        "emptyText"
    } else {
        "proceed"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn live_request_action(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let params = request.get("params").unwrap_or(&Value::Null);
    let thread_matches = field_str(params, "threadId") == field_str(request, "threadId");
    let namespace = field_str(params, "namespace");
    let tool = field_str(params, "tool");
    let valid = method == "item/tool/call"
        && thread_matches
        && namespace == Some("openbot")
        && tool == Some("ask_agent");
    if !valid {
        return value_result(json!({
            "kind": "respondError",
            "error": { "code": -32601, "message": "Live voice answers only ask_agent." }
        }));
    }
    let asked = params
        .get("arguments")
        .and_then(|arguments| field_str(arguments, "request"))
        .map(js_trim)
        .filter(|text| !text.is_empty());
    match asked {
        None => value_result(json!({
            "kind": "emptyText",
            "result": tool_result_value(false, "The request is empty.")
        })),
        Some(asked) => value_result(json!({ "kind": "proceed", "request": relay_request(asked) })),
    }
}

fn live_notification_action(request: &Value) -> Result<Value, String> {
    let has_session = field_bool(request, "hasSession").unwrap_or(false);
    let method = field_str(request, "method").unwrap_or("");
    let params = request.get("params").unwrap_or(&Value::Null);
    let thread_matches = field_str(params, "threadId") == field_str(request, "threadId");
    if !has_session || !method.starts_with("thread/realtime/") || !thread_matches {
        return value_result(json!({ "kind": "ignore" }));
    }
    match method {
        "thread/realtime/sdp" => value_result(json!({
            "kind": "sdp",
            "sdp": field_str(params, "sdp").map(|sdp| Value::String(sdp.to_string())).unwrap_or(Value::Null)
        })),
        "thread/realtime/error" => value_result(json!({
            "kind": "error",
            "message": field_str(params, "message").map(|message| Value::String(message.to_string())).unwrap_or(Value::Null)
        })),
        "thread/realtime/closed" => value_result(json!({
            "kind": "closed",
            "reason": field_str(params, "reason").map(|reason| Value::String(reason.to_string())).unwrap_or(Value::Null)
        })),
        "thread/realtime/transcript/delta" | "thread/realtime/transcript/done" => {
            let Some(role) = field_str(params, "role").filter(|value| *value == "user" || *value == "assistant") else {
                return value_result(json!({ "kind": "ignore" }));
            };
            let final_message = method == "thread/realtime/transcript/done";
            let chosen_text = if final_message {
                field_str(params, "text")
            } else {
                field_str(params, "delta")
            };
            let emit = chosen_text.map(|text| !text.is_empty()).unwrap_or(false);
            let trimmed_nonempty = chosen_text.map(|text| !js_trim(text).is_empty()).unwrap_or(false);
            let user_line_given = field_bool(request, "userLineGiven").unwrap_or(false);
            let has_user_line = field_bool(request, "hasUserLine").unwrap_or(false);
            let user_spoke = field_bool(request, "userSpoke").unwrap_or(false);
            let heard_length = field_number(request, "heardLength").unwrap_or(0.0);
            let given = role == "user" && final_message && user_line_given;
            let new_user_spoke = user_spoke || (role == "user" && trimmed_nonempty);
            let line = if final_message {
                chosen_text.map(js_trim).filter(|text| !text.is_empty())
            } else {
                None
            };
            let heard_item = line.and_then(|text| {
                if !given && new_user_spoke {
                    Some(json!({ "role": role, "text": text }))
                } else {
                    None
                }
            });
            let shift_heard = heard_item.is_some() && heard_length >= HEARD_LINE_LIMIT as f64;
            let track = role == "user" && (final_message || chosen_text.map(|text| !text.is_empty()).unwrap_or(false));
            let user_line = if !track {
                json!({ "action": "none" })
            } else if !final_message {
                json!({
                    "action": "append",
                    "startNew": !has_user_line,
                    "text": chosen_text.unwrap_or("")
                })
            } else {
                json!({
                    "action": "finish",
                    "complete": has_user_line,
                    "incrementUserLines": !has_user_line && !user_line_given
                })
            };
            let text_value = chosen_text.map(|text| Value::String(text.to_string())).unwrap_or(Value::Null);
            value_result(json!({
                "kind": "transcript",
                "role": role,
                "final": final_message,
                "text": text_value,
                "emit": emit,
                "userSpoke": new_user_spoke,
                "heard": heard_item.unwrap_or(Value::Null),
                "shiftHeard": shift_heard,
                "userLine": user_line
            }))
        }
        _ => value_result(json!({ "kind": "ignore" })),
    }
}

fn prepare_send(request: &Value) -> Result<Value, String> {
    let active = field_bool(request, "active").unwrap_or(false);
    let pending_text = field_str(request, "pendingText");
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?;
    let user_lines = field_number(request, "userLines").ok_or_else(|| "invalidRequest".to_string())?;
    let partial_text = if active {
        let trimmed = js_trim(pending_text.unwrap_or(""));
        if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
    } else {
        None
    };
    let mut user_parts: Vec<String> = Vec::new();
    if let Some(heard) = request.get("heard").and_then(Value::as_array) {
        for item in heard {
            if field_str(item, "role") == Some("user") {
                user_parts.push(field_str(item, "text").unwrap_or("").to_string());
            }
        }
    }
    if let Some(ref partial) = partial_text {
        user_parts.push(partial.clone());
    }
    let said = user_parts.join("\n");
    let text_words = request_words(text);
    let repeated = if said.is_empty() {
        false
    } else if let Some(last) = request.get("lastAsk").and_then(Value::as_object) {
        let last_user_lines = last.get("userLines").and_then(Value::as_f64);
        let last_words = last.get("words").and_then(Value::as_array);
        last_user_lines.map(|value| user_lines > value).unwrap_or(false)
            && last_words
                .map(|words| words.iter().any(|word| word.as_str() == Some(text_words.as_str())))
                .unwrap_or(false)
    } else {
        false
    };
    let sent = if repeated { said.clone() } else { text.to_string() };
    let shown = if said.is_empty() { text.to_string() } else { said.clone() };
    let sent_words = request_words(&sent);
    let mut words = vec![text_words];
    if !words.contains(&sent_words) {
        words.push(sent_words);
    }
    let partial_value = partial_text
        .map(|partial| json!({ "role": "user", "text": partial }))
        .unwrap_or(Value::Null);
    value_result(json!({
        "taken": active,
        "partial": partial_value,
        "said": said,
        "sent": sent,
        "shown": shown,
        "words": words,
        "repeated": repeated,
        "queuedNotice": QUEUED_NOTICE
    }))
}

fn repeated_ask(request: &Value) -> Result<Value, String> {
    let last_user_lines = field_number(request, "lastUserLines").ok_or_else(|| "invalidRequest".to_string())?;
    let user_lines = field_number(request, "userLines").ok_or_else(|| "invalidRequest".to_string())?;
    let last_words = string_list(request, "lastWords");
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?;
    let words = request_words(text);
    let repeated = last_user_lines == user_lines && last_words.contains(&words);
    bool_result(repeated)
}

fn answer_settled(request: &Value) -> Result<Value, String> {
    let has_request_id = field_bool(request, "hasRequestId").ok_or_else(|| "invalidRequest".to_string())?;
    let reply = request.get("reply").ok_or_else(|| "invalidRequest".to_string())?;
    let success = field_bool(reply, "success").ok_or_else(|| "invalidRequest".to_string())?;
    let text = field_str(reply, "text").ok_or_else(|| "invalidRequest".to_string())?;
    let turn_id = field_str(reply, "turnId");
    let answered_turns = string_list(request, "answeredTurns");
    let repeat = turn_id
        .map(|turn_id| answered_turns.iter().any(|answered| answered == turn_id))
        .unwrap_or(false);
    let repeated_reply = repeat && has_request_id;
    let response_success = if repeated_reply { true } else { success };
    let response_text = if repeated_reply { SAME_TURN_REPLY } else { text };
    let say_speech = !has_request_id && !repeat;
    value_result(json!({
        "respond": has_request_id,
        "responseSuccess": response_success,
        "responseText": response_text,
        "saySpeech": say_speech
    }))
}

fn narration_message(request: &Value) -> Result<Value, String> {
    let turn_id = field_str(request, "turnId").ok_or_else(|| "invalidRequest".to_string())?;
    let message = request.get("message").ok_or_else(|| "invalidRequest".to_string())?;
    let eligible = field_str(message, "turnId") == Some(turn_id)
        && field_str(message, "author") == Some("assistant")
        && field_str(message, "itemType") == Some("commentary")
        && field_str(message, "status") == Some("completed")
        && !field_bool(request, "alreadyRead").unwrap_or(false)
        && is_narration_item_id(field_str(message, "id"), field_str(request, "provider"));
    if !eligible {
        return value_result(json!({ "eligible": false, "show": false, "key": Value::Null }));
    }
    let message_text = field_str(message, "text").unwrap_or("");
    let key = narration_key(message_text);
    let since = field_number(request, "since").ok_or_else(|| "invalidRequest".to_string())?;
    let time_skipped = field_number(request, "createdAtMs").map(|created| created < since).unwrap_or(false);
    let texts = string_list(request, "texts");
    let content_count = content_character_re().find_iter(&key).flatten().count();
    let show = !time_skipped && content_count >= 2 && !texts.contains(&key);
    let key_value = if show { Value::String(key) } else { Value::Null };
    value_result(json!({ "eligible": true, "show": show, "key": key_value }))
}

fn relay_setup() -> Value {
    json!({
        "thread": {
            "ephemeral": true,
            "persistSession": false,
            "sandbox": "read-only",
            "approvalPolicy": "never",
            "dynamicTools": [{
                "type": "namespace",
                "name": "openbot",
                "description": "OpenBot, which runs the agent.",
                "tools": [{
                    "type": "function",
                    "name": "ask_agent",
                    "description": "Pass the user's spoken request to the agent and return its answer.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "request": {
                                "type": "string",
                                "description": "The user's request, verbatim."
                            }
                        },
                        "required": ["request"],
                        "additionalProperties": false
                    }
                }]
            }],
            "baseInstructions": relay_instructions()
        },
        "codeMode": {
            "enabled": false,
            "direct_only_tool_namespaces": ["openbot"]
        }
    })
}

fn realtime_start_params(request: &Value) -> Result<Value, String> {
    let thread_id = field_str(request, "threadId").ok_or_else(|| "invalidRequest".to_string())?;
    let sdp = field_str(request, "sdp").ok_or_else(|| "invalidRequest".to_string())?;
    let personality = field_str(request, "personality").ok_or_else(|| "invalidRequest".to_string())?;
    let mut params = Map::new();
    params.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    params.insert("outputModality".to_string(), Value::String("audio".to_string()));
    params.insert(
        "transport".to_string(),
        json!({ "type": "webrtc", "sdp": sdp }),
    );
    params.insert("version".to_string(), Value::String("v3".to_string()));
    params.insert("includeStartupContext".to_string(), Value::Bool(false));
    params.insert(
        "initialItems".to_string(),
        json!([{ "role": "developer", "text": personality }]),
    );
    params.insert("delegationAckFiller".to_string(), Value::Bool(false));
    if let Some(voice) = field_str(request, "voice").filter(|voice| !voice.is_empty()) {
        params.insert("voice".to_string(), Value::String(voice.to_string()));
    }
    value_result(Value::Object(params))
}

fn speech_plan(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?;
    let verbatim = text.len() <= RELAY_VERBATIM_BYTES;
    let speech = if verbatim { speech_text_from_markdown(text) } else { String::new() };
    let prompt = if verbatim { String::new() } else { summary_prompt(text) };
    value_result(json!({ "verbatim": verbatim, "speech": speech, "prompt": prompt }))
}

fn reason_action(request: &Value) -> Result<Value, String> {
    let other_accounts = field_bool(request, "otherAccounts").ok_or_else(|| "invalidRequest".to_string())?;
    let message = field_str(request, "message").filter(|text| !text.is_empty());
    let result = match message {
        None => json!({
            "key": "error.voice.live.disconnected",
            "logMessage": Value::Null,
            "logKind": Value::Null,
            "failure": false
        }),
        Some(message) => match plain_kind(message, other_accounts) {
            "chooseAccount" => json!({
                "key": "error.voice.live.chooseAccount",
                "logMessage": Value::Null,
                "logKind": Value::Null,
                "failure": false
            }),
            "signIn" => json!({
                "key": "error.voice.live.signIn",
                "logMessage": Value::Null,
                "logKind": Value::Null,
                "failure": false
            }),
            "unavailable" => json!({
                "key": "error.voice.live.unavailable",
                "logMessage": REFUSED_LOG,
                "logKind": "refused",
                "failure": false
            }),
            "refused" => json!({
                "key": "error.voice.live.refused",
                "logMessage": REFUSED_LOG,
                "logKind": "refused",
                "failure": false
            }),
            _ if connection_lost_re().is_match(message).unwrap_or(false) => json!({
                "key": "error.voice.live.connectionLost",
                "logMessage": CONNECTION_LOST_LOG,
                "logKind": "connectionLost",
                "failure": false
            }),
            _ => json!({
                "key": "error.voice.live.failed",
                "logMessage": Value::Null,
                "logKind": Value::Null,
                "failure": true
            }),
        },
    };
    value_result(result)
}

fn plain_action(request: &Value) -> Result<Value, String> {
    let other_accounts = field_bool(request, "otherAccounts").ok_or_else(|| "invalidRequest".to_string())?;
    let message = field_str(request, "message").ok_or_else(|| "invalidRequest".to_string())?;
    let result = match plain_kind(message, other_accounts) {
        "chooseAccount" => json!({
            "key": "error.voice.live.chooseAccount",
            "logMessage": Value::Null
        }),
        "signIn" => json!({
            "key": "error.voice.live.signIn",
            "logMessage": Value::Null
        }),
        "unavailable" => json!({
            "key": "error.voice.live.unavailable",
            "logMessage": REFUSED_LOG
        }),
        "refused" => json!({
            "key": "error.voice.live.refused",
            "logMessage": REFUSED_LOG
        }),
        _ => json!({
            "key": Value::Null,
            "logMessage": Value::Null
        }),
    };
    value_result(result)
}

fn start_failure_text(request: &Value) -> Result<Value, String> {
    let full_reason = field_str(request, "fullReason").ok_or_else(|| "invalidRequest".to_string())?;
    let log_reason = slice_utf16(full_reason, REASON_LIMIT);
    let reason: String = full_reason.chars().take(START_REASON_LIMIT).collect();
    value_result(json!({ "logReason": log_reason, "reason": reason }))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "liveRequest" => lv_op_request(&request),
        "liveNotification" => lv_op_notification(&request),
        "liveRequestAction" => live_request_action(&request),
        "liveNotificationAction" => live_notification_action(&request),
        "prepareSend" => prepare_send(&request),
        "repeatedAsk" => repeated_ask(&request),
        "answerSettled" => answer_settled(&request),
        "narrationMessage" => narration_message(&request),
        "relaySetup" => value_result(relay_setup()),
        "realtimeStartParams" => realtime_start_params(&request),
        "relayRequest" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(relay_request(text))
        }
        "speechText" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(speech_text_from_markdown(text))
        }
        "speechPlan" => speech_plan(&request),
        "summaryPrompt" => {
            let answer = field_str(&request, "answer").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(summary_prompt(answer))
        }
        "summaryFallback" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(if text.is_empty() { LONG_ANSWER_FALLBACK.to_string() } else { text.to_string() })
        }
        "toolResult" => {
            let success = field_bool(&request, "success").ok_or_else(|| "invalidRequest".to_string())?;
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            value_result(tool_result_value(success, text))
        }
        "voiceNameNormalize" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let collapsed = voice_name_space_re().replace_all(name, " ");
            string_result(js_trim(&collapsed).to_string())
        }
        "voiceNameClip" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(js_trim(&slice_utf16(name, VOICE_NAME_LIMIT)).to_string())
        }
        "reasonAction" => reason_action(&request),
        "plainAction" => plain_action(&request),
        "startFailureText" => start_failure_text(&request),
        "connectionLost" => {
            let message = field_str(&request, "message").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(connection_lost_re().is_match(message).unwrap_or(false))
        }
        "reasonKind" => {
            let message = field_str(&request, "message").ok_or_else(|| "invalidRequest".to_string())?;
            let other_accounts = field_bool(&request, "otherAccounts").ok_or_else(|| "invalidRequest".to_string())?;
            let kind = plain_kind(message, other_accounts);
            let result = if !kind.is_empty() {
                kind
            } else if connection_lost_re().is_match(message).unwrap_or(false) {
                "connectionLost"
            } else {
                "failed"
            };
            string_result(result.to_string())
        }
        "plainKind" => {
            let message = field_str(&request, "message").ok_or_else(|| "invalidRequest".to_string())?;
            let other_accounts = field_bool(&request, "otherAccounts").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(plain_kind(message, other_accounts).to_string())
        }
        "speechVerbatim" => {
            let byte_len = field_number(&request, "byteLen").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = field_number(&request, "limit").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(byte_len <= limit)
        }
        "requestWords" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(request_words(text))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_live_voice_classify_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_live_voice_classify_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
