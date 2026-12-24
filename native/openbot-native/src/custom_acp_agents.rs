use indexmap::IndexMap;
use ring::digest::{SHA256, digest as sha256_digest};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::ffi::c_char;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

static ROUTERS: LazyLock<Mutex<HashMap<u64, Router>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_ROUTER: AtomicU64 = AtomicU64::new(1);

fn is_word_char(item: char) -> bool {
    item.is_ascii_alphanumeric() || item == '_'
}

fn contains_case_insensitive(chars: &[char], needle: &str) -> bool {
    let wanted: Vec<char> = needle.chars().collect();
    if wanted.is_empty() || chars.len() < wanted.len() {
        return false;
    }
    (0..=chars.len() - wanted.len()).any(|start| {
        chars[start..start + wanted.len()]
            .iter()
            .zip(wanted.iter())
            .all(|(left, right)| left.to_lowercase().eq(right.to_lowercase()))
    })
}

fn is_denied_write(message: &str) -> bool {
    let chars: Vec<char> = message.chars().collect();
    let mut from = 0;
    while let Some(position) = (from..chars.len()).find(|start| {
        chars[*start..].len() >= 5
            && chars[*start..*start + 5]
                .iter()
                .zip("eperm".chars())
                .all(|(left, right)| left.to_lowercase().eq(right.to_lowercase()))
    }) {
        let before_ok = position == 0 || !is_word_char(chars[position - 1]);
        let after_ok = position + 5 >= chars.len() || !is_word_char(chars[position + 5]);
        if before_ok && after_ok {
            return true;
        }
        from = position + 1;
    }
    contains_case_insensitive(&chars, "operation not permitted")
        || contains_case_insensitive(&chars, "attempt to write a readonly database")
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn json_result(value: Value) -> Result<Value, String> {
    let text = serde_json::to_string(&value).map_err(|_| "invalidRequest".to_string())?;
    value_result(Value::String(text))
}

fn empty_result() -> Result<Value, String> {
    Ok(Value::Object(Map::new()))
}

fn flag(request: &Value, key: &str) -> bool {
    request.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn js_get_string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn optional_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn required_cwd(params: &Value) -> Option<String> {
    js_get_string(params, "cwd")
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn is_custom_agent_id(value: &str) -> bool {
    if value.is_empty() || value.len() > 40 {
        return false;
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    if !chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-') {
        return false;
    }
    !matches!(
        value,
        "codex" | "claude" | "grok" | "opencode" | "antigravity" | "acp" | "custom"
    )
}

fn custom_agent_id_of_model(model: &str) -> Option<String> {
    let slash = model.find('/')?;
    if slash == 0 {
        return None;
    }
    let id = &model[..slash];
    is_custom_agent_id(id).then(|| id.to_string())
}

fn session_agent(value: &str) -> Option<String> {
    let colon = value.find(':')?;
    if colon == 0 || colon == value.len() - 1 {
        return None;
    }
    let agent = &value[..colon];
    is_custom_agent_id(agent).then(|| agent.to_string())
}

fn folder_tag(folder: &str) -> String {
    let digest = sha256_digest(&SHA256, folder.as_bytes());
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(12);
    for byte in digest.as_ref().iter().take(6) {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}

fn child_key(agent_id: &str, folder: Option<&str>) -> String {
    format!("{}\0{}", agent_id, folder.unwrap_or(""))
}

fn folder_of_child_key(key: &str) -> Option<String> {
    let index = key.find('\0').map_or(0, |position| position + 1);
    let folder = &key[index..];
    if folder.is_empty() {
        None
    } else {
        Some(folder.to_string())
    }
}

fn own_session_id(thread_id: &str, agent_id: &str, folder: &str) -> String {
    let tagged = format!("{agent_id}:{}:", folder_tag(folder));
    if let Some(rest) = thread_id.strip_prefix(&tagged) {
        rest.to_string()
    } else {
        let skip = agent_id.len() + 1;
        if thread_id.len() <= skip {
            String::new()
        } else {
            thread_id[skip..].to_string()
        }
    }
}

fn is_agent_model(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if value.chars().count() > 160 || !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|ch| {
        ch.is_ascii_alphanumeric()
            || matches!(ch, '.' | '_' | ':' | '/' | '[' | ']' | ',' | '=' | '-')
    })
}

fn base64_url_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (first << 16) | (second << 8) | third;
        out.push(ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((triple >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(triple & 63) as usize] as char);
        }
    }
    out.replace('+', "-").replace('/', "_")
}

fn base64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some((byte - b'A') as u32),
        b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
        b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
        b'-' | b'+' => Some(62),
        b'_' | b'/' => Some(63),
        _ => None,
    }
}

