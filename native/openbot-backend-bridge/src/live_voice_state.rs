use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const HEARD_LINE_LIMIT: usize = 20;
const VOICE_NAME_LIMIT: usize = 80;
const RELAY_SUMMARY_WORDS: usize = 150;
const LONG_ANSWER_MARK: &str = "[long answer]";
const LONG_ANSWER_FALLBACK: &str = "The agent gave a long answer. It is in the chat.";
const SAME_TURN_REPLY: &str = "The agent answered this request together with the previous one.";

static INSTANCES: LazyLock<Mutex<HashMap<u64, LiveVoiceState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, LiveVoiceState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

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

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn instance_id(input: &Map<String, Value>) -> Result<u64, String> {
    input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn slice_utf16(text: &str, limit: usize) -> String {
    let mut units = 0usize;
    let mut result = String::new();
    for ch in text.chars() {
        let width = ch.len_utf16();
        if units + width > limit {
            break;
        }
        units += width;
        result.push(ch);
    }
    result
}

fn voice_name_normalize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut in_space = false;
    for ch in name.chars() {
        if ch == '"' || ch.is_whitespace() {
            if !in_space && !out.is_empty() {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    js_trim(&out).to_string()
}

fn request_words(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut out = String::new();
    let mut in_run = false;
    for ch in lowered.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            in_run = false;
        } else if !in_run {
            out.push(' ');
            in_run = true;
        }
    }
    out.trim_matches(' ').to_string()
}

fn summary_rules() -> String {
    format!(
        "its most important facts in {RELAY_SUMMARY_WORDS} words or fewer, in the language of the answer. Use only facts from the answer, and never add or change one. Write plain sentences without links, lists, formatting or code. End with one sentence that says that the full answer is in the chat. "
    )
}

fn relay_instructions() -> String {
    format!(
        "You relay requests. For every user request, call ask_agent exactly once with the user's complete request in the user's own words, as the transcript gives them. Do not shorten or summarize it, and add no question of your own. Never answer on your own. The tool result is the agent's answer, and a voice says your reply aloud. If the first line of the result is {LONG_ANSWER_MARK}, the answer is too long for the voice: reply with {}If the result has no such first line, your reply is the complete result, word for word and nothing else: do not shorten it, and do not change its form.",
        summary_rules()
    )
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

fn realtime_start_params(input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?;
    let sdp = text_field(input, "sdp")?;
    let personality = text_field(input, "personality")?;
    let mut params = Map::new();
    params.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    params.insert("outputModality".to_string(), Value::String("audio".to_string()));
    params.insert("transport".to_string(), json!({ "type": "webrtc", "sdp": sdp }));
    params.insert("version".to_string(), Value::String("v3".to_string()));
    params.insert("includeStartupContext".to_string(), Value::Bool(false));
    params.insert(
        "initialItems".to_string(),
        json!([{ "role": "developer", "text": personality }]),
    );
    params.insert("delegationAckFiller".to_string(), Value::Bool(false));
    if let Some(voice) = optional_text(input, "voice").filter(|text| !text.is_empty()) {
        params.insert("voice".to_string(), Value::String(voice.to_string()));
    }
    Ok(Value::Object(params))
}

#[derive(Clone)]
struct LastAsk {
    words: Vec<String>,
    user_lines: u64,
    delivery_id: String,
}

struct UpdateState {
    since: f64,
    texts: HashSet<String>,
}

struct SessionState {
    heard: Vec<Value>,
    answered_turns: HashSet<String>,
    read_updates: HashSet<String>,
    updates: IndexMap<String, UpdateState>,
    last_ask: Option<LastAsk>,
    user_spoke: bool,
    user_line_given: bool,
    user_lines: u64,
}

impl SessionState {
    fn new() -> Self {
        Self {
            heard: Vec::new(),
            answered_turns: HashSet::new(),
            read_updates: HashSet::new(),
            updates: IndexMap::new(),
            last_ask: None,
            user_spoke: false,
            user_line_given: false,
            user_lines: 0,
        }
    }

    fn snapshot(&self) -> Value {
        json!({
            "heard": self.heard,
            "heardLength": self.heard.len(),
            "userSpoke": self.user_spoke,
            "userLineGiven": self.user_line_given,
            "userLines": self.user_lines,
            "lastAsk": self.last_ask.as_ref().map(|ask| json!({
                "words": ask.words,
                "userLines": ask.user_lines,
                "deliveryId": ask.delivery_id,
            })),
        })
    }

    fn push_heard(&mut self, line: Value, shift_heard: bool) {
        self.heard.push(line);
        if shift_heard && !self.heard.is_empty() {
            self.heard.remove(0);
        }
        if self.heard.len() > HEARD_LINE_LIMIT {
            let excess = self.heard.len() - HEARD_LINE_LIMIT;
            self.heard.drain(0..excess);
        }
    }

    fn restore_heard(&mut self, mut lines: Vec<Value>) {
        lines.append(&mut self.heard);
        if lines.len() > HEARD_LINE_LIMIT {
            let excess = lines.len() - HEARD_LINE_LIMIT;
            lines.drain(0..excess);
        }
        self.heard = lines;
    }
}

struct LiveVoiceState {
    starts: HashMap<String, u64>,
    sessions: IndexMap<String, SessionState>,
}

impl LiveVoiceState {
    fn new() -> Self {
        Self {
            starts: HashMap::new(),
            sessions: IndexMap::new(),
        }
    }

    fn start_begin(&mut self, key: &str) -> u64 {
        let entry = self.starts.entry(key.to_string()).or_insert(0);
        *entry += 1;
        *entry
    }

    fn start_matches(&self, key: &str, generation: u64) -> bool {
        self.starts.get(key).copied() == Some(generation)
    }
}

fn answer_settled_op(
    session: &mut SessionState,
    has_request_id: bool,
    success: bool,
    text: &str,
    turn_id: Option<&str>,
) -> Value {
    let repeat = turn_id.is_some_and(|id| session.answered_turns.contains(id));
    if let Some(id) = turn_id {
        session.answered_turns.insert(id.to_string());
    }
    let repeated_reply = repeat && has_request_id;
    let response_success = if repeated_reply { true } else { success };
    let response_text = if repeated_reply {
        SAME_TURN_REPLY
    } else {
        text
    };
    let say_speech = !has_request_id && !repeat;
    json!({
        "respond": has_request_id,
        "responseSuccess": response_success,
        "responseText": response_text,
        "saySpeech": say_speech,
    })
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let suffix = op.strip_prefix("liveVoiceState.").ok_or_else(invalid)?;
    if suffix == "create" {
        let id = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(id, LiveVoiceState::new());
        return value_result(json!({ "instance": id }));
    }
    if suffix == "drop" {
        instances()?.remove(&instance_id(input)?);
        return value_result(Value::Null);
    }
    if suffix == "voiceNameNormalize" {
        return value_result(Value::String(voice_name_normalize(text_field(input, "name")?)));
    }
    if suffix == "voiceNameClip" {
        let name = text_field(input, "name")?;
        return value_result(Value::String(js_trim(&slice_utf16(name, VOICE_NAME_LIMIT)).to_string()));
    }
    if suffix == "relaySetup" {
        return value_result(relay_setup());
    }
    if suffix == "realtimeStartParams" {
        return value_result(realtime_start_params(input)?);
    }
    if suffix == "summaryFallback" {
        let text = text_field(input, "text")?;
        return value_result(Value::String(if text.is_empty() {
            LONG_ANSWER_FALLBACK.to_string()
        } else {
            text.to_string()
        }));
    }
    let id = instance_id(input)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&id).ok_or_else(invalid)?;
    let value = match suffix {
        "startBegin" => Value::from(state.start_begin(optional_text(input, "key").unwrap_or(""))),
        "startMatches" => {
            let key = optional_text(input, "key").unwrap_or("");
            let generation = input.get("generation").and_then(Value::as_u64).unwrap_or(0);
            Value::Bool(state.start_matches(key, generation))
        }
        "sessionCreate" => {
            let session_id = text_field(input, "sessionId")?.to_string();
            state.sessions.insert(session_id, SessionState::new());
            Value::Null
        }
        "sessionRemove" => {
            let session_id = text_field(input, "sessionId")?;
            state.sessions.shift_remove(session_id);
            Value::Null
        }
        "sessionSnapshot" => {
            let session_id = text_field(input, "sessionId")?;
            state
                .sessions
                .get(session_id)
                .map_or(Value::Null, SessionState::snapshot)
        }
        "sessionUpdateFlags" => {
            let session_id = text_field(input, "sessionId")?;
            let Some(session) = state.sessions.get_mut(session_id) else {
                return value_result(Value::Null);
            };
            if let Some(flag) = input.get("userSpoke").and_then(Value::as_bool) {
                session.user_spoke = flag;
            }
            if let Some(flag) = input.get("userLineGiven").and_then(Value::as_bool) {
                session.user_line_given = flag;
            }
            if input.get("incrementUserLines").and_then(Value::as_bool) == Some(true) {
                session.user_lines += 1;
            }
            session.snapshot()
        }
        "heardDrain" => {
            let session_id = text_field(input, "sessionId")?;
            match state.sessions.get_mut(session_id) {
                Some(session) => Value::Array(std::mem::take(&mut session.heard)),
                None => Value::Array(Vec::new()),
            }
        }
        "heardPush" => {
            let session_id = text_field(input, "sessionId")?;
            let line = input.get("line").cloned().ok_or_else(invalid)?;
            let shift_heard = input
                .get("shiftHeard")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(session) = state.sessions.get_mut(session_id) {
                session.push_heard(line, shift_heard);
            }
            Value::Null
        }
        "heardRestore" => {
            let session_id = text_field(input, "sessionId")?;
            let lines = input
                .get("lines")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(invalid)?;
            if let Some(session) = state.sessions.get_mut(session_id) {
                session.restore_heard(lines);
            }
            Value::Null
        }
        "answeredTurnDelete" => {
            let session_id = text_field(input, "sessionId")?;
            let turn_id = text_field(input, "turnId")?;
            let deleted = state
                .sessions
                .get_mut(session_id)
                .is_some_and(|session| session.answered_turns.remove(turn_id));
            Value::Bool(deleted)
        }
        "lastAskSet" => {
            let session_id = text_field(input, "sessionId")?;
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            let user_lines = input.get("userLines").and_then(Value::as_u64).unwrap_or(0);
            let words = input
                .get("words")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if let Some(session) = state.sessions.get_mut(session_id) {
                session.last_ask = Some(LastAsk {
                    words,
                    user_lines,
                    delivery_id,
                });
            }
            Value::Null
        }
        "repeatedAskCheck" => {
            let session_id = text_field(input, "sessionId")?;
            let text = text_field(input, "text")?;
            let Some(session) = state.sessions.get(session_id) else {
                return value_result(Value::Null);
            };
            let Some(last) = &session.last_ask else {
                return value_result(Value::Null);
            };
            let words = request_words(text);
            if last.user_lines == session.user_lines && last.words.contains(&words) {
                Value::String(last.delivery_id.clone())
            } else {
                Value::Null
            }
        }
        "answerSettled" => {
            let session_id = text_field(input, "sessionId")?;
            let has_request_id = input
                .get("hasRequestId")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let reply = input
                .get("reply")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let success = reply
                .get("success")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let text = reply.get("text").and_then(Value::as_str).unwrap_or("");
            let turn_id = reply.get("turnId").and_then(Value::as_str);
            match state.sessions.get_mut(session_id) {
                Some(session) => answer_settled_op(session, has_request_id, success, text, turn_id),
                None => Value::Null,
            }
        }
        "updatesCreate" => {
            let session_id = text_field(input, "sessionId")?;
            let delivery_id = text_field(input, "deliveryId")?.to_string();
            let since = input.get("since").and_then(Value::as_f64).unwrap_or(0.0);
            if let Some(session) = state.sessions.get_mut(session_id) {
                session.updates.insert(
                    delivery_id,
                    UpdateState {
                        since,
                        texts: HashSet::new(),
                    },
                );
            }
            Value::Null
        }
        "updatesList" => {
            let session_id = text_field(input, "sessionId")?;
            let entries = match state.sessions.get(session_id) {
                Some(session) => session
                    .updates
                    .iter()
                    .map(|(delivery_id, update)| {
                        json!({
                            "deliveryId": delivery_id,
                            "since": update.since,
                            "texts": update.texts.iter().cloned().collect::<Vec<_>>(),
                        })
                    })
                    .collect(),
                None => Vec::new(),
            };
            Value::Array(entries)
        }
        "updatesMarkRead" => {
            let session_id = text_field(input, "sessionId")?;
            let message_id = text_field(input, "messageId")?.to_string();
            let delivery_id = optional_text(input, "deliveryId");
            let text_key = optional_text(input, "textKey");
            if let Some(session) = state.sessions.get_mut(session_id) {
                session.read_updates.insert(message_id);
                if let (Some(delivery_id), Some(text_key)) = (delivery_id, text_key)
                    && let Some(update) = session.updates.get_mut(delivery_id)
                {
                    update.texts.insert(text_key.to_string());
                }
            }
            Value::Null
        }
        "readUpdateHas" => {
            let session_id = text_field(input, "sessionId")?;
            let message_id = text_field(input, "messageId")?;
            Value::Bool(
                state
                    .sessions
                    .get(session_id)
                    .is_some_and(|session| session.read_updates.contains(message_id)),
            )
        }
        "updatesDelete" => {
            let session_id = text_field(input, "sessionId")?;
            let delivery_id = text_field(input, "deliveryId")?;
            let existed = state
                .sessions
                .get_mut(session_id)
                .is_some_and(|session| session.updates.shift_remove(delivery_id).is_some());
            Value::Bool(existed)
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
