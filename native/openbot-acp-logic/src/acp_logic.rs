use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn text_field<'a>(record: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    text_of(record, key).ok_or_else(invalid)
}

fn optional_text<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn string_array(record: &Map<String, Value>, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn js_is_space(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(js_is_space)
}

fn js_trim_start(text: &str) -> &str {
    text.trim_start_matches(js_is_space)
}

fn replace_runs(text: &str) -> String {
    let mut out = String::new();
    let mut last_separator = false;
    for ch in text.chars() {
        if ch == '-' || ch == '_' {
            if !last_separator {
                out.push(' ');
                last_separator = true;
            }
        } else {
            out.push(ch);
            last_separator = false;
        }
    }
    out
}

fn tool_call_key(session_id: &str, tool_call_id: &str) -> String {
    Value::Array(vec![
        Value::String(session_id.to_string()),
        Value::String(tool_call_id.to_string()),
    ])
    .to_string()
}

fn readable_tool_name(tool: &str, server: &str) -> String {
    let words = replace_runs(tool).trim().to_string();
    let server_words = replace_runs(server);
    let prefix = format!("{} ", server_words.trim());
    let shown = if words.to_lowercase().starts_with(&prefix.to_lowercase()) {
        words
            .chars()
            .skip(prefix.chars().count())
            .collect::<String>()
    } else {
        words.clone()
    };
    let trimmed = shown.trim();
    if trimmed.is_empty() {
        tool.to_string()
    } else {
        shown
    }
}

fn cut_approval_input(text: &str) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= 1000 {
        text.to_string()
    } else {
        let end = if (0xd800..=0xdbff).contains(&units[999]) {
            999
        } else {
            1000
        };
        format!("{}\u{2026}", String::from_utf16_lossy(&units[..end]))
    }
}

fn normalize_tool_call_paths(paths: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        let normalized = path.replace('\\', "/").to_lowercase();
        if !out.contains(&normalized) {
            out.push(normalized);
        }
    }
    out
}

fn failure_detail_from_data(data: Option<&Value>) -> Option<String> {
    match data {
        Some(Value::String(text)) => (!text.is_empty()).then(|| text.clone()),
        Some(Value::Object(record)) => {
            for key in ["details", "detail", "message", "error"] {
                if let Some(Value::String(text)) = record.get(key) {
                    return (!text.is_empty()).then(|| text.clone());
                }
            }
            None
        }
        _ => None,
    }
}

fn op_readable_tool_name(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::String(readable_tool_name(
        text_field(input, "tool")?,
        text_field(input, "server")?,
    )))
}

fn op_cut_approval_input(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::String(cut_approval_input(text_field(
        input, "text",
    )?)))
}

fn op_ends_quiet(input: &Map<String, Value>) -> Result<Value, String> {
    let first = input.get("first").and_then(Value::as_object);
    let is_input_text = first
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
        == Some("inputText");
    let text = if is_input_text {
        first
            .and_then(|record| record.get("text"))
            .and_then(Value::as_str)
    } else {
        None
    };
    let quiet = match text {
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(value) => {
                value
                    .as_object()
                    .and_then(|object| object.get("status"))
                    .and_then(Value::as_str)
                    == Some("quiet")
            }
            Err(_) => false,
        },
        None => false,
    };
    Ok(Value::Bool(quiet))
}

fn op_is_dynamic_tool_result(input: &Map<String, Value>) -> Result<Value, String> {
    let value = input.get("value");
    let valid = value.and_then(Value::as_object).is_some_and(|entry| {
        entry.get("success").and_then(Value::as_bool).is_some()
            && entry
                .get("contentItems")
                .and_then(Value::as_array)
                .is_some_and(|items| {
                    items.iter().all(|item| {
                        item.as_object().is_some_and(|record| {
                            let item_type =
                                record.get("type").and_then(Value::as_str).unwrap_or("");
                            (item_type == "inputText"
                                && record.get("text").and_then(Value::as_str).is_some())
                                || (item_type == "inputImage"
                                    && record.get("imageUrl").and_then(Value::as_str).is_some())
                        })
                    })
                })
    });
    Ok(Value::Bool(valid))
}

fn op_open_reply_message_id(input: &Map<String, Value>) -> Result<Value, String> {
    let hidden = optional_text(input, "hidden").unwrap_or("");
    let hidden_id = input.get("hiddenId").and_then(Value::as_str);
    let text = optional_text(input, "text").unwrap_or("");
    let text_id = input.get("textId").and_then(Value::as_str);
    let value = if !hidden.is_empty() {
        hidden_id
    } else if !text.is_empty() {
        text_id
    } else {
        None
    };
    Ok(match value.filter(|id| !id.is_empty()) {
        Some(id) => Value::String(id.to_string()),
        None => Value::Null,
    })
}

fn op_is_session_not_found(input: &Map<String, Value>) -> Result<Value, String> {
    let is_request_error = flag(input, "isRequestError");
    let flavored = match input.get("flavored") {
        Some(Value::Bool(flag)) => Some(*flag),
        _ => None,
    };
    let code = input.get("code").and_then(Value::as_f64);
    let data = input.get("data").and_then(Value::as_object);
    let field = |key: &str| {
        data.and_then(|record| record.get(key))
            .and_then(Value::as_str)
    };
    let session_id = text_field(input, "sessionId")?;
    let message = text_of(input, "message").unwrap_or("");
    let result = if !is_request_error {
        false
    } else if let Some(flag) = flavored {
        flag
    } else if code != Some(-32002.0) {
        false
    } else {
        field("sessionId") == Some(session_id)
            || field("uri") == Some(session_id)
            || message.contains(session_id)
    };
    Ok(Value::Bool(result))
}

fn op_failure_detail(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(match failure_detail_from_data(input.get("data")) {
        Some(detail) => Value::String(detail),
        None => Value::Null,
    })
}

fn data_http_status(candidates: &[Option<f64>], texts: &[Option<String>]) -> f64 {
    for (number, text) in candidates.iter().zip(texts.iter()) {
        if let Some(value) = number
            && value.fract() == 0.0
        {
            return *value;
        }
        if let Some(text) = text {
            let trimmed = text.trim();
            if !trimmed.is_empty()
                && trimmed.len() <= 3
                && trimmed.chars().all(|character| character.is_ascii_digit())
                && let Ok(value) = trimmed.parse::<f64>()
            {
                return value;
            }
        }
    }
    -1.0
}

fn op_data_http_status(input: &Map<String, Value>) -> Result<Value, String> {
    let data = input.get("data").and_then(Value::as_object);
    let keys = ["http_status", "httpStatus", "statusCode", "status"];
    let mut numbers = Vec::new();
    let mut texts = Vec::new();
    for key in keys {
        let value = data.and_then(|record| record.get(key));
        numbers.push(value.and_then(Value::as_f64));
        texts.push(value.and_then(Value::as_str).map(str::to_string));
    }
    let status = data_http_status(&numbers, &texts);
    Ok(if status >= 0.0 {
        Value::from(status)
    } else {
        Value::Null
    })
}

fn op_failure_text(input: &Map<String, Value>) -> Result<Value, String> {
    let is_request_error = flag(input, "isRequestError");
    let text = text_field(input, "text")?;
    let message = text_field(input, "message")?;
    let detail = failure_detail_from_data(input.get("data"));
    let result = if is_request_error {
        match detail {
            Some(detail) if !detail.is_empty() && !message.contains(&detail) => {
                format!("{text}: {detail}")
            }
            _ => text.to_string(),
        }
    } else {
        text.to_string()
    };
    Ok(Value::String(result))
}

fn op_mcp_target(input: &Map<String, Value>) -> Result<Value, String> {
    let server_names = string_array(input, "serverNames");
    let raw_input = input.get("rawInput");
    let record = raw_input.and_then(Value::as_object);
    let server_name = record
        .and_then(|entry| entry.get("ServerName"))
        .and_then(Value::as_str);
    let tool_name = record
        .and_then(|entry| entry.get("ToolName"))
        .and_then(Value::as_str);
    if let (Some(given_server), Some(tool)) = (server_name, tool_name) {
        let lowered = given_server.to_lowercase();
        let matched = server_names
            .iter()
            .find(|candidate| candidate.to_lowercase() == lowered)
            .cloned()
            .unwrap_or_else(|| given_server.to_string());
        let call_input = record
            .and_then(|entry| entry.get("Arguments"))
            .cloned()
            .unwrap_or(Value::Null);
        return Ok(json!({ "named": true, "server": matched, "tool": tool, "input": call_input }));
    }
    let title = js_trim(text_of(input, "title").unwrap_or(""));
    let Some(rest) = title.strip_prefix("Run mcp_") else {
        return Ok(Value::Null);
    };
    let named = rest.strip_suffix('?').unwrap_or(rest);
    if named.is_empty() {
        return Ok(Value::Null);
    }
    let lowered = named.to_lowercase();
    let mut candidates: Vec<&String> = server_names
        .iter()
        .filter(|candidate| {
            lowered.starts_with(&format!("{}_", candidate.to_lowercase()))
                && utf16_len(named) > utf16_len(candidate) + 1
        })
        .collect();
    candidates.sort_by_key(|item| std::cmp::Reverse(utf16_len(item)));
    match candidates.first() {
        Some(server) => {
            let skip = utf16_len(server) + 1;
            let units: Vec<u16> = named.encode_utf16().skip(skip).collect();
            let tool = String::from_utf16_lossy(&units);
            Ok(
                json!({ "named": false, "server": (*server).clone(), "tool": tool, "input": raw_input.cloned().unwrap_or(Value::Null) }),
            )
        }
        None => Ok(Value::Null),
    }
}

#[derive(Clone)]
struct LeadingState {
    message_id: Option<String>,
    state: String,
    held: String,
    moved: String,
    close: String,
    search_from: usize,
}

impl LeadingState {
    fn new() -> Self {
        Self {
            message_id: None,
            state: "lead".to_string(),
            held: String::new(),
            moved: String::new(),
            close: String::new(),
            search_from: 0,
        }
    }

    fn feed(&mut self, text: &str) -> (String, String) {
        if self.state == "answer" {
            return (String::new(), text.to_string());
        }
        self.held.push_str(text);
        if self.state == "lead" {
            let start = self.held.len() - js_trim_start(&self.held).len();
            let lead = &self.held[start..];
            if lead.is_empty() {
                return (String::new(), String::new());
            }
            let tags = [("<think>", "</think>"), ("<thinking>", "</thinking>")];
            let tag = tags.iter().find(|(open, _)| lead.starts_with(open));
            match tag {
                None => {
                    if tags.iter().any(|(open, _)| open.starts_with(lead)) {
                        return (String::new(), String::new());
                    }
                    self.state = "answer".to_string();
                    return (String::new(), std::mem::take(&mut self.held));
                }
                Some((open, close)) => {
                    let opened = start + open.len();
                    self.moved = self.held[..opened].to_string();
                    self.held = self.held[opened..].to_string();
                    self.close = (*close).to_string();
                    self.search_from = 0;
                    self.state = "inside".to_string();
                }
            }
        }
        let mut thought = String::new();
        if self.state == "inside" {
            let search_from = self.held.floor_char_boundary(self.search_from);
            match self.held[search_from..].find(&self.close) {
                None => {
                    let overlap = self.close.len().saturating_sub(1);
                    self.search_from = self
                        .held
                        .floor_char_boundary(self.held.len().saturating_sub(overlap));
                    return (String::new(), String::new());
                }
                Some(offset) => {
                    let end = search_from + offset;
                    let closed = end + self.close.len();
                    thought = js_trim(&self.held[..end]).to_string();
                    let chunk = self.held[..closed].to_string();
                    self.moved.push_str(&chunk);
                    self.held = self.held[closed..].to_string();
                    self.state = "after".to_string();
                }
            }
        }
        let start = self.held.len() - js_trim_start(&self.held).len();
        let answer = self.held[start..].to_string();
        let prefix = self.held[..start].to_string();
        self.moved.push_str(&prefix);
        self.held.clear();
        if !answer.is_empty() {
            self.state = "answer".to_string();
        }
        (thought, answer)
    }

    fn release(&mut self) -> String {
        let held = std::mem::take(&mut self.held);
        let released = if self.state == "inside" {
            let mut text = std::mem::take(&mut self.moved);
            text.push_str(&held);
            text
        } else {
            held
        };
        self.state = "answer".to_string();
        released
    }
}

fn map_string(map: &Map<String, Value>, key: &str) -> String {
    map.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn map_bool(map: &Map<String, Value>, key: &str) -> bool {
    map.get(key).and_then(Value::as_bool) == Some(true)
}

fn map_i64(map: &Map<String, Value>, key: &str) -> Option<i64> {
    map.get(key).and_then(Value::as_i64)
}

fn map_opt_string(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).map(str::to_string)
}