fn base64_url_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        let Some(value) = base64_value(byte) else {
            continue;
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

fn encoded_model_id(prefix: &str, value: &str) -> String {
    let plain = format!("{prefix}{value}");
    if is_agent_model(&plain) && !value.starts_with("b64:") {
        plain
    } else {
        format!("{prefix}b64:{}", base64_url_encode(value.as_bytes()))
    }
}

fn provider_model_value(model: &str) -> Option<String> {
    match model.strip_prefix("b64:") {
        Some(payload) => String::from_utf8(base64_url_decode(payload)).ok(),
        None => Some(model.to_string()),
    }
}

fn for_child_record(
    params: &Value,
    session_id: Option<&str>,
    agent_model: &str,
    default_model: &str,
) -> Value {
    let record = params.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    for (key, entry) in record {
        if key != "model" {
            out.insert(key, entry);
        }
    }
    if let Some(session) = session_id {
        out.insert("threadId".to_string(), Value::String(session.to_string()));
    }
    if !agent_model.is_empty() && agent_model != default_model {
        out.insert("model".to_string(), Value::String(agent_model.to_string()));
    }
    Value::Object(out)
}

fn for_child_from_params(params: &Value, session_id: Option<&str>) -> Value {
    let model = params
        .as_object()
        .and_then(|record| record.get("model"))
        .and_then(Value::as_str);
    let agent_model = match model {
        Some(text) => {
            let start = text.find('/').map_or(0, |index| index + 1);
            provider_model_value(&text[start..]).unwrap_or_default()
        }
        None => String::new(),
    };
    for_child_record(params, session_id, &agent_model, "default")
}

fn routed_models_from_data(
    config_id: &str,
    config_name: &str,
    steers_turns: bool,
    data: &[Value],
) -> Vec<Value> {
    let mut out = Vec::new();
    if data.is_empty() {
        let mut entry = Map::new();
        entry.insert(
            "model".to_string(),
            Value::String(format!("{config_id}/default")),
        );
        entry.insert(
            "displayName".to_string(),
            Value::String(config_name.to_string()),
        );
        if steers_turns {
            entry.insert("steersTurns".to_string(), Value::Bool(true));
        }
        out.push(Value::Object(entry));
        return out;
    }
    for item in data {
        let item_record = item.as_object();
        let model_raw = item_record
            .and_then(|record| record.get("model"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let model = js_trim(model_raw).to_string();
        let encoded_id = if model.is_empty() {
            String::new()
        } else {
            encoded_model_id(&format!("{config_id}/"), &model)
        };
        let display_part = item_record
            .and_then(|record| record.get("displayName"))
            .and_then(Value::as_str)
            .unwrap_or(&model)
            .to_string();
        if model.is_empty() || !is_agent_model(&encoded_id) {
            continue;
        }
        let Some(mut entry) = item_record.cloned() else {
            continue;
        };
        entry.insert("model".to_string(), Value::String(encoded_id));
        entry.insert(
            "displayName".to_string(),
            Value::String(format!("{config_name}/{display_part}")),
        );
        if steers_turns {
            entry.insert("steersTurns".to_string(), Value::Bool(true));
        }
        out.push(Value::Object(entry));
    }
    out
}

fn normalize_agent_name(command: &str) -> String {
    let trimmed = command.trim_end_matches(['/', '\\']);
    let base = match trimmed.rfind(['/', '\\']) {
        Some(index) => &trimmed[index + 1..],
        None => trimmed,
    };
    let lowered = base.to_lowercase();
    for extension in [".exe", ".cmd", ".bat"] {
        if let Some(stripped) = lowered.strip_suffix(extension) {
            return stripped.to_string();
        }
    }
    lowered
}

fn source_has_config(source: &Value, agent_id: &str) -> bool {
    source.as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item.get("id").and_then(Value::as_str) == Some(agent_id))
    })
}

fn redact_text(source: &Value, text: &str) -> String {
    let mut result = text.to_string();
    let Some(configs) = source.as_array() else {
        return result;
    };
    for config in configs {
        let Some(env) = config.get("env").and_then(Value::as_array) else {
            continue;
        };
        for entry in env {
            let Some(value) = entry.get("value").and_then(Value::as_str) else {
                continue;
            };
            if value.encode_utf16().count() < 4 {
                continue;
            }
            result = result.replace(value, "[redacted]");
        }
    }
    result
}

fn valid_agent_args(args: &Value) -> bool {
    let Some(items) = args.as_array() else {
        return false;
    };
    items.len() <= 32
        && items.iter().all(|item| {
            item.as_str().is_some_and(|text| {
                text.chars().count() <= 1024
                    && !text.bytes().any(|byte| matches!(byte, 0 | b'\r' | b'\n'))
            })
        })
}

fn lowercase_extension(path: &str) -> String {
    let base = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string();
    match base.rfind('.') {
        Some(index) if index > 0 => base[index..].to_lowercase(),
        _ => String::new(),
    }
}

fn valid_windows_script(executable: &str, args: &Value, platform: &str) -> bool {
    let applicable = platform == "win32"
        && matches!(lowercase_extension(executable).as_str(), ".cmd" | ".bat");
    if !applicable {
        return true;
    }
    if executable.contains('"') {
        return false;
    }
    let Some(items) = args.as_array() else {
        return false;
    };
    items.iter().all(|item| {
        item.as_str().is_some_and(|text| {
            !text.is_empty()
                && text.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(
                            byte,
                            b'_' | b'.' | b',' | b':' | b'=' | b'@' | b'+' | b'/' | b'\\' | b'-'
                        )
                })
        })
    })
}

#[derive(Clone)]
struct ChildInfo {
    agent_id: String,
    folder: Option<String>,
    prefix: String,
}

struct Session {
    child_id: u64,
    session_id: String,
    plan_token: Option<u64>,
}

struct PendingRequest {
    child_id: u64,
    request_id: Value,
}

#[derive(Clone)]
enum PlanKind {
    ThreadStart {
        agent_id: String,
        cwd: String,
    },
    ThreadResume {
        thread_id: String,
        session_id: String,
    },
    ThreadRead {
        thread_id: String,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryPhase {
    ProviderOnlyComplete,
    StoredThenCompleteOrChild,
    StoredComplete,
    CompleteThenStoredOrChild,
    CompleteStored,
    TailStored,
    Child,
    Done,
}

struct HistoryPlanState {
    phase: HistoryPhase,
    provider_only: bool,
    has_read: bool,
    has_complete: bool,
    durable_replay: bool,
    agent_id: Option<String>,
    cwd: Option<String>,
    key: Option<String>,
    started_for_import: bool,
    session_id: Option<String>,
}

#[derive(Default)]
struct HistoryTurns {
    turns: IndexMap<String, Map<String, Value>>,
    seen: HashMap<String, HashSet<String>>,
}

#[derive(Default)]
struct Router {
    running: bool,
    confined: bool,
    workspace_hint: String,
    next_child: u64,
    children: HashMap<u64, ChildInfo>,
    next_request: u64,
    requests: IndexMap<String, PendingRequest>,
    sessions: IndexMap<String, Session>,
    session_keys: HashSet<String>,
    history_readers: HashMap<u64, usize>,
    import_children: HashSet<u64>,
    last_models: HashMap<String, Vec<Value>>,
    late_models: HashSet<String>,
    next_plan: u64,
    plans: HashMap<u64, PlanKind>,
    next_history: u64,
    history_plans: HashMap<u64, HistoryPlanState>,
    next_turns: u64,
    turn_accumulators: HashMap<u64, HistoryTurns>,
}

impl Router {
    fn route_session_id(&self, child_id: u64, session_id: &str) -> String {
        for (thread_id, held) in &self.sessions {
            if held.child_id == child_id && held.session_id == session_id {
                return thread_id.clone();
            }
        }
        let prefix = self
            .children
            .get(&child_id)
            .map(|child| child.prefix.as_str())
            .unwrap_or("");
        format!("{prefix}:{session_id}")
    }

    fn drop_requests_of(&mut self, child_id: u64) {
        self.requests.retain(|_, request| request.child_id != child_id);
    }
}

fn with_router<T>(
    instance: u64,
    operation: impl FnOnce(&mut Router) -> Result<T, String>,
) -> Result<T, String> {
    let mut routers = ROUTERS
        .lock()
        .map_err(|_| "invalidRequest".to_string())?;
    let router = routers
        .get_mut(&instance)
        .ok_or_else(|| "invalidRequest".to_string())?;
    operation(router)
}

fn ca_op_for_child(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let params = record.get("params").cloned().unwrap_or(Value::Null);
    let session_id = record.get("sessionId").and_then(Value::as_str);
    let agent_model = record
        .get("agentModel")
        .and_then(Value::as_str)
        .unwrap_or("");
    let default_model = record
        .get("defaultModel")
        .and_then(Value::as_str)
        .unwrap_or("");
    let out = for_child_record(&params, session_id, agent_model, default_model);
    value_result(out)
}

fn ca_op_workspace_hint(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = record.get("message").and_then(Value::as_str).unwrap_or("");
    let trimmed = message.trim_end();
    let cleaned = trimmed.strip_suffix('.').unwrap_or(trimmed);
    value_result(Value::String(cleaned.to_string()))
}

fn ca_op_routed_models(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let flag_value = record.get("steersTurns") == Some(&Value::Bool(true));
    let items = record
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if items.is_empty() {
        let mut entry = Map::new();
        entry.insert(
            "model".to_string(),
            Value::String(format!("{}/{}", text_of("configId"), text_of("defaultModel"))),
        );
        entry.insert(
            "displayName".to_string(),
            Value::String(text_of("configName")),
        );
        if flag_value {
            entry.insert("steersTurns".to_string(), Value::Bool(true));
        }
        out.push(Value::Object(entry));
    } else {
        for item in &items {
            if item.get("valid") != Some(&Value::Bool(true)) {
                continue;
            }
            let Some(mut entry) = item.get("item").and_then(Value::as_object).cloned() else {
                continue;
            };
            entry.insert(
                "model".to_string(),
                Value::String(
                    item.get("encodedId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            entry.insert(
                "displayName".to_string(),
                Value::String(format!(
                    "{}/{}",
                    text_of("configName"),
                    item.get("displayPart")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                )),
            );
            if flag_value {
                entry.insert("steersTurns".to_string(), Value::Bool(true));
            }
            out.push(Value::Object(entry));
        }
    }
    value_result(Value::Array(out))
}

fn op_state_create(request: &Value) -> Result<Value, String> {
    let mut router = Router::default();
    router.confined = flag(request, "confined");
    router.workspace_hint = request
        .get("hint")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let id = NEXT_ROUTER.fetch_add(1, Ordering::Relaxed);
    ROUTERS
        .lock()
        .map_err(|_| "invalidRequest".to_string())?
        .insert(id, router);
    value_result(Value::from(id))
}

fn op_state_drop(request: &Value) -> Result<Value, String> {
    let Some(instance) = request.get("instance").and_then(Value::as_u64) else {
        return empty_result();
    };
    if let Ok(mut routers) = ROUTERS.lock() {
        routers.remove(&instance);
    }
    empty_result()
}

fn op_state_running(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| value_result(Value::Bool(router.running)))
}

fn op_state_start(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        router.running = true;
        empty_result()
    })
}

fn op_state_stop(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        router.running = false;
        router.late_models.clear();
        router.sessions.clear();
        router.session_keys.clear();
        router.requests.clear();
        router.plans.clear();
        router.history_plans.clear();
        router.turn_accumulators.clear();
        empty_result()
    })
}

fn op_child_key(request: &Value) -> Result<Value, String> {
    let agent_id = request
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let folder = optional_string(request.get("folder"));
    value_result(Value::String(child_key(agent_id, folder.as_deref())))
}

fn op_folder_of_child_key(request: &Value) -> Result<Value, String> {
    let key = request.get("key").and_then(Value::as_str).unwrap_or("");
    value_result(
        folder_of_child_key(key)
            .map(Value::String)
            .unwrap_or(Value::Null),
    )
}