fn map_object(map: &Map<String, Value>, key: &str) -> Map<String, Value> {
    map.get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn map_array(map: &Map<String, Value>, key: &str) -> Vec<Value> {
    map.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn map_string_list(map: &Map<String, Value>, key: &str) -> Vec<String> {
    map_array(map, key)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn json_string(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

fn nullish_or(value: Option<&Value>, fallback: Value) -> Value {
    match value {
        None | Some(Value::Null) => fallback,
        Some(value) => value.clone(),
    }
}

fn observe_text_value(
    repeated_texts: &mut Map<String, Value>,
    kind: &str,
    text: &str,
    unprompted: bool,
) -> Option<String> {
    if unprompted {
        return None;
    }
    let previous = repeated_texts.get(kind);
    let previous_key = previous
        .and_then(Value::as_object)
        .and_then(|record| record.get("key"))
        .and_then(Value::as_str);
    let previous_count = previous
        .and_then(Value::as_object)
        .and_then(|record| record.get("count"))
        .and_then(Value::as_u64);
    let key = js_trim(text);
    let length = utf16_len(key) as u64;
    if length < 40 {
        return None;
    }
    let count = if previous_key == Some(key) {
        previous_count.unwrap_or(0).saturating_add(1)
    } else {
        1
    };
    if count > 0 {
        repeated_texts.insert(kind.to_string(), json!({ "key": key, "count": count }));
    }
    if count >= 8 {
        Some("error.agent.repeatedStepStopped".to_string())
    } else {
        None
    }
}

fn waits_or_polls(name: &str, command: &str) -> bool {
    let identifier = Regex::new(r"^[\w-]+$").expect("valid pattern");
    let waiting_tool =
        Regex::new(r"(?:^|[^a-z])(?:sleep|wait|waiting|poll|polling|status)(?:[^a-z]|$)")
            .expect("valid pattern");
    let waiting_command =
        Regex::new(r"(?:^|[^a-z])(?:sleep|wait|poll)(?:[^a-z]|$)").expect("valid pattern");
    (identifier.is_match(name) && waiting_tool.is_match(name)) || waiting_command.is_match(command)
}

fn stop_reason(keys: &[String], failed: &[bool]) -> Option<&'static str> {
    if keys.len() != failed.len() {
        return None;
    }
    for period in 1..=3usize {
        let repeats = |count: usize| -> bool {
            if keys.len() < count {
                return false;
            }
            let tail = &keys[keys.len() - count..];
            tail[period..] == tail[..count - period]
        };
        if repeats(period * 5)
            && failed[failed.len() - period * 5..]
                .iter()
                .all(|value| *value)
        {
            return Some("error.agent.toolLoopStopped");
        }
        if repeats(period * 8) {
            return Some("error.agent.repeatedStepStopped");
        }
    }
    None
}

fn observe_step_value(
    turn: &mut Map<String, Value>,
    id: &str,
    item: &Value,
    content: Option<&Value>,
    failed: bool,
) -> Option<String> {
    if map_bool(turn, "unprompted") {
        return None;
    }
    let item_record = item.as_object().cloned().unwrap_or_default();
    let name = item_record
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let arguments = nullish_or(item_record.get("arguments"), Value::Null);
    let error_value = nullish_or(item_record.get("error"), Value::Null);
    let result_value = nullish_or(item_record.get("result"), Value::Null);
    let content_value = nullish_or(content, Value::Null);
    let output_value = if !matches!(error_value, Value::Null) {
        error_value.clone()
    } else if !matches!(result_value, Value::Null) {
        result_value.clone()
    } else if !matches!(content_value, Value::Null) {
        content_value.clone()
    } else {
        Value::Null
    };
    let step = json!({
        "id": id,
        "failed": failed,
        "key": json_string(&json!([name, arguments])),
        "output": json_string(&output_value),
    });
    let command = item_record
        .get("arguments")
        .and_then(Value::as_object)
        .and_then(|record| record.get("command"))
        .cloned()
        .unwrap_or(Value::Null);
    let name_value = if item_record.get("name").is_some_and(Value::is_string) {
        item_record.get("name").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let steps = turn
        .get("recentSteps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_id = steps
        .iter()
        .any(|entry| entry.get("id").and_then(Value::as_str) == Some(id));
    let mut action = "append";
    let mut clear_text = false;
    let mut discard = 0usize;
    let mut stop: Option<Value> = None;
    if has_id {
        action = "skip";
    } else if !failed && waits_or_polls(name, command.as_str().unwrap_or("")) {
        action = "clear";
    } else {
        clear_text = !steps
            .iter()
            .any(|entry| entry.get("output") == step.get("output"));
        discard = (steps.len() + 1).saturating_sub(8 * 3);
        let mut keys = Vec::new();
        let mut failed_list = Vec::new();
        for entry in steps.iter().skip(discard).chain(std::iter::once(&step)) {
            let key = format!(
                "{}|{}",
                json_string(entry.get("key").unwrap_or(&Value::Null)),
                json_string(entry.get("output").unwrap_or(&Value::Null))
            );
            keys.push(key);
            let failed_flag = entry
                .get("failed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            failed_list.push(failed_flag);
        }
        if let Some(reason) = stop_reason(&keys, &failed_list) {
            stop = Some(Value::String(reason.to_string()));
        }
    }
    let _ = name_value;
    if action == "skip" {
        return None;
    }
    if action == "clear" {
        turn.insert("recentSteps".to_string(), Value::Array(Vec::new()));
        let mut repeated = map_object(turn, "repeatedTexts");
        repeated.clear();
        turn.insert("repeatedTexts".to_string(), Value::Object(repeated));
        return None;
    }
    let mut next_steps: Vec<Value> = steps.into_iter().skip(discard).collect();
    next_steps.push(step);
    turn.insert("recentSteps".to_string(), Value::Array(next_steps));
    if clear_text {
        let mut repeated = map_object(turn, "repeatedTexts");
        repeated.clear();
        turn.insert("repeatedTexts".to_string(), Value::Object(repeated));
    }
    stop.and_then(|value| value.as_str().map(str::to_string))
}

fn chunk_text_stage(
    env: &Map<String, Value>,
    raw_text: &str,
    turn_text: &str,
    answer_optional: bool,
) -> (String, Option<String>) {
    let text_empty = js_trim(turn_text).is_empty();
    let quota = env
        .get("quota")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let empty_reply = env_pattern_test(env, "emptyReplyChunk", raw_text);
    let action = if env_pattern_test(env, "noiseChunk", raw_text) {
        "ignore"
    } else if env_pattern_test(env, "signInLostChunk", raw_text) {
        "signInLost"
    } else if env_pattern_test(env, "planUsedUpChunk", raw_text) {
        "planUsedUp"
    } else if env_pattern_test(env, "connectionLostChunk", raw_text) {
        "connectionLost"
    } else if text_empty && empty_reply && answer_optional {
        "ignore"
    } else if text_empty && empty_reply {
        "emptyReply"
    } else if quota.is_some() {
        "quota"
    } else {
        "continue"
    };
    if action == "continue" {
        static HARNESS: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let pattern = HARNESS.get_or_init(|| {
            Regex::new(r"^\s*API Error: [^\n]*The response above may be incomplete\.\s*$")
                .expect("valid pattern")
        });
        let next = if pattern.is_match(raw_text) {
            "harnessError"
        } else if env_pattern_test(env, "resumesReport", raw_text) {
            "resumesThought"
        } else {
            "continue"
        };
        return (next.to_string(), quota);
    }
    (action.to_string(), quota)
}

static REGEX_CACHE: LazyLock<Mutex<HashMap<String, Regex>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn rust_pattern(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars();
    while let Some(next) = chars.next() {
        if next != '\\' {
            out.push(next);
            continue;
        }
        match chars.next() {
            Some('w') => out.push_str("[A-Za-z0-9_]"),
            Some('d') => out.push_str("[0-9]"),
            Some('b') => out.push_str(r"(?-u:\b)"),
            Some(escaped) => out.extend(['\\', escaped]),
            None => out.push('\\'),
        }
    }
    out
}

fn cached_regex(source: &str, flags: &str) -> Option<Regex> {
    let key = format!("{flags}\u{0}{source}");
    if let Ok(cache) = REGEX_CACHE.lock()
        && let Some(regex) = cache.get(&key)
    {
        return Some(regex.clone());
    }
    let mut prefix = String::new();
    if flags.contains('i') {
        prefix.push_str("(?i)");
    }
    if flags.contains('m') {
        prefix.push_str("(?m)");
    }
    if flags.contains('s') {
        prefix.push_str("(?s)");
    }
    let regex = Regex::new(&format!("{prefix}{}", rust_pattern(source))).ok()?;
    if let Ok(mut cache) = REGEX_CACHE.lock() {
        cache.insert(key, regex.clone());
    }
    Some(regex)
}

pub fn pattern_test(pattern: Option<&Value>, text: &str) -> bool {
    let Some(record) = pattern.and_then(Value::as_object) else {
        return false;
    };
    let source = record.get("source").and_then(Value::as_str).unwrap_or("");
    let flags = record.get("flags").and_then(Value::as_str).unwrap_or("");
    cached_regex(source, flags).is_some_and(|regex| regex.is_match(text))
}

fn env_pattern_test(env: &Map<String, Value>, key: &str, text: &str) -> bool {
    pattern_test(env.get(key), text)
}

fn tool_output_text_value(raw_output: Option<&Value>) -> String {
    match raw_output {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(record)) => record
            .get("output")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

fn chunk_apply_plan(
    env: &Map<String, Value>,
    effective_text: &str,
    original_text: &str,
    turn: &mut Map<String, Value>,
    message_id: Option<&str>,
) -> Map<String, Value> {
    let turn_text = map_string(turn, "text");
    let message_per_id = map_bool(env, "messagePerId");
    let resends_answer = map_bool(env, "resendsAnswer");
    let stream_answer = map_bool(env, "streamAnswer");
    let failure_cause_network = map_string(turn, "failureCause") == "network";
    let answer_paused = map_bool(turn, "answerPaused");
    let turn_text_message_id = map_opt_string(turn, "textMessageId");
    let sdk_failure_at_before = map_i64(turn, "sdkFailureAt");
    let text_tool_call_at_before = map_i64(turn, "textToolCallAt");
    let message_id_owned = message_id.map(str::to_string);
    let mut text = effective_text.to_string();
    let chunk = effective_text.to_string();
    let mut out = Map::new();
    out.insert(
        "clearNetworkFailure".to_string(),
        Value::Bool(failure_cause_network && !js_trim(original_text).is_empty()),
    );
    out.insert(
        "completeThought".to_string(),
        Value::Bool(!original_text.is_empty()),
    );
    let mut hold_reply = false;
    let mut text_message_start: Option<i64> = None;
    let turn_text_message_id_matches = message_id.is_some()
        && turn_text_message_id.is_some()
        && message_id == turn_text_message_id.as_deref()
        && !turn_text.is_empty();
    if message_per_id
        && !text.is_empty()
        && message_id.is_some()
        && turn_text_message_id.is_some()
        && message_id != turn_text_message_id.as_deref()
        && !turn_text.is_empty()
    {
        let steered_reply_id = map_opt_string(turn, "steeredReplyId");
        let answers_steer = steered_reply_id.is_some()
            && steered_reply_id == turn_text_message_id
            && sdk_failure_at_before.is_none()
            && text_tool_call_at_before.is_none();
        if answers_steer {
            hold_reply = true;
        } else {
            let separator = if turn_text.ends_with("\n\n") {
                ""
            } else if turn_text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            text_message_start = Some(
                turn_text.len() as i64 + separator.len() as i64 + text.len() as i64
                    - chunk.len() as i64,
            );
            text = format!("{separator}{text}");
        }
    }
    out.insert("holdReply".to_string(), Value::Bool(hold_reply));
    out.insert(
        "setTextMessageStart".to_string(),
        Value::Bool(!hold_reply && text_message_start.is_some()),
    );
    out.insert(
        "textMessageStart".to_string(),
        text_message_start.map_or(Value::Null, Value::from),
    );
    let mut set_message_chunks = false;
    let mut message_chunks = 0i64;
    let mut last_chunk_at: Option<i64> = None;
    if resends_answer && !text.is_empty() {
        let chunks = map_i64(turn, "messageChunks").unwrap_or(0);
        let next_chunks = if turn_text_message_id_matches {
            chunks + 1
        } else {
            1
        };
        set_message_chunks = true;
        message_chunks = next_chunks;
        if next_chunks > 2 {
            last_chunk_at = Some(turn_text.len() as i64);
        }
    }
    out.insert(
        "setMessageChunks".to_string(),
        Value::Bool(set_message_chunks),
    );
    out.insert("messageChunks".to_string(), Value::from(message_chunks));
    out.insert(
        "lastChunkAt".to_string(),
        last_chunk_at.map_or(Value::Null, Value::from),
    );
    let set_text_message_id = message_id_owned
        .as_ref()
        .is_some_and(|_| !text.is_empty() || turn_text_message_id.is_none());
    out.insert(
        "setTextMessageId".to_string(),
        Value::Bool(set_text_message_id),
    );
    out.insert(
        "textMessageId".to_string(),
        message_id_owned.clone().map_or(Value::Null, Value::String),
    );
    let sdk_failure_at_set = sdk_failure_at_before.is_none() && map_bool(env, "sdkFailureHit");
    let sdk_failure_at_after = if sdk_failure_at_set {
        Some(turn_text.len() as i64)
    } else {
        sdk_failure_at_before
    };
    out.insert(
        "sdkFailureAtSet".to_string(),
        Value::Bool(sdk_failure_at_set),
    );
    out.insert(
        "sdkFailureAt".to_string(),
        Value::from(if hold_reply {
            0
        } else {
            turn_text.len() as i64
        }),
    );
    let starts: Vec<String> = env
        .get("textToolCallStarts")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let text_tool_call_active =
        map_bool(env, "textToolCallActive") && sdk_failure_at_after.is_none();
    let mut text_tool_call_at = text_tool_call_at_before;
    let mut released = String::new();
    let mut has_text_tool_call_at = false;
    if text_tool_call_active {
        if text_tool_call_at.is_none()
            && starts
                .iter()
                .any(|start| text.trim_start().starts_with(start.as_str()))
        {
            text_tool_call_at = Some(turn_text.len() as i64);
            has_text_tool_call_at = true;
        } else if text_tool_call_at == Some(0)
            || (text_tool_call_at.is_none() && turn_text.is_empty())
        {
            let message = format!("{turn_text}{text}").trim_start().to_string();
            if starts.iter().any(|start| {
                message.starts_with(start.as_str()) || start.starts_with(message.as_str())
            }) {
                text_tool_call_at = Some(0);
                has_text_tool_call_at = true;
            } else if text_tool_call_at == Some(0) {
                text_tool_call_at = None;
                has_text_tool_call_at = true;
                released = turn_text.clone();
            }
        }
    }
    out.insert(
        "setTextToolCallAt".to_string(),
        Value::Bool(has_text_tool_call_at),
    );
    out.insert(
        "textToolCallAt".to_string(),
        text_tool_call_at.map_or(Value::Null, Value::from),
    );
    let held = sdk_failure_at_after.is_some() || text_tool_call_at.is_some();
    let mut clear_paused = false;
    let mut paused_separator = false;
    if answer_paused && !text.is_empty() {
        clear_paused = true;
        let turn_ends_space = turn_text.chars().last().is_some_and(char::is_whitespace);
        let text_starts_space = text.chars().next().is_some_and(char::is_whitespace);
        if !turn_ends_space && !text_starts_space {
            text = format!("\n{text}");
            paused_separator = true;
        }
    }
    out.insert("clearPaused".to_string(), Value::Bool(clear_paused));
    out.insert("pausedSeparator".to_string(), Value::Bool(paused_separator));
    let received_output = (!chunk.trim().is_empty() || !released.trim().is_empty()) && !held;
    out.insert("receivedOutput".to_string(), Value::Bool(received_output));
    let attempt_text = !text.trim().is_empty() && !held;
    out.insert("attemptText".to_string(), Value::Bool(attempt_text));
    let stream = stream_answer && !text.is_empty() && !held;
    out.insert(
        "emitStarted".to_string(),
        Value::Bool(stream && (hold_reply || turn_text.is_empty() || !released.is_empty())),
    );
    out.insert("emitDelta".to_string(), Value::Bool(stream));
    out.insert(
        "deltaText".to_string(),
        Value::String(format!("{released}{text}")),
    );
    let base = if hold_reply { String::new() } else { turn_text };
    out.insert(
        "newText".to_string(),
        Value::String(format!("{base}{text}")),
    );
    out
}

fn tool_plan_steps(raw_output: &Value) -> Option<Vec<Value>> {
    let todos = raw_output
        .as_object()?
        .get("metadata")?
        .as_object()?
        .get("todos")?
        .as_array()?;
    let kept: Vec<Value> = todos
        .iter()
        .filter(|todo| {
            !(matches!(todo, Value::Object(record) if record.get("status") == Some(&Value::String("cancelled".to_string()))))
        })
        .cloned()
        .collect();
    let mut steps = Vec::new();
    for entry in kept {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let Some(content) = record.get("content").and_then(Value::as_str) else {
            continue;
        };
        let status = match record.get("status").and_then(Value::as_str) {
            Some("completed") => "completed",
            Some("inProgress") | Some("in_progress") => "inProgress",
            _ => "pending",
        };
        steps.push(json!({ "step": content, "status": status }));
    }
    Some(steps)
}

fn acp_tool_item(
    update: &Map<String, Value>,
    name: &str,
    tool_kind: &str,
    swept: bool,
    previous: Option<&Map<String, Value>>,
) -> (Value, String, Option<String>) {
    let tool_call_id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let update_status = update.get("status").and_then(Value::as_str);
    let previous_status = previous
        .and_then(|record| record.get("status"))
        .and_then(Value::as_str);
    let reported: Option<String> = if swept {
        Some("completed".to_string())
    } else {
        update_status.map(str::to_string)
    };
    let status = reported
        .clone()
        .or_else(|| previous_status.map(str::to_string));
    let mut item = previous.cloned().unwrap_or_default();
    item.insert("id".to_string(), Value::String(tool_call_id));
    item.insert("type".to_string(), Value::String("toolCall".to_string()));
    item.insert("name".to_string(), Value::String(name.to_string()));
    item.insert("toolKind".to_string(), Value::String(tool_kind.to_string()));
    if let Some(status_text) = &status {
        item.insert("status".to_string(), Value::String(status_text.clone()));
    }
    let arguments = if update.get("rawInput").is_some() {
        update.get("rawInput").cloned().unwrap_or(Value::Null)
    } else {
        previous
            .and_then(|record| record.get("arguments"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    item.insert("arguments".to_string(), arguments);
    let result = if update.get("rawOutput").is_some() && !swept {
        update.get("rawOutput").cloned().unwrap_or(Value::Null)
    } else {
        previous
            .and_then(|record| record.get("result"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    item.insert("result".to_string(), result);
    if reported.as_deref() == Some("failed")
        && let Some(content) = update.get("content")
        && !content.is_null()
    {
        item.insert("error".to_string(), content.clone());
    }
    (Value::Object(item), reported.unwrap_or_default(), status)
}

fn approved_sweep_mutate(
    env: &Map<String, Value>,
    update: &Map<String, Value>,
    turn: &mut Map<String, Value>,
    tool_kind: &str,
) -> bool {
    if !env.get("approvedEditSweep").is_some_and(Value::is_object) {
        return false;
    }
    let id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let session_update = update
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("");
    let status = update.get("status").and_then(Value::as_str);
    let mut edits = map_array(turn, "approvedEdits");
    let mut runs = map_object(turn, "approvedEditRuns");
    let mut ran = map_array(turn, "approvedEditsRan");
    let runs_has = runs.contains_key(id);
    let run_entry = runs.get(id).and_then(Value::as_str).map(str::to_string);
    let edits_ran_has = ran.iter().any(|entry| entry.as_str() == Some(id));
    let claim_condition = session_update == "tool_call"
        && tool_kind == "edit"
        && status != Some("pending")
        && !runs_has
        && !edits
            .iter()
            .any(|edit| edit.get("id").and_then(Value::as_str) == Some(id));
    let mut splice_index: Option<usize> = None;
    let mut claimed_approved: Option<String> = None;
    if claim_condition {
        let mut paths: Vec<String> = Vec::new();
        if let Some(locations) = update.get("locations").and_then(Value::as_array) {
            for location in locations {
                if let Some(path) = location.get("path").and_then(Value::as_str) {
                    paths.push(path.to_string());
                }
            }
        }
        if let Some(raw_input) = update.get("rawInput").and_then(Value::as_object) {
            for key in ["TargetFile", "file_path", "path"] {
                if let Some(value) = raw_input.get(key).and_then(Value::as_str) {
                    paths.push(value.to_string());
                }
            }
        }
        let paths = normalize_tool_call_paths(paths);
        let mut found: Option<usize> = None;
        for (index, edit) in edits.iter().enumerate() {
            let edit_paths: Vec<String> = edit
                .get("paths")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if edit_paths.iter().any(|path| paths.contains(path)) {
                found = Some(index);
                break;
            }
        }
        if found.is_none() && edits.len() == 1 {
            let only_paths: Vec<String> = edits[0]
                .get("paths")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if paths.is_empty() || only_paths.is_empty() {
                found = Some(0);
            }
        }
        if let Some(index) = found {
            splice_index = Some(index);
            let removed = edits.remove(index);
            claimed_approved = removed
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
    }
    let run_approved = claimed_approved.clone().or(run_entry);
    let set_run = claim_condition && claimed_approved.is_some();
    let status_completed = status == Some("completed");
    let add_ran = status_completed && run_approved.is_some();
    let filter_edits = status_completed;
    let ran_has_after = edits_ran_has || (status_completed && run_approved.is_some());
    let sweep_test = pattern_test(
        env.get("approvedEditSweep"),
        &tool_output_text_value(update.get("rawOutput")),
    );
    let result = status == Some("failed") && ran_has_after && sweep_test;
    let _ = splice_index;
    if set_run || add_ran || filter_edits {
        if set_run {
            if let Some(value) = claimed_approved.filter(|value| !value.is_empty()) {
                runs.insert(id.to_string(), Value::String(value));
            }
        }
        if add_ran {
            if let Some(value) = run_approved.clone().filter(|value| !value.is_empty()) {
                if !ran
                    .iter()
                    .any(|entry| entry.as_str() == Some(value.as_str()))
                {
                    ran.push(Value::String(value));
                }
            }
        }
        if filter_edits {
            edits.retain(|edit| edit.get("id").and_then(Value::as_str) != Some(id));
        }
        turn.insert("approvedEdits".to_string(), Value::Array(edits));
        turn.insert("approvedEditRuns".to_string(), Value::Object(runs));
        turn.insert("approvedEditsRan".to_string(), Value::Array(ran));
    }
    result
}

fn live_update(
    thread: &mut Map<String, Value>,
    update: &Map<String, Value>,
    env: &Map<String, Value>,
    retry: bool,
    pending: bool,
    failure: bool,
) -> String {
    let kind = update
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("");
    let text = if kind == "agent_message_chunk" || kind == "agent_thought_chunk" {
        update
            .get("content")
            .and_then(Value::as_object)
            .filter(|record| record.get("type").and_then(Value::as_str) == Some("text"))
            .and_then(|record| record.get("text"))
            .and_then(Value::as_str)
    } else {
        None
    };
    let state = map_bool(env, "state");
    let answer = kind == "agent_message_chunk" && text.is_some();
    let action = if answer && retry {
        "notice"
    } else if pending && !state {
        if answer && failure {
            "failure"
        } else {
            "recovered"
        }
    } else {
        "none"
    };
    if action == "notice" {
        return action.to_string();
    }
    let tail_present = env.get("tail").is_some_and(Value::is_object);
    if !tail_present {
        return action.to_string();
    }
    let row_id = if kind == "tool_call" || kind == "tool_call_update" {
        let tool = update
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let key = env.get("toolKey").and_then(Value::as_str).unwrap_or("");
        let chosen = if !key.is_empty() { key } else { tool };
        if chosen.is_empty() {
            None
        } else {
            Some(chosen.to_string())
        }
    } else if (kind == "agent_message_chunk" || kind == "agent_thought_chunk")
        && text.is_some_and(|value| !value.is_empty())
    {
        update
            .get("messageId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    } else {
        None
    };
    if let Some(id) = row_id {
        let shown = map_string(thread, "shownIds");
        let _ = shown;
        let mut ids = map_string_list(thread, "shownIds");
        if !ids.contains(&id) {
            thread.insert("shownTail".to_string(), json!({"text":"","thought":""}));
        }
        if !ids.contains(&id) {
            ids.push(id.clone());
        }
        thread.insert(
            "shownIds".to_string(),
            Value::Array(ids.into_iter().map(Value::String).collect()),
        );
        thread.insert("shownId".to_string(), Value::String(id));
    } else if (kind == "agent_message_chunk" || kind == "agent_thought_chunk")
        && let Some(chunk) = text
    {
        let mut tail = map_object(env, "tail");
        let field = if answer { "text" } else { "thought" };
        let mut shown = tail
            .get(field)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        shown.push_str(chunk);
        tail.insert(field.to_string(), Value::String(shown));
        thread.insert("shownTail".to_string(), Value::Object(tail));
    }
    action.to_string()
}

fn emit_step(steps: &mut Vec<Value>, method: &str, params: Value) {
    steps.push(json!({"op":"emit","method":method,"params":params}));
}

fn set_field(turn: &mut Map<String, Value>, key: &str, value: Value) {
    turn.insert(key.to_string(), value);
}

fn push_answer_step(steps: &mut Vec<Value>) {
    steps.push(json!({"op":"markAnswered"}));
}

fn settle_step(steps: &mut Vec<Value>, phase: &str) {
    steps.push(json!({"op":"settleHeldReplies","phase":phase}));
}

fn message_append_step(steps: &mut Vec<Value>, item: Value, media: Option<&Value>) {
    let mut step = Map::new();
    step.insert(
        "op".to_string(),
        Value::String("messagesAppend".to_string()),
    );
    step.insert("item".to_string(), item);
    if let Some(media) = media {
        step.insert("media".to_string(), media.clone());
    }
    steps.push(Value::Object(step));
}

struct UpdateCtx<'a> {
    turn: &'a mut Map<String, Value>,
    thread: &'a mut Map<String, Value>,
    leading: &'a mut LeadingState,
    env: &'a Map<String, Value>,
    steps: &'a mut Vec<Value>,
    message_count: &'a mut i64,
    message_ids: &'a mut Vec<String>,
}

impl<'a> UpdateCtx<'a> {
    fn thread_id(&self) -> String {
        map_string(self.thread, "id")
    }

    fn turn_id(&self) -> String {
        map_string(self.turn, "id")
    }

    fn stop_repeating(&mut self, reason: Option<String>) {
        if let Some(reason) = reason {
            if map_bool(self.turn, "stopped") || map_bool(self.turn, "stoppedByOpenBot") {
                return;
            }
            set_field(
                self.turn,
                "failureCause",
                Value::String("turn_limit".to_string()),
            );
            set_field(self.turn, "stoppedByOpenBot", Value::Bool(true));
            self.steps
                .push(json!({"op":"stopRepeating","reason":reason}));
        }
    }

    fn append_thought(&mut self, text: &str) {
        let thread_id = self.thread_id();
        let turn_id = self.turn_id();
        let resumes_flavor = map_bool(self.env, "resumesAfterThought");
        let resumes = resumes_flavor
            && !js_trim(&map_string(self.turn, "text")).is_empty()
            && map_i64(self.turn, "sdkFailureAt").is_none()
            && map_i64(self.turn, "textToolCallAt").is_none();
        let thoughts_inside = map_bool(self.env, "thoughtsInsideAnswer");
        let thought_started = map_bool(self.turn, "thoughtStarted");
        if resumes {
            set_field(self.turn, "answerPaused", Value::Bool(true));
        } else if !thoughts_inside {
            self.complete_message("commentary", false);
        }
        if !thought_started {
            set_field(self.turn, "thoughtStarted", Value::Bool(true));
            emit_step(
                self.steps,
                "item/started",
                json!({
                    "threadId": thread_id,
                    "turnId": turn_id,
                    "item": {"id": map_string(self.turn, "thoughtItemId"), "type": "agentMessage", "phase": "commentary"},
                }),
            );
        }
        let thought = format!("{}{}", map_string(self.turn, "thought"), text);
        set_field(self.turn, "thought", Value::String(thought));
        emit_step(
            self.steps,
            "item/agentMessage/delta",
            json!({
                "threadId": thread_id,
                "turnId": turn_id,
                "itemId": map_string(self.turn, "thoughtItemId"),
                "delta": text,
            }),
        );
    }

    fn complete_thought(&mut self) {
        let thread_id = self.thread_id();
        let turn_id = self.turn_id();
        if !map_bool(self.turn, "thoughtStarted") {
            return;
        }
        let item = json!({
            "id": map_string(self.turn, "thoughtItemId"),
            "type": "agentMessage",
            "phase": "commentary",
            "text": map_string(self.turn, "thought"),
        });
        let item_id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        *self.message_count += 1;
        self.message_ids.push(item_id.clone());
        message_append_step(self.steps, item.clone(), None);
        emit_step(
            self.steps,
            "item/completed",
            json!({
                "threadId": thread_id,
                "turnId": turn_id,
                "item": item,
            }),
        );
        let thing = map_string(self.turn, "thought");
        let mut repeated_map = map_object(self.turn, "repeatedTexts");
        let stop = observe_text_value(
            &mut repeated_map,
            "thought",
            &thing,
            map_bool(self.turn, "unprompted"),
        );
        set_field(self.turn, "repeatedTexts", Value::Object(repeated_map));
        self.stop_repeating(stop);
        set_field(self.turn, "thought", Value::String(String::new()));
        set_field(self.turn, "thoughtStarted", Value::Bool(false));
        let next_id = format!("{}:thought:{}", turn_id, *self.message_count);
        set_field(self.turn, "thoughtItemId", Value::String(next_id));
    }

    fn end_message(&mut self) {
        let turn_id = self.turn_id();
        set_field(self.turn, "text", Value::String(String::new()));
        set_field(self.turn, "sdkFailureAt", Value::Null);
        set_field(self.turn, "textToolCallAt", Value::Null);
        set_field(self.turn, "answerPaused", Value::Bool(false));
        set_field(self.turn, "textMessageId", Value::Null);
        set_field(self.turn, "textMessageStart", Value::from(0));
        *self.leading = LeadingState::new();
        set_field(self.turn, "leading", leading_json(self.leading));
        set_field(self.turn, "steeredReplyId", Value::Null);
        set_field(self.turn, "messageChunks", Value::from(0));
        set_field(self.turn, "lastChunkAt", Value::Null);
        let item_id = format!("{}:assistant:{}", turn_id, *self.message_count);
        set_field(self.turn, "itemId", Value::String(item_id));
    }

    fn complete_message(&mut self, phase: &str, failure_report: bool) {
        let thread_id = self.thread_id();
        let turn_id = self.turn_id();
        if map_bool(self.env, "leadingTaggedThoughts") {
            self.release_leading_thought();
        }
        settle_step(self.steps, phase);
        if phase == "final_answer" {
            let text = map_string(self.turn, "text");
            if js_trim(&text).is_empty() {
                if let Some(interrupted) = map_opt_string(self.turn, "interruptedAnswer") {
                    set_field(self.turn, "text", Value::String(interrupted));
                }
            }
            set_field(self.turn, "interruptedAnswer", Value::Null);
        }
        if let Some(at) = map_i64(self.turn, "textToolCallAt") {
            let text = map_string(self.turn, "text");
            let sliced = utf16_slice_from(&text, at.max(0) as usize);
            if pattern_test(self.env.get("textToolCallWhole"), &sliced) {
                let truncated = utf16_slice(&text, at.max(0) as usize);
                set_field(self.turn, "text", Value::String(truncated));
                if js_trim(&map_string(self.turn, "text")).is_empty() {
                    self.end_message();
                    return;
                }
            } else if !js_trim(&sliced).is_empty() && map_i64(self.turn, "sdkFailureAt").is_none() {
                set_field(self.turn, "receivedOutput", Value::Bool(true));
                if phase == "commentary" {
                    set_field(self.turn, "interruptedAnswer", Value::Null);
                }
            }
        }
        if phase == "commentary"
            && let Some(failure_at) = map_i64(self.turn, "sdkFailureAt")
        {
            let received = map_bool(self.turn, "receivedOutput");
            let optional = map_bool(self.turn, "answerOptional");
            if received || optional {
                let text = map_string(self.turn, "text");
                let sliced = utf16_slice_from(&text, failure_at.max(0) as usize);
                if pattern_test(self.env.get("emptyOutputFailure"), &sliced) {
                    let truncated = utf16_slice(&text, failure_at.max(0) as usize);
                    let truncated_empty = truncated.is_empty();
                    set_field(self.turn, "text", Value::String(truncated));
                    if truncated_empty {
                        self.end_message();
                        return;
                    }
                }
            }
        }
        let text = map_string(self.turn, "text");
        if text.is_empty() {
            return;
        }
        let mut item = Map::new();
        item.insert(
            "id".to_string(),
            Value::String(map_string(self.turn, "itemId")),
        );
        item.insert(
            "type".to_string(),
            Value::String("agentMessage".to_string()),
        );
        item.insert("phase".to_string(), Value::String(phase.to_string()));
        item.insert("text".to_string(), Value::String(text.clone()));
        if failure_report {
            item.insert("failureReport".to_string(), Value::Bool(true));
        }
        let item = Value::Object(item);
        let item_id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        *self.message_count += 1;
        self.message_ids.push(item_id);
        message_append_step(self.steps, item.clone(), None);
        emit_step(
            self.steps,
            "item/completed",
            json!({
                "threadId": thread_id,
                "turnId": turn_id,
                "item": item,
            }),
        );
        if phase == "commentary" {
            let mut repeated = map_object(self.turn, "repeatedTexts");
            let stop = observe_text_value(
                &mut repeated,
                "commentary",
                &text,
                map_bool(self.turn, "unprompted"),
            );
            set_field(self.turn, "repeatedTexts", Value::Object(repeated));
            self.stop_repeating(stop);
        }
        self.end_message();
    }

    fn hold_reply(&mut self) {
        let item = json!({
            "id": map_string(self.turn, "itemId"),
            "type": "agentMessage",
            "text": map_string(self.turn, "text"),
        });
        let item_id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        *self.message_count += 1;
        self.message_ids.push(item_id);
        self.steps.push(json!({"op":"holdReply","item":item}));
        self.end_message();
    }

    fn replace_retried_attempt(&mut self) {
        let thread_id = self.thread_id();
        let turn_id = self.turn_id();
        let id = match map_opt_string(self.turn, "retriedAttemptItemId") {
            Some(id) => id,
            None => return,
        };
        set_field(self.turn, "retriedAttemptItemId", Value::Null);
        if !self.message_ids.contains(&id) {
            return;
        }
        let item = json!({
            "id": id,
            "type": "agentMessage",
            "phase": "commentary",
            "text": map_string(self.env, "retriedNoteText"),
        });
        self.steps.push(json!({
            "op":"replaceMessage",
            "id": id,
            "item": item,
            "emit": {
                "method":"item/completed",
                "params": {"threadId": thread_id, "turnId": turn_id, "item": item},
            }
        }));
    }

    fn show_retry_note(&mut self) {
        set_field(
            self.turn,
            "text",
            Value::String(map_string(self.env, "retriedNoteText")),
        );
        self.complete_message("commentary", false);
    }

    fn close_retried_attempt(&mut self) {
        let unshown: Vec<String> = map_string_list(self.turn, "unshownTools");
        for id in &unshown {
            let mut items = map_object(self.turn, "toolItems");
            items.remove(id);
            set_field(self.turn, "toolItems", Value::Object(items));
            let mut names = map_object(self.turn, "toolNames");
            names.remove(id);
            set_field(self.turn, "toolNames", Value::Object(names));
            let mut kinds = map_object(self.turn, "toolKinds");
            kinds.remove(id);
            set_field(self.turn, "toolKinds", Value::Object(kinds));
            let mut locations = map_object(self.turn, "toolLocations");
            locations.remove(id);
            set_field(self.turn, "toolLocations", Value::Object(locations));
            let mut medias = map_object(self.turn, "mediaKinds");
            medias.remove(id);
            set_field(self.turn, "mediaKinds", Value::Object(medias));
        }
        set_field(self.turn, "unshownTools", Value::Array(Vec::new()));
        set_field(self.turn, "heldToolFailures", Value::Object(Map::new()));
        *self.leading = LeadingState::new();
        set_field(self.turn, "leading", leading_json(self.leading));
        if !map_bool(self.turn, "attemptText") {
            return;
        }
        set_field(self.turn, "attemptText", Value::Bool(false));
        self.complete_thought();
        let cut_item_id = map_string(self.turn, "itemId");
        self.complete_message("commentary", false);
        if self.message_ids.contains(&cut_item_id) {
            set_field(
                self.turn,
                "retriedAttemptItemId",
                Value::String(cut_item_id),
            );
        } else {
            self.show_retry_note();
        }
        let mut repeated = map_object(self.turn, "repeatedTexts");
        repeated.remove("commentary");
        set_field(self.turn, "repeatedTexts", Value::Object(repeated));
    }

    fn drop_streamed_copy(&mut self) {
        let last_chunk_at = match map_i64(self.turn, "lastChunkAt") {
            Some(value) => value,
            None => return,
        };
        let text = map_string(self.turn, "text");
        let units: Vec<u16> = text.encode_utf16().collect();
        let split = (last_chunk_at as usize).min(units.len());
        let streamed = js_trim(&String::from_utf16_lossy(&units[..split])).to_string();
        let last = String::from_utf16_lossy(&units[split..]);
        if !streamed.is_empty() && last.contains(&streamed) {
            set_field(self.turn, "text", Value::String(last));
        }
        set_field(self.turn, "lastChunkAt", Value::Null);
    }

    fn take_leading_thought(&mut self, message_id: Option<&str>, text: &str) -> String {
        if let Some(message_id) = message_id {
            if let Some(current) = &self.leading.message_id {
                if message_id != current {
                    self.release_leading_thought();
                }
            }
        }
        if self.leading.message_id.is_none() {
            self.leading.message_id = message_id.map(str::to_string);
        }
        let (thought, answer) = self.leading.feed(text);
        set_field(self.turn, "leading", leading_json(self.leading));
        if !thought.is_empty() {
            set_field(self.turn, "reasoned", Value::Bool(true));
            self.append_thought(&thought);
            if !answer.is_empty() {
                self.complete_thought();
            }
        }
        answer
    }

    fn release_leading_thought(&mut self) {
        let message_id = self.leading.message_id.clone();
        let text = self.leading.release();
        set_field(self.turn, "leading", leading_json(self.leading));
        if !text.is_empty() {
            let mut update = Map::new();
            update.insert(
                "sessionUpdate".to_string(),
                Value::String("agent_message_chunk".to_string()),
            );
            if let Some(message_id) = message_id {
                update.insert("messageId".to_string(), Value::String(message_id));
            }
            update.insert("content".to_string(), json!({"type":"text","text":text}));
            self.apply(&Value::Object(update));
        }
        *self.leading = LeadingState::new();
        set_field(self.turn, "leading", leading_json(self.leading));
    }

    fn release_before_wake_echo(&mut self) {
        let held = map_array(self.turn, "beforeWakeEcho");
        set_field(self.turn, "beforeWakeEcho", Value::Null);
        for update in held {
            self.apply(&update);
        }
    }

    fn is_event_reply(&mut self, update_map: &Map<String, Value>, state: bool) -> bool {
        let failure = self
            .turn
            .get("replyFailure")
            .cloned()
            .filter(|value| !value.is_null());
        let kind = update_map
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("");
        let text = if kind == "agent_message_chunk"
            && update_map
                .get("content")
                .and_then(Value::as_object)
                .and_then(|record| record.get("type"))
                .and_then(Value::as_str)
                == Some("text")
        {
            update_map
                .get("content")
                .and_then(Value::as_object)
                .and_then(|record| record.get("text"))
                .and_then(Value::as_str)
                .map(str::to_string)
        } else {
            None
        };
        let find_event = |events: &Vec<Value>, text: Option<&str>| -> Option<(usize, Value)> {
            let text = text?;
            events
                .iter()
                .enumerate()
                .find(|(_, entry)| entry.get("reply").and_then(Value::as_str) == Some(text))
                .map(|(index, entry)| (index, entry.clone()))
        };
        let events = map_array(self.turn, "eventReplies");
        let event = find_event(&events, text.as_deref());
        let apply_failure = failure.is_some() && !state;
        if apply_failure && let Some(failure_value) = failure.clone() {
            set_field(self.turn, "replyFailure", Value::Null);
            let failure_text = failure_value.get("failure").cloned().unwrap_or(Value::Null);
            if self.turn.get("providerError") == Some(&failure_text) {
                set_field(self.turn, "providerError", Value::Null);
            }
            let reply = failure_value
                .get("reply")
                .and_then(Value::as_str)
                .unwrap_or("");
            let synthetic = json!({
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": reply},
            });
            self.apply(&synthetic);
        }
        let events = map_array(self.turn, "eventReplies");
        let matched = if apply_failure {
            find_event(&events, text.as_deref())
        } else {
            event
        };
        let Some((index, matched_event)) = matched else {
            return false;
        };
        let event_failure = matched_event.get("failure").cloned().unwrap_or(Value::Null);
        let retry_branch = event_failure.is_null();
        let mut next_events = events;
        if index < next_events.len() {
            next_events.remove(index);
        }
        set_field(self.turn, "eventReplies", Value::Array(next_events));
        if retry_branch {
            set_field(self.turn, "retrying", Value::String("model".to_string()));
            let next_retries = map_i64(self.turn, "eventRetries").unwrap_or(0) + 1;
            set_field(self.turn, "eventRetries", Value::from(next_retries));
            emit_step(
                self.steps,
                "openbot/turn-progress",
                json!({
                    "threadId": map_string(self.thread, "id"),
                    "turnId": map_string(self.turn, "id"),
                    "detail": map_string(self.env, "eventRetryText"),
                }),
            );
            return true;
        }
        set_field(self.turn, "receivedOutput", Value::Bool(true));
        set_field(self.turn, "replyFailure", matched_event.clone());
        if self.turn.get("providerError").is_none_or(Value::is_null) {
            set_field(self.turn, "providerError", event_failure);
        }
        true
    }

    fn release_held_tool_failures(&mut self) {
        loop {
            let mut failures = map_object(self.turn, "heldToolFailures");
            let entry = failures.iter().next().map(|(k, v)| (k.clone(), v.clone()));
            let Some((id, failure)) = entry else {
                break;
            };
            failures.remove(&id);
            set_field(self.turn, "heldToolFailures", Value::Object(failures));
            let mut unshown = map_string_list(self.turn, "unshownTools");
            unshown.retain(|entry| entry != &id);
            set_field(
                self.turn,
                "unshownTools",
                Value::Array(unshown.into_iter().map(Value::String).collect()),
            );
            self.apply(&failure);
        }
    }

    fn apply_chunk(
        &mut self,
        update: &Map<String, Value>,
        raw_text: &str,
        env: &Map<String, Value>,
    ) {
        let thread_id = self.thread_id();
        let turn_id = self.turn_id();
        let answer_optional = map_bool(self.turn, "answerOptional");
        let (stage_action, quota) = chunk_text_stage(
            env,
            raw_text,
            &map_string(self.turn, "text"),
            answer_optional,
        );
        if stage_action == "ignore" {
            return;
        }
        if stage_action == "signInLost" {
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            set_field(self.turn, "signInLost", Value::Bool(true));
            set_field(
                self.turn,
                "failureCause",
                Value::String("authentication".to_string()),
            );
            set_field(
                self.turn,
                "providerError",
                Value::String(map_string(env, "signInLostText")),
            );
            return;
        }
        if stage_action == "planUsedUp" {
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            set_field(
                self.turn,
                "failureCause",
                Value::String("usage_limit".to_string()),
            );
            set_field(
                self.turn,
                "providerError",
                Value::String(map_string(env, "planUsedUpText")),
            );
            return;
        }
        if stage_action == "connectionLost" {
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            set_field(
                self.turn,
                "failureCause",
                Value::String("network".to_string()),
            );
            set_field(
                self.turn,
                "providerError",
                Value::String(map_string(env, "connectionLostText")),
            );
            return;
        }
        if stage_action == "emptyReply" {
            if answer_optional {
                return;
            }
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            set_field(
                self.turn,
                "failureCause",
                Value::String("empty_answer".to_string()),
            );
            set_field(
                self.turn,
                "providerError",
                Value::String(map_string(env, "noAnswerText")),
            );
            return;
        }
        if stage_action == "quota" {
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            set_field(
                self.turn,
                "failureCause",
                Value::String("usage_limit".to_string()),
            );
            set_field(
                self.turn,
                "providerError",
                quota.map_or(Value::Null, Value::String),
            );
            return;
        }
        if stage_action == "resumesThought" {
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            self.complete_thought();
            self.append_thought(js_trim(raw_text));
            self.complete_thought();
            return;
        }
        if stage_action == "harnessError" {
            let error = js_trim(raw_text).to_string();
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            *self.leading = LeadingState::new();
            set_field(self.turn, "leading", leading_json(self.leading));
            let current = js_trim(&map_string(self.turn, "text")).to_string();
            let existing = map_opt_string(self.turn, "interruptedAnswer");
            let first = if !current.is_empty() {
                current
            } else {
                existing.unwrap_or_default()
            };
            let next = if first.is_empty() {
                error.clone()
            } else {
                format!("{first}\n\n{error}")
            };
            set_field(self.turn, "interruptedAnswer", Value::String(next));
            self.complete_thought();
            self.complete_message("commentary", false);
            self.append_thought(&error);
            self.complete_thought();
            return;
        }
        let message_id = update
            .get("messageId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let mut text = raw_text.to_string();
        if map_bool(env, "leadingTaggedThoughts") {
            text = self.take_leading_thought(message_id.as_deref(), &text);
            if text.is_empty() && !raw_text.is_empty() {
                return;
            }
        }
        let chunk = chunk_apply_plan(env, &text, raw_text, self.turn, message_id.as_deref());
        if chunk.get("clearNetworkFailure").and_then(Value::as_bool) == Some(true) {
            set_field(self.turn, "failureCause", Value::Null);
            set_field(self.turn, "providerError", Value::Null);
        }
        if chunk.get("completeThought").and_then(Value::as_bool) == Some(true) {
            self.complete_thought();
        }
        if chunk.get("holdReply").and_then(Value::as_bool) == Some(true) {
            self.hold_reply();
        }
        if chunk.get("setTextMessageStart").and_then(Value::as_bool) == Some(true) {
            let value = chunk
                .get("textMessageStart")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            set_field(self.turn, "textMessageStart", Value::from(value));
        }
        if chunk.get("setMessageChunks").and_then(Value::as_bool) == Some(true) {
            let value = chunk
                .get("messageChunks")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            set_field(self.turn, "messageChunks", Value::from(value));
            set_field(
                self.turn,
                "lastChunkAt",
                chunk.get("lastChunkAt").cloned().unwrap_or(Value::Null),
            );
        }
        if chunk.get("setTextMessageId").and_then(Value::as_bool) == Some(true) {
            set_field(
                self.turn,
                "textMessageId",
                chunk.get("textMessageId").cloned().unwrap_or(Value::Null),
            );
        }
        if chunk.get("sdkFailureAtSet").and_then(Value::as_bool) == Some(true) {
            let value = chunk
                .get("sdkFailureAt")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            set_field(self.turn, "sdkFailureAt", Value::from(value));
        }
        if chunk.get("setTextToolCallAt").and_then(Value::as_bool) == Some(true) {
            set_field(
                self.turn,
                "textToolCallAt",
                chunk.get("textToolCallAt").cloned().unwrap_or(Value::Null),
            );
        }
        if chunk.get("clearPaused").and_then(Value::as_bool) == Some(true) {
            set_field(self.turn, "answerPaused", Value::Bool(false));
        }
        if chunk.get("receivedOutput").and_then(Value::as_bool) == Some(true) {
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            set_field(self.turn, "interruptedAnswer", Value::Null);
            if self
                .turn
                .get("stallCancel")
                .is_some_and(|value| !value.is_null())
            {
                set_field(
                    self.turn,
                    "stallCancel",
                    Value::String("answered".to_string()),
                );
            }
        }
        if chunk.get("attemptText").and_then(Value::as_bool) == Some(true) {
            set_field(self.turn, "attemptText", Value::Bool(true));
            self.replace_retried_attempt();
        }
        if chunk.get("emitStarted").and_then(Value::as_bool) == Some(true) {
            emit_step(
                self.steps,
                "item/started",
                json!({
                    "threadId": thread_id,
                    "turnId": turn_id,
                    "item": {"id": map_string(self.turn, "itemId"), "type": "agentMessage", "phase": "final_answer"},
                }),
            );
        }
        if chunk.get("emitDelta").and_then(Value::as_bool) == Some(true) {
            emit_step(
                self.steps,
                "item/agentMessage/delta",
                json!({
                    "threadId": thread_id,
                    "turnId": turn_id,
                    "itemId": map_string(self.turn, "itemId"),
                    "delta": chunk.get("deltaText").cloned().unwrap_or(Value::String(String::new())),
                }),
            );
        }
        set_field(
            self.turn,
            "text",
            chunk
                .get("newText")
                .cloned()
                .unwrap_or(Value::String(String::new())),
        );
    }

    fn apply(&mut self, update: &Value) {
        let thread_id = self.thread_id();
        let turn_id = self.turn_id();
        let update_map = match update.as_object() {
            Some(record) => record,
            None => return,
        };
        let kind = update_map
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("");
        let state = matches!(
            kind,
            "available_commands_update"
                | "current_mode_update"
                | "session_info_update"
                | "user_message_chunk"
        );
        let steer_read = matches!(
            kind,
            "agent_message_chunk" | "agent_thought_chunk" | "tool_call"
        );
        let held_failure = kind == "tool_call_update"
            && update_map.get("status").and_then(Value::as_str) == Some("failed")
            && map_string_list(self.turn, "unshownTools").iter().any(|id| {
                Some(id.as_str()) == update_map.get("toolCallId").and_then(Value::as_str)
            });
        if !state && !held_failure {
            self.release_held_tool_failures();
        }
        if steer_read {
            let mut steers = map_array(self.turn, "unreadSteers");
            steers.retain(|entry| {
                let accepted = entry
                    .as_array()
                    .and_then(|pair| pair.get(1))
                    .and_then(Value::as_bool)
                    == Some(true);
                !accepted
            });
            set_field(self.turn, "unreadSteers", Value::Array(steers));
        }
        if !state {
            push_answer_step(self.steps);
            set_field(self.turn, "answered", Value::Bool(true));
        }
        let raw_text = if kind == "agent_message_chunk"
            && update_map
                .get("content")
                .and_then(Value::as_object)
                .and_then(|record| record.get("type"))
                .and_then(Value::as_str)
                == Some("text")
        {
            update_map
                .get("content")
                .and_then(Value::as_object)
                .and_then(|record| record.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        };
        let retry_attempt = self
            .env
            .get("retryAttempt")
            .is_some_and(|value| !value.is_null());
        let pending = !map_string(self.turn, "retryNotices").is_empty();
        let pending_failure = kind == "agent_message_chunk" && pending && !state && {
            let trimmed = raw_text.trim_start_matches('\n');
            env_pattern_test(self.env, "answerIsFailure", &format!("\n{trimmed}"))
        };
        let sdk_failure_hit = kind == "agent_message_chunk"
            && map_i64(self.turn, "sdkFailureAt").is_none()
            && (env_pattern_test(self.env, "answerIsFailure", &raw_text)
                || (map_string(self.turn, "text").is_empty()
                    && map_bool(self.env, "mcpLoadFailure")));
        let text_tool_call_active = self
            .env
            .get("textToolCallWhole")
            .is_some_and(Value::is_object)
            && kind == "agent_message_chunk"
            && !sdk_failure_hit
            && map_i64(self.turn, "sdkFailureAt").is_none();
        let mut chunk_env = self.env.clone();
        chunk_env.insert("sdkFailureHit".to_string(), Value::Bool(sdk_failure_hit));
        chunk_env.insert(
            "textToolCallActive".to_string(),
            Value::Bool(text_tool_call_active),
        );
        let action = live_update(
            self.thread,
            update_map,
            self.env,
            retry_attempt && kind == "agent_message_chunk",
            pending,
            pending_failure,
        );
        if action == "notice" {
            let mut notices = map_string(self.turn, "retryNotices");
            notices.push_str(&raw_text);
            set_field(self.turn, "retryNotices", Value::String(notices));
            emit_step(
                self.steps,
                "openbot/turn-progress",
                json!({
                    "threadId": thread_id,
                    "turnId": turn_id,
                    "detail": map_string(self.env, "retryProgressText"),
                }),
            );
            return;
        }
        if action == "failure" || action == "recovered" {
            let notices = map_string(self.turn, "retryNotices");
            set_field(self.turn, "retryNotices", Value::String(String::new()));
            if action == "failure" {
                if map_i64(self.turn, "sdkFailureAt").is_none() {
                    let len = utf16_len(&map_string(self.turn, "text")) as i64;
                    set_field(self.turn, "sdkFailureAt", Value::from(len));
                }
                let mut text = map_string(self.turn, "text");
                text.push_str(&notices);
                set_field(self.turn, "text", Value::String(text));
            } else {
                emit_step(
                    self.steps,
                    "openbot/turn-progress",
                    json!({
                        "threadId": thread_id,
                        "turnId": turn_id,
                        "detail": map_string(self.env, "recoveredText"),
                    }),
                );
            }
        }
        if kind == "agent_message_chunk"
            && update_map
                .get("content")
                .and_then(Value::as_object)
                .and_then(|record| record.get("type"))
                .and_then(Value::as_str)
                == Some("text")
        {
            self.apply_chunk(update_map, &raw_text, &chunk_env);
            return;
        }
        if kind == "agent_thought_chunk"
            && update_map
                .get("content")
                .and_then(Value::as_object)
                .and_then(|record| record.get("type"))
                .and_then(Value::as_str)
                == Some("text")
        {
            let text = update_map
                .get("content")
                .and_then(Value::as_object)
                .and_then(|record| record.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if !js_trim(text).is_empty() {
                set_field(self.turn, "reasoned", Value::Bool(true));
            }
            self.append_thought(text);
            return;
        }
        if kind == "tool_call" || kind == "tool_call_update" {
            set_field(self.turn, "receivedOutput", Value::Bool(true));
            if kind == "tool_call" {
                self.complete_thought();
                self.complete_message("commentary", false);
            }
            let tool_call_id = update_map
                .get("toolCallId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut names = map_object(self.turn, "toolNames");
            let name = update_map
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| update_map.get("title").and_then(Value::as_str))
                .or_else(|| names.get(&tool_call_id).and_then(Value::as_str))
                .unwrap_or("tool")
                .to_string();
            names.insert(tool_call_id.clone(), Value::String(name.clone()));
            set_field(self.turn, "toolNames", Value::Object(names));
            let mut kinds = map_object(self.turn, "toolKinds");
            let tool_kind = update_map
                .get("kind")
                .and_then(Value::as_str)
                .or_else(|| kinds.get(&tool_call_id).and_then(Value::as_str))
                .unwrap_or("other")
                .to_string();
            kinds.insert(tool_call_id.clone(), Value::String(tool_kind.clone()));
            set_field(self.turn, "toolKinds", Value::Object(kinds));
            let swept = approved_sweep_mutate(self.env, update_map, self.turn, &tool_kind);
            let previous = map_object(self.turn, "toolItems");
            let previous_item = previous.get(&tool_call_id).and_then(Value::as_object);
            let (item, reported, _status) =
                acp_tool_item(update_map, &name, &tool_kind, swept, previous_item);
            let mut items = map_object(self.turn, "toolItems");
            items.insert(tool_call_id.clone(), item.clone());
            set_field(self.turn, "toolItems", Value::Object(items));
            if update_map
                .get("locations")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty())
            {
                let mut locations = map_object(self.turn, "toolLocations");
                locations.insert(
                    tool_call_id.clone(),
                    update_map
                        .get("locations")
                        .cloned()
                        .unwrap_or(Value::Array(Vec::new())),
                );
                set_field(self.turn, "toolLocations", Value::Object(locations));
            }
            let has_attempt_retry = map_bool(self.env, "hasAttemptRetry");
            let reported_opt = if reported.is_empty() {
                None
            } else {
                Some(reported.as_str())
            };
            let waits_for_input = has_attempt_retry
                && reported_opt == Some("pending")
                && is_empty_json_tool_input(update_map.get("rawInput"));
            let mut unshown = map_string_list(self.turn, "unshownTools");
            let unshown_has = unshown.iter().any(|id| id == &tool_call_id);
            let hold_code = if !has_attempt_retry {
                "noRetry"
            } else if kind == "tool_call" && waits_for_input {
                "holdNew"
            } else if !unshown_has {
                "notHeld"
            } else if reported_opt == Some("failed") {
                "holdFailed"
            } else if waits_for_input {
                "holdWaiting"
            } else {
                "release"
            };
            if hold_code == "holdNew" {
                unshown.push(tool_call_id.clone());
                set_field(
                    self.turn,
                    "unshownTools",
                    Value::Array(unshown.into_iter().map(Value::String).collect()),
                );
                return;
            }
            if hold_code == "holdFailed" {
                let mut held = map_object(self.turn, "heldToolFailures");
                held.insert(tool_call_id.clone(), update.clone());
                set_field(self.turn, "heldToolFailures", Value::Object(held));
                return;
            }
            if hold_code == "holdWaiting" {
                return;
            }
            if hold_code == "release" {
                unshown.retain(|id| id != &tool_call_id);
                set_field(
                    self.turn,
                    "unshownTools",
                    Value::Array(unshown.into_iter().map(Value::String).collect()),
                );
            }
            let done = reported == "completed" || reported == "failed";
            let clear_attempt = done || reported == "in_progress";
            let event_method = if done {
                "item/completed"
            } else {
                "item/started"
            };
            if clear_attempt {
                set_field(self.turn, "attemptText", Value::Bool(false));
            }
            self.steps.push(json!({
                "op":"foldSubagentTool",
                "toolCallId": tool_call_id,
                "content": update_map.get("content").cloned().unwrap_or(Value::Null),
                "item": item,
            }));
            let media_kind = self
                .env
                .get("mediaKind")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            if let Some(kind_value) = &media_kind {
                let mut medias = map_object(self.turn, "mediaKinds");
                medias.insert(tool_call_id.clone(), Value::String(kind_value.clone()));
                set_field(self.turn, "mediaKinds", Value::Object(medias));
            }
            let media = if media_kind.is_some() && map_bool(self.env, "hasMediaTools") {
                media_kind.as_ref().map(|kind_value| json!({"kind": kind_value, "content": update_map.get("content").cloned().unwrap_or(Value::Null)}))
            } else {
                None
            };
            let locations = update_map
                .get("locations")
                .and_then(Value::as_array)
                .filter(|entries| !entries.is_empty())
                .cloned()
                .or_else(|| {
                    map_object(self.turn, "toolLocations")
                        .get(&tool_call_id)
                        .and_then(Value::as_array)
                        .cloned()
                })
                .unwrap_or_default();
            let file_paths: Vec<Value> = locations
                .iter()
                .filter_map(|location| {
                    location
                        .get("path")
                        .and_then(Value::as_str)
                        .map(|path| Value::String(path.to_string()))
                })
                .collect();
            let mut params = Map::new();
            params.insert("threadId".to_string(), Value::String(thread_id.clone()));
            params.insert("turnId".to_string(), Value::String(turn_id.clone()));
            let mut file_paths_undefined = false;
            if file_paths.is_empty() && update_map.get("locations").is_none() {
                params.insert("filePaths".to_string(), Value::Null);
                file_paths_undefined = true;
            } else {
                params.insert("filePaths".to_string(), Value::Array(file_paths));
            }
            params.insert("item".to_string(), item.clone());
            let mut step = Map::new();
            step.insert("op".to_string(), Value::String("emit".to_string()));
            step.insert(
                "method".to_string(),
                Value::String(event_method.to_string()),
            );
            step.insert("params".to_string(), Value::Object(params));
            step.insert("item".to_string(), item.clone());
            if file_paths_undefined {
                step.insert("filePathsUndefined".to_string(), Value::Bool(true));
            }
            if let Some(media_value) = &media {
                step.insert("media".to_string(), media_value.clone());
            }
            self.steps.push(Value::Object(step));
            let plan_tool = map_opt_string(self.env, "planTool");
            if update_map.get("status").and_then(Value::as_str) == Some("completed")
                && plan_tool.as_deref() == Some(name.as_str())
            {
                if let Some(raw_output) = update_map.get("rawOutput")
                    && let Some(plan) = tool_plan_steps(raw_output)
                {
                    self.steps.push(json!({"op":"showPlan","plan":plan}));
                }
            }
            if done {
                if !map_bool(self.turn, "stopped") {
                    let call = tool_call_key(&self.thread_id(), &tool_call_id);
                    self.steps.push(json!({"op":"abortToolCalls","call":call}));
                }
                self.message_ids.push(tool_call_id.clone());
                *self.message_count += 1;
                message_append_step(self.steps, item.clone(), media.as_ref());
                let mut items = map_object(self.turn, "toolItems");
                items.remove(&tool_call_id);
                set_field(self.turn, "toolItems", Value::Object(items));
                let mut locations = map_object(self.turn, "toolLocations");
                locations.remove(&tool_call_id);
                set_field(self.turn, "toolLocations", Value::Object(locations));
                let mut medias = map_object(self.turn, "mediaKinds");
                medias.remove(&tool_call_id);
                set_field(self.turn, "mediaKinds", Value::Object(medias));
                let stop = observe_step_value(
                    self.turn,
                    &tool_call_id,
                    &item,
                    update_map.get("content"),
                    reported == "failed",
                );
                self.stop_repeating(stop);
            }
            let unsent_background = map_bool(self.env, "unsentBackgroundTurns");
            let background_job = map_bool(self.env, "backgroundJobTurns")
                && starts_background_metadata(update_map.get("rawOutput"), true);
            let starts_task = map_bool(self.env, "startsTask");
            if unsent_background
                && ((update_map.get("status").and_then(Value::as_str) == Some("completed")
                    && background_job)
                    || starts_task)
            {
                self.steps.push(json!({"op":"watchBackground"}));
            }
            return;
        }
        if kind == "plan"
            && let Some(entries) = update_map.get("entries")
        {
            let steps = plan_steps_from_entries(entries);
            self.steps.push(json!({"op":"showPlan","plan":steps}));
        }
    }
}

fn leading_json(state: &LeadingState) -> Value {
    json!({
        "messageId": state.message_id,
        "state": state.state,
        "held": state.held,
        "moved": state.moved,
        "close": state.close,
        "searchFrom": state.search_from,
    })
}

fn parse_leading(value: Option<&Value>) -> LeadingState {
    let mut state = LeadingState::new();
    if let Some(record) = value.and_then(Value::as_object) {
        state.message_id = record
            .get("messageId")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(text) = record.get("state").and_then(Value::as_str) {
            state.state = text.to_string();
        }
        state.held = record
            .get("held")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        state.moved = record
            .get("moved")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        state.close = record
            .get("close")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        state.search_from = record
            .get("searchFrom")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
    }
    state
}

fn is_empty_json_tool_input(input: Option<&Value>) -> bool {
    match input {
        None | Some(Value::Null) => true,
        Some(Value::Object(record)) => record.is_empty(),
        _ => false,
    }
}

fn starts_background_metadata(raw_output: Option<&Value>, jobs_wake: bool) -> bool {
    let metadata = raw_output
        .and_then(Value::as_object)
        .and_then(|record| record.get("metadata"))
        .and_then(Value::as_object);
    let field = |key: &str| {
        metadata
            .and_then(|record| record.get(key))
            .and_then(Value::as_str)
    };
    (jobs_wake && field("jobID").is_some_and(|value| !value.is_empty()))
        || (field("status") == Some("running")
            && (field("sessionID").is_some() || field("shellID").is_some()))
}

fn plan_steps_from_entries(entries: &Value) -> Vec<Value> {
    let mut steps = Vec::new();
    let Some(items) = entries.as_array() else {
        return steps;
    };
    for entry in items {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let Some(content) = record.get("content").and_then(Value::as_str) else {
            continue;
        };
        let status = match record.get("status").and_then(Value::as_str) {
            Some("completed") => "completed",
            Some("inProgress") | Some("in_progress") => "inProgress",
            _ => "pending",
        };
        steps.push(json!({"step": content, "status": status}));
    }
    steps
}

fn utf16_units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn utf16_slice(text: &str, start: usize) -> String {
    let units = utf16_units(text);
    if start >= units.len() {
        return String::new();
    }
    String::from_utf16_lossy(&units[..start])
}

fn utf16_slice_from(text: &str, start: usize) -> String {
    let units = utf16_units(text);
    if start >= units.len() {
        return String::new();
    }
    String::from_utf16_lossy(&units[start..])
}

fn op_apply_turn_update(input: &Map<String, Value>) -> Result<Value, String> {
    let update = input.get("update").cloned().ok_or_else(invalid)?;
    update.as_object().ok_or_else(invalid)?;
    let mut turn = input
        .get("turn")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let mut thread = input
        .get("thread")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let env = input
        .get("env")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut leading_state = parse_leading(turn.get("leading"));
    let mut message_ids: Vec<String> = map_string_list(&turn, "messageIds");
    let mut message_count = map_i64(&turn, "messageCount").unwrap_or(message_ids.len() as i64);
    let mut steps: Vec<Value> = Vec::new();
    {
        let mut ctx = UpdateCtx {
            turn: &mut turn,
            thread: &mut thread,
            leading: &mut leading_state,
            env: &env,
            steps: &mut steps,
            message_count: &mut message_count,
            message_ids: &mut message_ids,
        };
        ctx.apply(&update);
    }
    turn.insert("leading".to_string(), leading_json(&leading_state));
    turn.insert(
        "messageIds".to_string(),
        Value::Array(message_ids.iter().cloned().map(Value::String).collect()),
    );
    turn.insert("messageCount".to_string(), Value::from(message_count));
    let shown_id = thread.get("shownId").cloned().unwrap_or(Value::Null);
    let result = json!({
        "turn": Value::Object(turn),
        "thread": {
            "shownIds": thread.get("shownIds").cloned().unwrap_or(Value::Array(Vec::new())),
            "shownTail": thread.get("shownTail").cloned().unwrap_or(json!({"text":"","thought":""})),
            "shownId": shown_id,
        },
        "steps": steps,
    });
    Ok(result)
}

fn complete_turn_wake_value(
    status: &str,
    stopped: bool,
    now: i64,
    wakes_after: bool,
    steers_by_prompt: bool,
    self_wakes_started: i64,
    command_wake: bool,
    commands: &str,
    still_running: &str,
    ended_command_wake: i64,
    work_runs: bool,
    earlier: Option<&Map<String, Value>>,
) -> Value {
    let self_wakes = if wakes_after && steers_by_prompt && status == "completed" && !stopped {
        self_wakes_started + if command_wake { 1 } else { 0 }
    } else {
        0
    };
    let kept = earlier.filter(|record| {
        let until = record.get("until").and_then(Value::as_i64).unwrap_or(0);
        now < until
    });
    let kept_wakes = std::cmp::max(
        0,
        kept.and_then(|record| record.get("left"))
            .and_then(Value::as_i64)
            .unwrap_or(0)
            - ended_command_wake,
    );
    let left = if status == "completed" && !stopped {
        kept_wakes + self_wakes
    } else {
        0
    };
    let mut out = Map::new();
    out.insert(
        "holdForWork".to_string(),
        Value::Bool(work_runs || self_wakes > 0),
    );
    out.insert("hasWake".to_string(), Value::Bool(left > 0));
    if left > 0 {
        let until = if self_wakes > 0 {
            now + 1_800_000
        } else {
            kept.and_then(|record| record.get("until"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
        };
        let wake_commands = if command_wake {
            commands
        } else if kept.is_some() {
            still_running
        } else {
            ""
        };
        out.insert("left".to_string(), Value::from(left));
        out.insert("until".to_string(), Value::from(until));
        out.insert(
            "commands".to_string(),
            Value::String(wake_commands.to_string()),
        );
    } else {
        out.insert("left".to_string(), Value::from(0));
        out.insert("until".to_string(), Value::from(0));
        out.insert("commands".to_string(), Value::String(String::new()));
    }
    Value::Object(out)
}

fn op_complete_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let mut turn = input
        .get("turn")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let mut thread = input
        .get("thread")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let env = input
        .get("env")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let status = text_of(input, "status").unwrap_or("").to_string();
    let now = input.get("now").and_then(Value::as_i64).unwrap_or(0);
    let steers_by_prompt = flag(input, "steersByPrompt");
    let messages_input = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let earlier = input.get("earlier").and_then(Value::as_object).cloned();
    let earlier_commands = earlier
        .as_ref()
        .and_then(|record| record.get("commands"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut steps: Vec<Value> = Vec::new();
    let thread_id = map_string(&thread, "id");
    let turn_id = map_string(&turn, "id");
    let answer = map_string(&turn, "text");
    let failed_for_commands = map_opt_string(&turn, "providerError").is_some()
        || map_i64(&turn, "sdkFailureAt").is_some()
        || pattern_test(env.get("answerIsFailure"), &answer);
    let blocked = !map_bool(&env, "wakesAfterPromptEnds")
        || !steers_by_prompt
        || map_bool(&turn, "stopped")
        || map_bool(&turn, "quietNoUpdate")
        || failed_for_commands;
    let commands = if blocked {
        String::new()
    } else {
        let tool_items = map_object(&turn, "toolItems");
        let mut ids: Vec<String> = Vec::new();
        for (_, item) in tool_items.iter() {
            let Some(record) = item.as_object() else {
                continue;
            };
            let kind = record.get("toolKind").and_then(Value::as_str).unwrap_or("");
            let status = record.get("status").and_then(Value::as_str).unwrap_or("");
            let is_daemon = record
                .get("arguments")
                .and_then(Value::as_object)
                .and_then(|arguments| arguments.get("IsDaemon"))
                == Some(&Value::Bool(true));
            if kind == "execute" && status == "in_progress" && !is_daemon {
                ids.push(
                    record
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                );
            }
        }
        ids.join("\n")
    };
    let tool_states: Vec<(String, Option<String>)> = map_object(&turn, "toolItems")
        .into_iter()
        .map(|(id, item)| {
            let status = item
                .as_object()
                .and_then(|record| record.get("status"))
                .and_then(Value::as_str)
                .map(str::to_string);
            (id, status)
        })
        .collect();
    let message_tool_ids: Vec<String> = messages_input
        .iter()
        .filter_map(|item| {
            let record = item.as_object()?;
            if record.get("type").and_then(Value::as_str) != Some("toolCall") {
                return None;
            }
            record.get("id").and_then(Value::as_str).map(str::to_string)
        })
        .collect();
    let wakes_after = map_bool(&env, "wakesAfterPromptEnds");
    let completed = status == "completed";
    let stopped = map_bool(&turn, "stopped");
    let turn_wake = map_bool(&turn, "wake");
    let work_runs = wakes_after
        && completed
        && !stopped
        && tool_states
            .iter()
            .any(|(_, state)| state.as_deref() == Some("in_progress"));
    let command_wake = !commands.is_empty() && !(turn_wake && commands == earlier_commands);
    let earlier_list: Vec<&str> = earlier_commands
        .split('\n')
        .filter(|entry| !entry.is_empty())
        .collect();
    let still_running: Vec<&str> = earlier_list
        .iter()
        .filter(|id| {
            if message_tool_ids.iter().any(|ended| ended == **id) {
                return false;
            }
            let state = tool_states
                .iter()
                .find(|(state_id, _)| state_id == **id)
                .and_then(|(_, state)| state.as_deref());
            match state {
                None => true,
                Some(value) => value == "in_progress",
            }
        })
        .copied()
        .collect();
    let still_running_text = still_running.join("\n");
    let ended_command_wake =
        if !turn_wake && !earlier_list.is_empty() && still_running_text.is_empty() {
            1
        } else {
            0
        };
    let interrupt_tools =
        (map_bool(&env, "interruptToolsOnStop") || map_bool(&turn, "abandoned")) && !completed;
    let mut message_count = map_i64(&turn, "messageCount").unwrap_or(0);
    let mut message_ids = map_string_list(&turn, "messageIds");
    let mut leading = parse_leading(turn.get("leading"));
    {
        let mut ctx = UpdateCtx {
            turn: &mut turn,
            thread: &mut thread,
            leading: &mut leading,
            env: &env,
            steps: &mut steps,
            message_count: &mut message_count,
            message_ids: &mut message_ids,
        };
        ctx.complete_thought();
    }
    if interrupt_tools {
        let tool_items = map_object(&turn, "toolItems");
        for (_, item) in tool_items.iter() {
            let mut settled = item.as_object().cloned().unwrap_or_default();
            settled.insert(
                "status".to_string(),
                Value::String(if status == "failed" {
                    "failed".to_string()
                } else {
                    "interrupted".to_string()
                }),
            );
            let settled_value = Value::Object(settled);
            let item_id = settled_value
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            message_count += 1;
            message_ids.push(item_id);
            message_append_step(&mut steps, settled_value.clone(), None);
            emit_step(
                &mut steps,
                "item/completed",
                json!({"threadId": thread_id, "turnId": turn_id, "item": settled_value}),
            );
        }
    }
    set_field(&mut turn, "toolItems", Value::Object(Map::new()));
    set_field(&mut turn, "toolLocations", Value::Object(Map::new()));
    let self_wakes_started = if env.get("selfWakeTools").is_some_and(Value::is_object) {
        let pattern_value = env.get("selfWakeTools");
        let mut count = 0i64;
        for item in &messages_input {
            let Some(record) = item.as_object() else {
                continue;
            };
            let item_type = record.get("type").and_then(Value::as_str).unwrap_or("");
            let tool_kind = record.get("toolKind").and_then(Value::as_str).unwrap_or("");
            let item_status = record.get("status").and_then(Value::as_str).unwrap_or("");
            if item_type != "toolCall" || tool_kind != "other" || item_status == "failed" {
                continue;
            }
            let Some(name) = record.get("name").and_then(Value::as_str) else {
                continue;
            };
            if !pattern_test(pattern_value, name) {
                continue;
            }
            let list = record
                .get("arguments")
                .and_then(Value::as_object)
                .and_then(|arguments| arguments.get("Subagents"))
                .and_then(Value::as_array);
            count += list.map_or(1, |entries| {
                if entries.is_empty() {
                    1
                } else {
                    entries.len() as i64
                }
            });
        }
        count
    } else {
        0
    };
    let _ = &leading;
    {
        let mut ctx = UpdateCtx {
            turn: &mut turn,
            thread: &mut thread,
            leading: &mut leading,
            env: &env,
            steps: &mut steps,
            message_count: &mut message_count,
            message_ids: &mut message_ids,
        };
        ctx.drop_streamed_copy();
        if map_opt_string(ctx.turn, "retriedAttemptItemId").is_some()
            && map_string(ctx.turn, "text").is_empty()
        {
            ctx.show_retry_note();
        }
        set_field(ctx.turn, "retriedAttemptItemId", Value::Null);
        let answer_text = map_string(ctx.turn, "text");
        let failure_report =
            status == "failed" && pattern_test(env.get("failureReport"), &answer_text);
        ctx.complete_message("final_answer", failure_report);
    }
    turn.insert("leading".to_string(), leading_json(&leading));
    turn.insert(
        "messageIds".to_string(),
        Value::Array(message_ids.iter().cloned().map(Value::String).collect()),
    );
    turn.insert("messageCount".to_string(), Value::from(message_count));
    let unread_steers: Vec<Value> = if map_bool(&turn, "stopped") {
        Vec::new()
    } else {
        map_array(&turn, "unreadSteers")
            .iter()
            .filter_map(|entry| entry.as_array().and_then(|pair| pair.first()).cloned())
            .collect()
    };
    let refused_tool = map_bool(&turn, "refusedTool");
    let last_status = status.clone();
    let last_stopped = map_bool(&turn, "stopped");
    let wake = complete_turn_wake_value(
        &last_status,
        last_stopped,
        now,
        wakes_after,
        steers_by_prompt,
        self_wakes_started,
        command_wake,
        &commands,
        &still_running_text,
        ended_command_wake,
        work_runs,
        earlier.as_ref(),
    );
    let shown_id = thread.get("shownId").cloned().unwrap_or(Value::Null);
    let result = json!({
        "turn": Value::Object(turn),
        "thread": {
            "shownIds": thread.get("shownIds").cloned().unwrap_or(Value::Array(Vec::new())),
            "shownTail": thread.get("shownTail").cloned().unwrap_or(json!({"text":"","thought":""})),
            "shownId": shown_id,
        },
        "steps": steps,
        "commandWake": command_wake,
        "selfWakesStarted": self_wakes_started,
        "completedTurnFields": {
            "unreadSteers": Value::Array(unread_steers),
            "refusedTool": refused_tool,
        },
        "wake": wake,
    });
    Ok(result)
}

fn op_close_reply_before_steer(input: &Map<String, Value>) -> Result<Value, String> {
    let mut turn = input
        .get("turn")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let mut thread = input
        .get("thread")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let env = input
        .get("env")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut leading = parse_leading(turn.get("leading"));
    let mut message_ids: Vec<String> = map_string_list(&turn, "messageIds");
    let mut message_count = map_i64(&turn, "messageCount").unwrap_or(message_ids.len() as i64);
    let mut steps: Vec<Value> = Vec::new();
    {
        let mut ctx = UpdateCtx {
            turn: &mut turn,
            thread: &mut thread,
            leading: &mut leading,
            env: &env,
            steps: &mut steps,
            message_count: &mut message_count,
            message_ids: &mut message_ids,
        };
        ctx.complete_thought();
        let text = map_string(ctx.turn, "text");
        if !js_trim(&text).is_empty()
            && map_i64(ctx.turn, "sdkFailureAt").is_none()
            && map_i64(ctx.turn, "textToolCallAt").is_none()
        {
            ctx.hold_reply();
        }
    }
    Ok(Value::Object(op_session_turn_result(
        turn,
        thread,
        leading,
        message_ids,
        message_count,
        steps,
    )))
}

fn op_session_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let update = input.get("update").cloned().ok_or_else(invalid)?;
    let update_map = update.as_object().ok_or_else(invalid)?;
    let mut turn = input
        .get("turn")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let mut thread = input
        .get("thread")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let env = input
        .get("env")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut leading = parse_leading(turn.get("leading"));
    let mut message_ids: Vec<String> = map_string_list(&turn, "messageIds");
    let mut message_count = map_i64(&turn, "messageCount").unwrap_or(message_ids.len() as i64);
    let mut steps: Vec<Value> = Vec::new();
    let kind = update_map
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("");
    let state = matches!(
        kind,
        "available_commands_update"
            | "current_mode_update"
            | "session_info_update"
            | "user_message_chunk"
    );
    if map_bool(&turn, "awaitingCommands") {
        let status = update_map.get("status").and_then(Value::as_str);
        let step = if kind == "tool_call_update" {
            if status == Some("completed") || status == Some("failed") {
                Some("reported")
            } else {
                None
            }
        } else if matches!(
            kind,
            "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "plan"
        ) {
            Some("open")
        } else {
            None
        };
        if step == Some("open")
            || (step == Some("reported") && map_string(&turn, "ownReply") == "none")
        {
            set_field(
                &mut turn,
                "ownReply",
                Value::String(step.unwrap_or("none").to_string()),
            );
        }
    }
    let user_text = kind == "user_message_chunk"
        && update_map
            .get("content")
            .and_then(Value::as_object)
            .and_then(|record| record.get("type"))
            .and_then(Value::as_str)
            == Some("text");
    let before_wake = turn
        .get("beforeWakeEcho")
        .filter(|value| value.is_array())
        .cloned();
    if before_wake.is_some() {
        let is_turn_context = map_bool(&env, "userTextIsTurnContextBlock");
        let is_tool_update = kind == "tool_call_update";
        let is_tool_call = kind == "tool_call";
        let action = if user_text {
            if is_turn_context {
                "clearEcho"
            } else {
                "return"
            }
        } else if state || is_tool_update {
            "return"
        } else if !is_tool_call {
            "markPush"
        } else {
            "release"
        };
        match action {
            "clearEcho" => {
                set_field(&mut turn, "beforeWakeEcho", Value::Null);
                return Ok(Value::Object(op_session_turn_result(
                    turn,
                    thread,
                    leading,
                    message_ids,
                    message_count,
                    steps,
                )));
            }
            "return" => {
                return Ok(Value::Object(op_session_turn_result(
                    turn,
                    thread,
                    leading,
                    message_ids,
                    message_count,
                    steps,
                )));
            }
            "markPush" => {
                steps.push(json!({"op":"markAnswered"}));
                let mut list = map_array(&turn, "beforeWakeEcho");
                list.push(update.clone());
                set_field(&mut turn, "beforeWakeEcho", Value::Array(list));
                return Ok(Value::Object(op_session_turn_result(
                    turn,
                    thread,
                    leading,
                    message_ids,
                    message_count,
                    steps,
                )));
            }
            _ => {}
        }
        {
            let mut ctx = UpdateCtx {
                turn: &mut turn,
                thread: &mut thread,
                leading: &mut leading,
                env: &env,
                steps: &mut steps,
                message_count: &mut message_count,
                message_ids: &mut message_ids,
            };
            ctx.release_before_wake_echo();
        }
    }
    let stop_after = {
        let mut ctx = UpdateCtx {
            turn: &mut turn,
            thread: &mut thread,
            leading: &mut leading,
            env: &env,
            steps: &mut steps,
            message_count: &mut message_count,
            message_ids: &mut message_ids,
        };
        if ctx.is_event_reply(update_map, state) {
            true
        } else {
            if map_bool(&env, "attemptRetry") {
                ctx.close_retried_attempt();
            }
            if env
                .get("retryUpdate")
                .is_some_and(|value| value.is_object())
            {
                set_field(ctx.turn, "retrying", Value::String("model".to_string()));
                emit_step(
                    ctx.steps,
                    "openbot/turn-progress",
                    json!({
                        "threadId": map_string(ctx.thread, "id"),
                        "turnId": map_string(ctx.turn, "id"),
                        "detail": map_string(ctx.env, "retryStatusText"),
                    }),
                );
            }
            let retrying = ctx
                .turn
                .get("retrying")
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(retrying) = retrying {
                if !state {
                    set_field(ctx.turn, "retrying", Value::Null);
                    emit_step(
                        ctx.steps,
                        "openbot/turn-progress",
                        json!({
                            "threadId": map_string(ctx.thread, "id"),
                            "turnId": map_string(ctx.turn, "id"),
                            "detail": if retrying == "model" {
                                map_string(ctx.env, "recoveredText")
                            } else {
                                map_string(ctx.env, "retryRecoveredText")
                            },
                        }),
                    );
                }
            }
            ctx.apply(&update);
            false
        }
    };
    let _ = stop_after;
    Ok(Value::Object(op_session_turn_result(
        turn,
        thread,
        leading,
        message_ids,
        message_count,
        steps,
    )))
}

fn op_session_turn_result(
    turn: Map<String, Value>,
    thread: Map<String, Value>,
    leading: LeadingState,
    message_ids: Vec<String>,
    message_count: i64,
    steps: Vec<Value>,
) -> Map<String, Value> {
    let mut turn = turn;
    turn.insert("leading".to_string(), leading_json(&leading));
    turn.insert(
        "messageIds".to_string(),
        Value::Array(message_ids.into_iter().map(Value::String).collect()),
    );
    turn.insert("messageCount".to_string(), Value::from(message_count));
    let shown_id = thread.get("shownId").cloned().unwrap_or(Value::Null);
    json!({
        "turn": Value::Object(turn),
        "thread": {
            "shownIds": thread.get("shownIds").cloned().unwrap_or(Value::Array(Vec::new())),
            "shownTail": thread.get("shownTail").cloned().unwrap_or(json!({"text":"","thought":""})),
            "shownId": shown_id,
        },
        "steps": steps,
    })
    .as_object()
    .cloned()
    .unwrap_or_default()
}

fn resolve_posix_path(cwd: &str, path: &str) -> String {
    let joined = if path.starts_with('/') {
        path.to_string()
    } else if cwd.ends_with('/') {
        format!("{cwd}{path}")
    } else {
        format!("{cwd}/{path}")
    };
    let absolute = joined.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for segment in joined.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let joined_parts = parts.join("/");
    if absolute {
        format!("/{joined_parts}")
    } else if joined_parts.is_empty() {
        ".".to_string()
    } else {
        joined_parts
    }
}

fn op_tool_call_key(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::String(tool_call_key(
        text_field(input, "sessionId")?,
        text_field(input, "toolCallId")?,
    )))
}

fn op_best_permission_index(input: &Map<String, Value>) -> Result<Value, String> {
    let options = input
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let accepted = flag(input, "accepted");
    let kinds: Vec<String> = options
        .iter()
        .map(|option| {
            option
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let wanted: &[&str] = if accepted {
        &["allow_once", "allow_always"]
    } else {
        &["reject_once", "reject_always"]
    };
    let mut picked: i64 = -1;
    for kind in wanted {
        if let Some(index) = kinds.iter().position(|candidate| candidate == kind) {
            picked = index as i64;
            break;
        }
    }
    Ok(Value::from(picked))
}

fn op_permission_paths(input: &Map<String, Value>) -> Result<Value, String> {
    let tool_call = input.get("toolCall").and_then(Value::as_object);
    let cwd = input.get("cwd").and_then(Value::as_str);
    let mut paths: Vec<String> = Vec::new();
    if let Some(locations) = tool_call
        .and_then(|record| record.get("locations"))
        .and_then(Value::as_array)
    {
        for location in locations {
            paths.push(
                location
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
        }
    }
    if let Some(content) = tool_call
        .and_then(|record| record.get("content"))
        .and_then(Value::as_array)
    {
        for item in content {
            if item.get("type").and_then(Value::as_str) == Some("diff") {
                paths.push(
                    item.get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                );
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        let resolved = match cwd {
            Some(cwd) => resolve_posix_path(cwd, &path),
            None => path,
        };
        if !out.contains(&resolved) {
            out.push(resolved);
        }
    }
    Ok(Value::Array(out.into_iter().map(Value::String).collect()))
}

fn op_tool_call_paths(input: &Map<String, Value>) -> Result<Value, String> {
    let call = input.get("call").and_then(Value::as_object);
    let mut paths: Vec<String> = Vec::new();
    if let Some(locations) = call
        .and_then(|record| record.get("locations"))
        .and_then(Value::as_array)
    {
        for location in locations {
            if let Some(path) = location.get("path").and_then(Value::as_str) {
                paths.push(path.to_string());
            }
        }
    }
    for raw in [
        call.and_then(|record| record.get("rawInput")),
        input.get("earlierInput"),
    ] {
        if let Some(record) = raw.and_then(Value::as_object) {
            for key in ["TargetFile", "file_path", "path"] {
                if let Some(value) = record.get(key).and_then(Value::as_str) {
                    paths.push(value.to_string());
                }
            }
        }
    }
    Ok(Value::Array(
        normalize_tool_call_paths(paths)
            .into_iter()
            .map(Value::String)
            .collect(),
    ))
}

fn op_printable_input(input: &Map<String, Value>) -> Result<Value, String> {
    let is_string = flag(input, "isString");
    let string_value = input.get("stringValue").and_then(Value::as_str);
    let is_nullish = flag(input, "isNullish");
    let stringified = input.get("stringified").and_then(Value::as_str);
    let fallback = text_of(input, "fallback").unwrap_or("");
    let result = if is_string {
        Some(string_value.unwrap_or("").to_string())
    } else if is_nullish {
        None
    } else if let Some(json) = stringified {
        Some(json.to_string())
    } else {
        Some(fallback.to_string())
    };
    Ok(match result {
        Some(text) => Value::String(text),
        None => Value::Null,
    })
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "acpLogic.toolCallKey" => op_tool_call_key(input)?,
        "acpLogic.bestPermissionIndex" => op_best_permission_index(input)?,
        "acpLogic.permissionPaths" => op_permission_paths(input)?,
        "acpLogic.toolCallPaths" => op_tool_call_paths(input)?,
        "acpLogic.printableInput" => op_printable_input(input)?,
        "acpLogic.readableToolName" => op_readable_tool_name(input)?,
        "acpLogic.cutApprovalInput" => op_cut_approval_input(input)?,
        "acpLogic.endsQuiet" => op_ends_quiet(input)?,
        "acpLogic.isDynamicToolResult" => op_is_dynamic_tool_result(input)?,
        "acpLogic.openReplyMessageId" => op_open_reply_message_id(input)?,
        "acpLogic.isSessionNotFoundError" => op_is_session_not_found(input)?,
        "acpLogic.failureDetail" => op_failure_detail(input)?,
        "acpLogic.dataHttpStatus" => op_data_http_status(input)?,
        "acpLogic.failureText" => op_failure_text(input)?,
        "acpLogic.mcpTargetPlan" => op_mcp_target(input)?,
        "acpLogic.applyTurnUpdate" => op_apply_turn_update(input)?,
        "acpLogic.sessionTurn" => op_session_turn(input)?,
        "acpLogic.closeReplyBeforeSteer" => op_close_reply_before_steer(input)?,
        "acpLogic.completeTurn" => op_complete_turn(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