fn op_redact(request: &Value) -> Result<Value, String> {
    let source = request.get("source").cloned().unwrap_or(Value::Null);
    let text = request.get("text").and_then(Value::as_str).unwrap_or("");
    value_result(Value::String(redact_text(&source, text)))
}

fn op_denied_write(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let message = request.get("message").and_then(Value::as_str).unwrap_or("");
    with_router(instance, |router| {
        let denied = router.confined
            && is_denied_write(message)
            && !message.contains(&router.workspace_hint);
        value_result(Value::Bool(denied))
    })
}

fn op_model_agent(request: &Value) -> Result<Value, String> {
    let model = request.get("model").and_then(Value::as_str).unwrap_or("");
    value_result(
        custom_agent_id_of_model(model)
            .map(Value::String)
            .unwrap_or(Value::Null),
    )
}

fn op_flavor_flag(request: &Value) -> Result<Value, String> {
    let kind = request.get("kind").and_then(Value::as_str).unwrap_or("");
    let key = request.get("key").and_then(Value::as_str).unwrap_or("");
    let source = request.get("source").cloned().unwrap_or(Value::Null);
    let agent_id = match kind {
        "catalogAsMcpTools" | "toolCallRunsHiddenMcpTools" | "openCodeExecute" => {
            custom_agent_id_of_model(key)
        }
        _ => session_agent(key),
    };
    let Some(agent_id) = agent_id else {
        return value_result(Value::Bool(false));
    };
    let Some(config) = source.as_array().and_then(|items| {
        items
            .iter()
            .find(|item| item.get("id").and_then(Value::as_str) == Some(agent_id.as_str()))
    }) else {
        return value_result(Value::Bool(false));
    };
    let command = config
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("");
    let name = normalize_agent_name(command);
    let answer = match kind {
        "mcpToolsFixedAtStart" => name == "kimi",
        "compactsItself" => name == "devin",
        "quietAnswerMarker" | "catalogAsMcpTools" => name == "hermes",
        "toolCallRunsHiddenMcpTools" => matches!(
            name.as_str(),
            "agy" | "antigravity" | "antigravity-acp" | "agy-acp-server"
        ),
        "openCodeExecute" => name == "opencode",
        _ => false,
    };
    value_result(Value::Bool(answer))
}

fn op_start_plan(request: &Value) -> Result<Value, String> {
    let source = request.get("source").cloned().unwrap_or(Value::Null);
    let agent_id = request.get("agentId").and_then(Value::as_str).unwrap_or("");
    let texts = request.get("texts").cloned().unwrap_or(Value::Null);
    let missing = texts
        .get("missing")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let args_error = texts
        .get("args")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let Some((index, config)) = source.as_array().and_then(|items| {
        items
            .iter()
            .enumerate()
            .find(|(_, item)| item.get("id").and_then(Value::as_str) == Some(agent_id))
    }) else {
        return json_result(json!({"configIndex": 0, "error": missing}));
    };
    let args = config
        .get("args")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    if !valid_agent_args(&args) {
        return json_result(json!({"configIndex": index, "error": args_error}));
    }
    json_result(json!({"configIndex": index, "error": null}))
}

fn op_executable_plan(request: &Value) -> Result<Value, String> {
    let executable = request
        .get("executable")
        .and_then(Value::as_str)
        .unwrap_or("");
    let args = request
        .get("args")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let platform = request
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("");
    let windows_script = request
        .get("windowsScript")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let error = if valid_windows_script(executable, &args, platform) {
        Value::Null
    } else {
        Value::String(windows_script)
    };
    json_result(json!({"error": error}))
}

fn op_register_child(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = request
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let folder = optional_string(request.get("folder"));
    with_router(instance, |router| {
        router.next_child += 1;
        let child_id = router.next_child;
        let prefix = match folder.as_deref() {
            Some(value) => format!("{}:{}", agent_id, folder_tag(value)),
            None => agent_id.clone(),
        };
        router.children.insert(
            child_id,
            ChildInfo {
                agent_id,
                folder,
                prefix,
            },
        );
        value_result(Value::from(child_id))
    })
}

fn op_unregister_child(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        router.children.remove(&child_id);
        router.drop_requests_of(child_id);
        empty_result()
    })
}

fn op_route_session_id(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let session_id = request
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("");
    with_router(instance, |router| {
        value_result(Value::String(
            router.route_session_id(child_id, session_id),
        ))
    })
}

fn op_register_request(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = request
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let inner_id = request.get("requestId").cloned().unwrap_or(Value::Null);
    with_router(instance, |router| {
        router.next_request += 1;
        let id = format!("{}:{}", agent_id, router.next_request);
        router.requests.insert(
            id.clone(),
            PendingRequest {
                child_id,
                request_id: inner_id,
            },
        );
        value_result(Value::String(id))
    })
}

fn request_key(id: &Value) -> String {
    match id {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn op_take_request(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let key = request_key(&id);
    with_router(instance, |router| {
        let pending = router.requests.shift_remove(&key);
        let value = match pending {
            Some(entry) => json!({"childId": entry.child_id, "requestId": entry.request_id}),
            None => Value::Null,
        };
        json_result(json!({"pending": value}))
    })
}

fn fail_plan(message: String) -> Result<Value, String> {
    json_result(json!({"action": "error", "message": message}))
}

fn routed_agent(params: &Value) -> Result<String, String> {
    let thread_id = js_get_string(params, "threadId").unwrap_or("");
    let Some(agent_id) = session_agent(thread_id) else {
        return Err(format!("Unknown ACP session: {thread_id}"));
    };
    if let Some(model) = js_get_string(params, "model") {
        if !model.is_empty() && custom_agent_id_of_model(model).as_deref() != Some(&agent_id) {
            return Err(format!("Unknown ACP session: {thread_id}"));
        }
    }
    Ok(agent_id)
}

fn op_request_plan(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let source = request.get("source").cloned().unwrap_or(Value::Null);
    let missing_agent = request
        .get("missingAgent")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    with_router(instance, |router| {
        if !router.running {
            return fail_plan("ACP client is not running.".to_string());
        }
        match method.as_str() {
            "initialize" | "thread/compact/start" => {
                json_result(json!({"action": "local", "response": {}}))
            }
            "account/read" => {
                let has_agents = source.as_array().is_some_and(|items| !items.is_empty());
                let response = if has_agents {
                    json!({"account": {"type": "acp", "email": null, "planType": null}, "requiresOpenaiAuth": false})
                } else {
                    json!({"account": null, "requiresOpenaiAuth": false})
                };
                json_result(json!({"action": "local", "response": response}))
            }
            "account/rateLimits/read" => json_result(json!({
                "action": "local",
                "response": {"rateLimits": null, "rateLimitsByLimitId": null}
            })),
            "plugin/list" => {
                json_result(json!({"action": "local", "response": {"marketplaces": []}}))
            }
            "model/list" => json_result(json!({"action": "models"})),
            "thread/start" => {
                let model = js_get_string(&params, "model").unwrap_or("");
                let Some(agent_id) = custom_agent_id_of_model(model) else {
                    return fail_plan(missing_agent);
                };
                let Some(cwd) = required_cwd(&params) else {
                    return fail_plan("cwd is required.".to_string());
                };
                router
                    .session_keys
                    .insert(child_key(&agent_id, Some(&cwd)));
                let child_params = for_child_from_params(&params, None);
                router.next_plan += 1;
                let token = router.next_plan;
                router.plans.insert(
                    token,
                    PlanKind::ThreadStart {
                        agent_id: agent_id.clone(),
                        cwd: cwd.clone(),
                    },
                );
                json_result(json!({
                    "action": "childRecord",
                    "token": token,
                    "childId": null,
                    "agentId": agent_id,
                    "folder": cwd,
                    "method": method,
                    "params": child_params
                }))
            }
            "thread/resume" => {
                let thread_id = js_get_string(&params, "threadId")
                    .unwrap_or("")
                    .to_string();
                let agent_id = match routed_agent(&params) {
                    Ok(value) => value,
                    Err(message) => return fail_plan(message),
                };
                let Some(cwd) = required_cwd(&params) else {
                    return fail_plan("cwd is required.".to_string());
                };
                router
                    .session_keys
                    .insert(child_key(&agent_id, Some(&cwd)));
                let session_id = own_session_id(&thread_id, &agent_id, &cwd);
                let child_params = for_child_from_params(&params, Some(&session_id));
                router.next_plan += 1;
                let token = router.next_plan;
                router.plans.insert(
                    token,
                    PlanKind::ThreadResume {
                        thread_id,
                        session_id,
                    },
                );
                json_result(json!({
                    "action": "childRecord",
                    "token": token,
                    "childId": null,
                    "agentId": agent_id,
                    "folder": cwd,
                    "method": method,
                    "params": child_params
                }))
            }
            "thread/read" => {
                let thread_id = js_get_string(&params, "threadId")
                    .unwrap_or("")
                    .to_string();
                let include_turns = params
                    .as_object()
                    .and_then(|record| record.get("includeTurns"))
                    == Some(&Value::Bool(true));
                if include_turns {
                    let cwd = js_get_string(&params, "cwd").map(str::to_string);
                    router.next_turns += 1;
                    let history_id = router.next_turns;
                    router
                        .turn_accumulators
                        .insert(history_id, HistoryTurns::default());
                    return json_result(json!({
                        "action": "turns",
                        "historyId": history_id,
                        "threadId": thread_id,
                        "cwd": cwd.map_or(Value::Null, Value::String)
                    }));
                }
                let Some(agent_id) = session_agent(&thread_id)
                    .filter(|agent| source_has_config(&source, agent))
                else {
                    return json_result(json!({
                        "action": "local",
                        "response": {"thread": {"id": thread_id, "turns": []}}
                    }));
                };
                if let Some(held) = router.sessions.get(&thread_id) {
                    let child_id = held.child_id;
                    let session_id = held.session_id.clone();
                    let Some(info) = router.children.get(&child_id) else {
                        return fail_plan(format!("Unknown ACP session: {thread_id}"));
                    };
                    let child_params = for_child_from_params(&params, Some(&session_id));
                    router.next_plan += 1;
                    let token = router.next_plan;
                    router.plans.insert(
                        token,
                        PlanKind::ThreadRead {
                            thread_id: thread_id.clone(),
                        },
                    );
                    return json_result(json!({
                        "action": "childRecord",
                        "token": token,
                        "childId": child_id,
                        "agentId": info.agent_id,
                        "folder": info.folder,
                        "method": method,
                        "params": child_params
                    }));
                }
                let cwd = js_get_string(&params, "cwd").unwrap_or("");
                if cwd.is_empty() {
                    return json_result(json!({
                        "action": "local",
                        "response": {"thread": {"id": thread_id, "turns": []}}
                    }));
                }
                let session_id = own_session_id(&thread_id, &agent_id, cwd);
                let child_params = for_child_from_params(&params, Some(&session_id));
                router.next_plan += 1;
                let token = router.next_plan;
                router.plans.insert(
                    token,
                    PlanKind::ThreadRead {
                        thread_id: thread_id.clone(),
                    },
                );
                json_result(json!({
                    "action": "childRecord",
                    "token": token,
                    "childId": null,
                    "agentId": agent_id,
                    "folder": cwd,
                    "method": method,
                    "params": child_params
                }))
            }
            "turn/start" | "turn/steer" => {
                let thread_id = js_get_string(&params, "threadId").unwrap_or("");
                if let Err(message) = routed_agent(&params) {
                    return fail_plan(message);
                }
                let Some(held) = router.sessions.get(thread_id) else {
                    return fail_plan(format!("Unknown ACP session: {thread_id}"));
                };
                let child_id = held.child_id;
                let session_id = held.session_id.clone();
                let child_params = for_child_from_params(&params, Some(&session_id));
                json_result(json!({
                    "action": "childDecode",
                    "childId": child_id,
                    "method": method,
                    "params": child_params
                }))
            }
            "turn/interrupt" => {
                let thread_id = js_get_string(&params, "threadId").unwrap_or("");
                if let Some(held) = router.sessions.get(thread_id) {
                    let child_id = held.child_id;
                    let session_id = held.session_id.clone();
                    let child_params = for_child_from_params(&params, Some(&session_id));
                    return json_result(json!({
                        "action": "childDecode",
                        "childId": child_id,
                        "method": method,
                        "params": child_params
                    }));
                }
                json_result(json!({"action": "local", "response": {}}))
            }
            _ => fail_plan(format!("ACP adapter does not implement {method}.")),
        }
    })
}

fn op_request_ready(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let token = request
        .get("token")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        let plan = router.plans.get(&token).cloned();
        if let Some(PlanKind::ThreadResume {
            thread_id,
            session_id,
        }) = plan
        {
            router.sessions.insert(
                thread_id,
                Session {
                    child_id,
                    session_id,
                    plan_token: Some(token),
                },
            );
        }
        empty_result()
    })
}

fn response_thread_id(response: &Value) -> Option<String> {
    response
        .get("thread")
        .and_then(Value::as_object)
        .and_then(|thread| thread.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn set_response_thread_id(response: &mut Value, new_id: String) {
    if let Some(thread) = response.get_mut("thread").and_then(Value::as_object_mut) {
        if thread.get("id").and_then(Value::as_str).is_some() {
            thread.insert("id".to_string(), Value::String(new_id));
        }
    }
}

fn op_request_finish(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let token = request
        .get("token")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut response = request.get("response").cloned().unwrap_or(Value::Null);
    with_router(instance, |router| {
        if let Some(plan) = router.plans.remove(&token) {
            match plan {
                PlanKind::ThreadStart { agent_id, cwd } => {
                    if let Some(session_id) = response_thread_id(&response) {
                        let thread_id = format!(
                            "{}:{}:{}",
                            agent_id,
                            folder_tag(&cwd),
                            session_id
                        );
                        set_response_thread_id(&mut response, thread_id.clone());
                        router.sessions.insert(
                            thread_id,
                            Session {
                                child_id,
                                session_id,
                                plan_token: None,
                            },
                        );
                    }
                }
                PlanKind::ThreadResume { thread_id, .. }
                | PlanKind::ThreadRead { thread_id } => {
                    if response_thread_id(&response).is_some() {
                        set_response_thread_id(&mut response, thread_id);
                    }
                }
            }
        }
        json_result(json!({"response": response}))
    })
}

fn op_request_abort(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let token = request
        .get("token")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        router.plans.remove(&token);
        let thread = router
            .sessions
            .iter()
            .find(|(_, session)| session.plan_token == Some(token))
            .map(|(thread_id, _)| thread_id.clone());
        if let Some(thread_id) = thread {
            router.sessions.shift_remove(&thread_id);
        }
        empty_result()
    })
}

fn op_child_exited(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let key = request
        .get("key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let folder_null = flag(request, "folderNull");
    let current_matches = flag(request, "currentMatches");
    let same_pending = flag(request, "samePending");
    with_router(instance, |router| {
        if !current_matches || !router.running {
            return json_result(json!({"deleteChild": false, "exit": false}));
        }
        if folder_null || !router.session_keys.contains(&key) {
            router.drop_requests_of(child_id);
            router.children.remove(&child_id);
            return json_result(json!({"deleteChild": same_pending, "exit": false}));
        }
        router.running = false;
        json_result(json!({"deleteChild": false, "exit": true}))
    })
}

fn op_release_folder_child(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let key = request.get("key").and_then(Value::as_str).unwrap_or("");
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        router.session_keys.remove(key);
        router
            .sessions
            .retain(|_, session| session.child_id != child_id);
        router.drop_requests_of(child_id);
        router.children.remove(&child_id);
        empty_result()
    })
}

fn history_child_or_tail(plan: &mut HistoryPlanState) -> Value {
    if let (Some(agent_id), Some(cwd)) = (&plan.agent_id, &plan.cwd) {
        plan.phase = HistoryPhase::Child;
        json!({
            "action": "child",
            "agentId": agent_id,
            "folder": cwd,
            "key": plan.key.clone().unwrap_or_default(),
            "startedForImport": plan.started_for_import,
            "sessionId": plan.session_id.clone().unwrap_or_default(),
            "durableReplay": plan.durable_replay
        })
    } else if plan.durable_replay && !plan.provider_only {
        plan.phase = HistoryPhase::TailStored;
        json!({"action": "stored"})
    } else {
        plan.phase = HistoryPhase::Done;
        json!({"action": "done"})
    }
}

fn history_initial(plan: &mut HistoryPlanState) -> Value {
    if plan.provider_only && plan.has_complete {
        plan.phase = HistoryPhase::ProviderOnlyComplete;
        return json!({"action": "complete"});
    }
    if !plan.provider_only && plan.has_read {
        if !plan.durable_replay {
            plan.phase = HistoryPhase::StoredThenCompleteOrChild;
            return json!({"action": "stored"});
        }
        if plan.has_complete {
            plan.phase = HistoryPhase::CompleteThenStoredOrChild;
            return json!({"action": "complete"});
        }
    }
    history_child_or_tail(plan)
}

fn op_history_begin(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let history_request = request.get("request").cloned().unwrap_or(Value::Null);
    let provider_only = history_request.get("providerOnly") == Some(&Value::Bool(true));
    let has_read = flag(request, "hasRead");
    let has_complete = flag(request, "hasComplete");
    let has_append = flag(request, "hasAppend");
    let thread_id = js_get_string(&history_request, "threadId")
        .unwrap_or("")
        .to_string();
    let cwd = js_get_string(&history_request, "cwd")
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let agent_id = session_agent(&thread_id);
    let key = agent_id
        .as_ref()
        .zip(cwd.as_deref())
        .map(|(agent, folder)| child_key(agent, Some(folder)));
    let child_keys: HashSet<String> = request
        .get("childKeys")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let started_for_import =
        provider_only && key.as_ref().is_some_and(|value| !child_keys.contains(value));
    let durable_replay = has_append && has_read;
    let session_id = agent_id
        .as_ref()
        .zip(cwd.as_deref())
        .map(|(agent, folder)| own_session_id(&thread_id, agent, folder));
    with_router(instance, |router| {
        let mut plan = HistoryPlanState {
            phase: HistoryPhase::Done,
            provider_only,
            has_read,
            has_complete,
            durable_replay,
            agent_id,
            cwd,
            key,
            started_for_import,
            session_id,
        };
        let step = history_initial(&mut plan);
        router.next_history += 1;
        let read_id = router.next_history;
        let action = step
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("done");
        if matches!(action, "complete" | "stored") {
            router.history_plans.insert(read_id, plan);
        }
        json_result(json!({"readId": read_id, "step": step}))
    })
}

fn op_history_continue(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let read_id = request
        .get("readId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let complete = flag(request, "complete");
    let stopped = flag(request, "stopped");
    with_router(instance, |router| {
        let Some(mut plan) = router.history_plans.remove(&read_id) else {
            return json_result(json!({"action": "done"}));
        };
        let step = match plan.phase {
            HistoryPhase::ProviderOnlyComplete => {
                if complete {
                    json!({"action": "done"})
                } else {
                    history_child_or_tail(&mut plan)
                }
            }
            HistoryPhase::StoredThenCompleteOrChild => {
                if stopped {
                    json!({"action": "done"})
                } else if plan.has_complete {
                    plan.phase = HistoryPhase::StoredComplete;
                    json!({"action": "complete"})
                } else {
                    history_child_or_tail(&mut plan)
                }
            }
            HistoryPhase::StoredComplete => {
                if complete {
                    json!({"action": "done"})
                } else {
                    history_child_or_tail(&mut plan)
                }
            }
            HistoryPhase::CompleteThenStoredOrChild => {
                if complete {
                    plan.phase = HistoryPhase::CompleteStored;
                    json!({"action": "stored"})
                } else {
                    history_child_or_tail(&mut plan)
                }
            }
            HistoryPhase::CompleteStored | HistoryPhase::TailStored | HistoryPhase::Child
            | HistoryPhase::Done => json!({"action": "done"}),
        };
        let action = step
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("done");
        if matches!(action, "complete" | "stored") {
            router.history_plans.insert(read_id, plan);
        }
        json_result(step)
    })
}

fn op_history_turn_fragment(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let history_id = request
        .get("historyId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let fragment = request.get("fragment").cloned().unwrap_or(Value::Null);
    with_router(instance, |router| {
        let Some(accumulator) = router.turn_accumulators.get_mut(&history_id) else {
            return empty_result();
        };
        let turn_id = fragment
            .get("turnId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !accumulator.turns.contains_key(&turn_id) {
            let mut turn = Map::new();
            turn.insert("id".to_string(), Value::String(turn_id.clone()));
            turn.insert("items".to_string(), Value::Array(Vec::new()));
            accumulator.turns.insert(turn_id.clone(), turn);
        }
        let turn = accumulator
            .turns
            .get_mut(&turn_id)
            .ok_or_else(|| "invalidRequest".to_string())?;
        if let Some(status) = fragment.get("status") {
            turn.insert("status".to_string(), status.clone());
        }
        if let Some(started_at) = fragment.get("startedAt") {
            turn.insert("startedAt".to_string(), started_at.clone());
        }
        let seen = accumulator.seen.entry(turn_id).or_default();
        let items = fragment
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for item in items {
            if let Some(item_id) = item
                .get("id")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
            {
                if seen.contains(item_id) {
                    continue;
                }
                seen.insert(item_id.to_string());
            }
            if let Some(stored) = turn.get_mut("items").and_then(Value::as_array_mut) {
                stored.push(item);
            }
        }
        empty_result()
    })
}

fn op_history_turn_finish(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let history_id = request
        .get("historyId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let thread_id = request
        .get("threadId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    with_router(instance, |router| {
        let turns = router
            .turn_accumulators
            .remove(&history_id)
            .map(|accumulator| {
                accumulator
                    .turns
                    .into_values()
                    .rev()
                    .map(Value::Object)
                    .collect::<Vec<Value>>()
            })
            .unwrap_or_default();
        json_result(json!({"thread": {"id": thread_id, "turns": turns}}))
    })
}

fn op_history_child_ready(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let started_for_import = flag(request, "startedForImport");
    with_router(instance, |router| {
        if started_for_import {
            router.import_children.insert(child_id);
        }
        *router.history_readers.entry(child_id).or_insert(0) += 1;
        empty_result()
    })
}

fn op_history_reader_end(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        if let Some(count) = router.history_readers.get_mut(&child_id) {
            let left = count.saturating_sub(1);
            if left > 0 {
                *count = left;
                return value_result(Value::Bool(false));
            }
            router.history_readers.remove(&child_id);
        }
        let imported = router.import_children.contains(&child_id);
        value_result(Value::Bool(imported))
    })
}

fn op_session_key_has(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let key = request.get("key").and_then(Value::as_str).unwrap_or("");
    with_router(instance, |router| {
        value_result(Value::Bool(router.session_keys.contains(key)))
    })
}

fn op_history_release_ready(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let key = request.get("key").and_then(Value::as_str).unwrap_or("");
    let child_id = request
        .get("childId")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let can_release = flag(request, "canRelease");
    with_router(instance, |router| {
        if !can_release
            || router.session_keys.contains(key)
            || router.history_readers.contains_key(&child_id)
        {
            return value_result(Value::Bool(false));
        }
        router.drop_requests_of(child_id);
        router.children.remove(&child_id);
        value_result(Value::Bool(true))
    })
}

fn op_session_get(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let thread_id = request
        .get("threadId")
        .and_then(Value::as_str)
        .unwrap_or("");
    with_router(instance, |router| {
        let session = router.sessions.get(thread_id).map_or(Value::Null, |held| {
            json!({"childId": held.child_id, "sessionId": held.session_id})
        });
        json_result(json!({"session": session}))
    })
}

fn op_session_children(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    with_router(instance, |router| {
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        for held in router.sessions.values() {
            if seen.insert(held.child_id) {
                ids.push(Value::from(held.child_id));
            }
        }
        let text = serde_json::to_string(&ids).map_err(|_| "invalidRequest".to_string())?;
        value_result(Value::String(text))
    })
}

fn op_models_claim_late(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = request.get("agentId").and_then(Value::as_str).unwrap_or("");
    with_router(instance, |router| {
        let claimed = router.late_models.remove(agent_id);
        let models = router
            .last_models
            .get(agent_id)
            .cloned()
            .unwrap_or_default();
        json_result(json!({"claimed": claimed, "models": models}))
    })
}

fn op_models_apply(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let config_id = request
        .get("configId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let config_name = request
        .get("configName")
        .and_then(Value::as_str)
        .unwrap_or("");
    let steers_turns = flag(request, "steersTurns");
    let data = request
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let models = routed_models_from_data(&config_id, config_name, steers_turns, &data);
    with_router(instance, |router| {
        router.last_models.insert(config_id, models.clone());
        json_result(json!({"models": models}))
    })
}

fn op_models_last(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = request.get("agentId").and_then(Value::as_str).unwrap_or("");
    with_router(instance, |router| {
        let models = router
            .last_models
            .get(agent_id)
            .cloned()
            .unwrap_or_default();
        json_result(json!({"models": models}))
    })
}

fn op_models_add_late(request: &Value) -> Result<Value, String> {
    let instance = request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = request
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    with_router(instance, |router| {
        router.late_models.insert(agent_id);
        empty_result()
    })
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "routedModels" => ca_op_routed_models(&request),
        "withWorkspaceOnlyHint" => ca_op_workspace_hint(&request),
        "forChild" => ca_op_for_child(&request),
        "isDeniedWrite" => {
            let message = record
                .get("message")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "denied".to_string(),
                Value::Bool(is_denied_write(message)),
            );
            Ok(Value::Object(result))
        }
        "stateCreate" => op_state_create(&request),
        "stateDrop" => op_state_drop(&request),
        "stateRunning" => op_state_running(&request),
        "stateStart" => op_state_start(&request),
        "stateStop" => op_state_stop(&request),
        "childKey" => op_child_key(&request),
        "folderOfChildKey" => op_folder_of_child_key(&request),
        "redactText" => op_redact(&request),
        "deniedWrite" => op_denied_write(&request),
        "modelAgent" => op_model_agent(&request),
        "flavorFlag" => op_flavor_flag(&request),
        "startPlan" => op_start_plan(&request),
        "executablePlan" => op_executable_plan(&request),
        "registerChild" => op_register_child(&request),
        "unregisterChild" => op_unregister_child(&request),
        "routeSessionId" => op_route_session_id(&request),
        "registerRequest" => op_register_request(&request),
        "takeRequest" => op_take_request(&request),
        "requestPlan" => op_request_plan(&request),
        "requestReady" => op_request_ready(&request),
        "requestFinish" => op_request_finish(&request),
        "requestAbort" => op_request_abort(&request),
        "childExited" => op_child_exited(&request),
        "releaseFolderChild" => op_release_folder_child(&request),
        "historyBegin" => op_history_begin(&request),
        "historyContinue" => op_history_continue(&request),
        "historyTurnFragment" => op_history_turn_fragment(&request),
        "historyTurnFinish" => op_history_turn_finish(&request),
        "historyChildReady" => op_history_child_ready(&request),
        "historyReaderEnd" => op_history_reader_end(&request),
        "sessionKeyHas" => op_session_key_has(&request),
        "historyReleaseReady" => op_history_release_ready(&request),
        "sessionGet" => op_session_get(&request),
        "sessionChildren" => op_session_children(&request),
        "modelsClaimLate" => op_models_claim_late(&request),
        "modelsApply" => op_models_apply(&request),
        "modelsLast" => op_models_last(&request),
        "modelsAddLate" => op_models_add_late(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_custom_acp_agents_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
