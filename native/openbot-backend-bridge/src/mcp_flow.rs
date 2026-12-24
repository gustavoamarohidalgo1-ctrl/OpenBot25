use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const MCP_APP_NEEDED: &str = "The sign-in server cannot register OpenBot as an app. Your account is not the cause. To connect, open this server in Marketplace, Apps, click Test connection, then add a sign-in app.";
const MCP_SIGN_IN_ON_HOST: &str = "This server asks for a sign-in. Sign in to it in OpenBot on the host computer.";
const MCP_SIGN_IN_REQUIRED: &str = "This server asks you to sign in. Choose Sign in to continue in your browser.";
const MCP_OAUTH_SCOPE_NEEDED: &str = "The MCP server needs more access for this request than the sign-in gives. The sign-in is kept for the other tools. The user must sign in to the server again in OpenBot and allow the access that it asks for.";
const MCP_OAUTH_PROXY_UNAVAILABLE: &str = "OpenBot could not start its local sign-in connection for this server. Restart OpenBot, then try again.";
const MCP_SIGN_IN_APP_CLIENT_ID: &str = "Enter the client ID of the sign-in app.";
const MCP_SIGN_IN_APP_NO_SERVER: &str = "Save this MCP server as a URL server before you add a sign-in app.";
const MCP_SIGN_IN_APP_UNAVAILABLE: &str = "This computer cannot keep a sign-in app.";
const SIGN_IN_NEXT: &str = "A Sign in card is in this conversation. Only the user sees it: do not check it, and do not test again in this turn. Tell the user to press Sign in on it, end your turn, and test again when the user says it is done. Another needs_sign_in means only that the sign-in is not done; it is not an OpenBot fault. If the user sees no card, tell them to sign in from Marketplace, Apps, the server's page, and end your turn. Do not send openbot.send_feedback about the card unless the user asks for it, or says that the sign-in there failed too.";
const NO_TOOLS_NEXT: &str = "The server answers, but it lists no tools. Tell the user this in plain words: check which tools are turned on for this connection in the service's own settings, then test it again. It is not an OpenBot fault.";
const SIGN_IN_APP_NEXT: &str = "The tools that need a sign-in fail until the user adds a sign-in app to this server. Tell the user what the error says, in plain words. Do not offer a Sign in card or ask the user to sign in before the sign-in app is there.";
const APP_DISABLED_NEXT: &str = "The app is installed and turned off. Tell the user to turn it on in Marketplace, Apps, or call openbot.set_mcp_server_enabled when the user asks.";
const APP_ANSWER_NEXT: &str = "The app answers. Use these tools when your tool search finds them. Otherwise they reach you from your next turn: ask the user to send the request again.";
const APP_SETUP_NEXT: &str = "Give the user these steps, end your turn, and call openbot.test_mcp_server when the user says it is done.";
const TEST_OFFER_PREFIX: &str = "The server offers a sign-in, which some tools can need. When the user's request needs such a tool: ";
const NEEDS_KEY_NEXT: &str = "When the user gave the key, call openbot.save_mcp_server again with it in headers, such as Authorization: Bearer <token>, or with the full address when the key is in the address that the user gave. Otherwise ask the user to enter the key with Edit on the server's page in Marketplace, Apps. Do not ask for the key in the chat or show it.";
const WHEN_REQUEST_PREFIX: &str = "When the user's request needs this server: ";
const FAILURE_PREFIX: &str = "The user's last sign-in to this server failed with lastSignInError. Tell the user this reason in plain words first. ";
const MASK: &str = "\u{2022}\u{2022}\u{2022}";
const GITHUB_CONNECTOR_MCP_SERVER_ID: &str = "openbot-github";
const COMPUTER_USE_MCP_SERVER_ID: &str = "openbot-computer-use";
const RESERVED_MCP_SERVER_NAMES: [&str; 2] = ["openbot", "openbot_browser"];
const USER_PROFILE_VARIABLES: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "PATH",
    "SHELL",
    "USERNAME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "SYSTEMROOT",
    "WINDIR",
];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn args_of(request: &Value) -> Result<&[Value], String> {
    request
        .get("a")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

fn arg<'a>(args: &'a [Value], index: usize) -> Result<&'a Value, String> {
    args.get(index).ok_or_else(invalid)
}

fn text_ref<'a>(value: &'a Value) -> Result<&'a str, String> {
    value.as_str().ok_or_else(invalid)
}

fn text_string(value: &Value) -> Result<String, String> {
    value.as_str().map(str::to_string).ok_or_else(invalid)
}

fn bool_value(value: &Value) -> Result<bool, String> {
    value.as_bool().ok_or_else(invalid)
}

fn opt_text_arg(args: &[Value], index: usize) -> Result<Option<String>, String> {
    match args.get(index) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn text_array(value: &Value) -> Result<Vec<String>, String> {
    let items = value.as_array().ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
}

fn record_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn record_text(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    record
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(invalid)
}

fn field_text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn field_text_ref<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_config_literal(value: &str) -> bool {
    ["true", "false", "null", "none"]
        .iter()
        .any(|literal| value.eq_ignore_ascii_case(literal))
}

fn mask_values(text: &str, values: &[String]) -> String {
    let mut result = text.to_string();
    for value in values {
        if utf16_len(value) < 4 || is_config_literal(value) {
            continue;
        }
        result = result.replace(value.as_str(), MASK);
    }
    result
}

fn drop_text(reason: &str, detail: &str, provider: &str, name: &str) -> String {
    match reason {
        "failed_in_provider" => detail.to_string(),
        "unsupported_schema" => format!(
            "{provider} cannot use the MCP server {name}, because its tool {detail} has an input format that {provider} does not support. {provider} agents work without {name}. Agents with other providers can still use it."
        ),
        "command_not_found" if is_program_path(detail) => format!(
            "OpenBot could not start the MCP server {name}, because its program is not installed on the computer that runs OpenBot. Install the app that gives {name} on that computer, or turn {name} off in Marketplace, Apps."
        ),
        _ => format!("{provider} did not get the MCP server \"{name}\". {detail}"),
    }
}

fn command_not_found_command(detail: &str) -> Option<&str> {
    let rest = detail.strip_prefix("Command not found: ")?;
    if rest.is_empty() || rest.contains('\n') {
        return None;
    }
    Some(rest)
}

fn path_is_absolute(value: &str) -> bool {
    if cfg!(windows) {
        value.starts_with('/')
            || value.starts_with('\\')
            || (value.len() >= 3
                && value.as_bytes()[0].is_ascii_alphabetic()
                && value.as_bytes()[1] == b':'
                && (value.as_bytes()[2] == b'\\' || value.as_bytes()[2] == b'/'))
    } else {
        value.starts_with('/')
    }
}

fn is_program_path(detail: &str) -> bool {
    let Some(command) = command_not_found_command(detail) else {
        return false;
    };
    let trimmed = js_trim(command);
    trimmed.starts_with('~') || path_is_absolute(trimmed)
}

struct GatewayState {
    drop_dedup: HashSet<String>,
    missing: HashMap<String, String>,
    probe_tools: HashMap<String, String>,
    failed_start: HashSet<String>,
    reconnects: HashMap<String, u64>,
    sequence: u64,
    sign_in_failures: HashMap<String, String>,
}

impl GatewayState {
    fn new() -> Self {
        Self {
            drop_dedup: HashSet::new(),
            missing: HashMap::new(),
            probe_tools: HashMap::new(),
            failed_start: HashSet::new(),
            reconnects: HashMap::new(),
            sequence: 0,
            sign_in_failures: HashMap::new(),
        }
    }

    fn bump(&mut self, id: &str) {
        self.sequence += 1;
        self.reconnects.insert(id.to_string(), self.sequence);
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, GatewayState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, GatewayState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn with_state<F>(args: &[Value], run: F) -> Result<Value, String>
where
    F: FnOnce(&mut GatewayState) -> Result<Value, String>,
{
    let instance = arg(args, 0)?.as_u64().ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    run(state)
}

fn op_create_state() -> Result<Value, String> {
    let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
    instances()?.insert(instance, GatewayState::new());
    value_result(Value::from(instance))
}

fn op_drop_state(args: &[Value]) -> Result<Value, String> {
    let instance = arg(args, 0)?.as_u64().ok_or_else(invalid)?;
    instances()?.remove(&instance);
    value_result(Value::Null)
}

fn op_changed(args: &[Value]) -> Result<Value, String> {
    let value = with_state(args, |state| {
        state.drop_dedup.clear();
        if let Some(Value::Array(names)) = args.get(1) {
            for name in names {
                if let Some(text) = name.as_str() {
                    state.missing.remove(text);
                }
            }
        }
        Ok(Value::Null)
    })?;
    value_result(value)
}

fn op_remove_server(args: &[Value]) -> Result<Value, String> {
    let id = text_ref(arg(args, 1)?)?.to_string();
    let value = with_state(args, |state| {
        state.failed_start.remove(&id);
        state.reconnects.remove(&id);
        Ok(Value::Null)
    })?;
    value_result(value)
}

fn op_bump_reconnect(args: &[Value]) -> Result<Value, String> {
    let id = text_ref(arg(args, 1)?)?.to_string();
    let value = with_state(args, |state| {
        state.bump(&id);
        Ok(Value::Null)
    })?;
    value_result(value)
}

fn op_reconnects(args: &[Value]) -> Result<Value, String> {
    let id = text_ref(arg(args, 1)?)?.to_string();
    let value = with_state(args, |state| {
        let count = state.reconnects.get(&id).copied().unwrap_or(0);
        Ok(Value::from(count))
    })?;
    value_result(value)
}

fn op_record_failed_start(args: &[Value]) -> Result<Value, String> {
    let id = text_ref(arg(args, 1)?)?.to_string();
    let value = with_state(args, |state| {
        state.failed_start.insert(id);
        Ok(Value::Null)
    })?;
    value_result(value)
}

fn op_probe_transition(args: &[Value]) -> Result<Value, String> {
    let id = text_ref(arg(args, 1)?)?.to_string();
    let fingerprint = opt_text_arg(args, 2)?;
    let enabled_fingerprint = opt_text_arg(args, 3)?;
    let tool_count = arg(args, 4)?.as_i64().ok_or_else(invalid)?;
    let tools = text_array(arg(args, 5)?)?;
    let mut names = tools;
    names.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    let mut parts: Vec<String> = Vec::with_capacity(names.len() + 1);
    parts.push(tool_count.to_string());
    parts.extend(names);
    let tool_key = parts.join("\u{0}");
    let route_failed = bool_value(arg(args, 6)?)?;
    let route_present = bool_value(arg(args, 7)?)?;
    let value = with_state(args, |state| {
        let Some(fp) = fingerprint.as_deref() else {
            return Ok(Value::Array(vec![Value::Bool(false), Value::Bool(false)]));
        };
        if enabled_fingerprint.as_deref() != Some(fp) {
            return Ok(Value::Array(vec![Value::Bool(false), Value::Bool(false)]));
        }
        let failed = (route_present && route_failed) || state.failed_start.contains(&id);
        if state.probe_tools.get(fp).map(String::as_str) == Some(tool_key.as_str()) && !failed {
            return Ok(Value::Array(vec![Value::Bool(false), Value::Bool(false)]));
        }
        state.bump(&id);
        let report_failed = failed && route_present;
        if failed {
            state.failed_start.remove(&id);
        }
        state.probe_tools.insert(fp.to_string(), tool_key);
        Ok(Value::Array(vec![
            Value::Bool(true),
            Value::Bool(report_failed),
        ]))
    })?;
    value_result(value)
}

fn apply_sign_in_outcome(
    state: &mut GatewayState,
    key: Option<String>,
    error: Option<String>,
    enabled_ids: &[String],
) -> bool {
    let succeeded = error.is_none();
    let mut refresh = false;
    if succeeded && !enabled_ids.is_empty() {
        for id in enabled_ids {
            state.bump(id);
        }
        refresh = true;
    }
    if let Some(key) = key {
        if succeeded {
            state.sign_in_failures.remove(&key);
        } else if let Some(message) = error
            && message != "The sign-in was cancelled."
        {
            state.sign_in_failures.insert(key, message);
        }
    }
    refresh
}

fn op_sign_in_result(args: &[Value]) -> Result<Value, String> {
    let url = text_ref(arg(args, 1)?)?.to_string();
    let key = mcp_oauth_account_key(&url);
    let error = opt_text_arg(args, 2)?;
    let rows = arg(args, 3)?.as_array().ok_or_else(invalid)?;
    let mut enabled_ids: Vec<String> = Vec::new();
    if let Some(account) = &key {
        for row in rows {
            let Some(map) = row.as_object() else {
                continue;
            };
            if map.get("transport").and_then(Value::as_str) != Some("http") {
                continue;
            }
            let row_key = map
                .get("url")
                .and_then(Value::as_str)
                .and_then(mcp_oauth_account_key);
            if row_key.as_deref() != Some(account.as_str()) {
                continue;
            }
            if let Some(id) = map.get("id").and_then(Value::as_str) {
                enabled_ids.push(id.to_string());
            }
        }
    }
    let refresh = with_state(args, |state| {
        Ok(Value::Bool(apply_sign_in_outcome(
            state,
            key,
            error,
            &enabled_ids,
        )))
    })?;
    value_result(refresh)
}

fn op_sign_in_failure_for_url(args: &[Value]) -> Result<Value, String> {
    let url = text_ref(arg(args, 1)?)?.to_string();
    let key = mcp_oauth_account_key(&url);
    let value = with_state(args, |state| {
        let error = key.and_then(|account| state.sign_in_failures.get(&account).cloned());
        Ok(error.map_or(Value::Null, Value::String))
    })?;
    value_result(value)
}

fn op_clear_failure_url(args: &[Value]) -> Result<Value, String> {
    let url = text_ref(arg(args, 1)?)?.to_string();
    let key = mcp_oauth_account_key(&url);
    let value = with_state(args, |state| {
        if let Some(account) = key {
            state.sign_in_failures.remove(&account);
        }
        Ok(Value::Null)
    })?;
    value_result(value)
}

fn op_remove_outcome(args: &[Value]) -> Result<Value, String> {
    let removed = arg(args, 1)?;
    let key = if removed.is_null() {
        None
    } else {
        removed.as_object().and_then(|map| {
            if map.get("transport").and_then(Value::as_str) != Some("http") {
                return None;
            }
            mcp_oauth_account_key(map.get("url").and_then(Value::as_str).unwrap_or(""))
        })
    };
    let rows = arg(args, 2)?.as_array().ok_or_else(invalid)?;
    let forget = match &key {
        Some(account) => !rows.iter().any(|row| {
            let Some(map) = row.as_object() else {
                return false;
            };
            map.get("transport").and_then(Value::as_str) == Some("http")
                && map
                    .get("url")
                    .and_then(Value::as_str)
                    .and_then(mcp_oauth_account_key)
                    .as_deref()
                    == Some(account.as_str())
        }),
        None => false,
    };
    let value = with_state(args, |state| {
        if forget
            && let Some(account) = &key
        {
            state.sign_in_failures.remove(account);
        }
        Ok(Value::Bool(forget))
    })?;
    value_result(value)
}

fn op_claim_drops(args: &[Value]) -> Result<Value, String> {
    let provider = text_ref(arg(args, 1)?)?.to_string();
    let label = text_ref(arg(args, 2)?)?.to_string();
    let drops = arg(args, 3)?.as_array().ok_or_else(invalid)?;
    let value = with_state(args, |state| {
        let mut claimed: Vec<Value> = Vec::new();
        for drop in drops {
            let item = record_of(drop)?;
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let reason = item
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let detail = item
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let sign_in = item.get("signIn") == Some(&Value::Bool(true));
            let is_claimed = if reason == "command_not_found" {
                if state.missing.get(&name).map(String::as_str) == Some(detail.as_str()) {
                    false
                } else {
                    state.missing.insert(name.clone(), detail.clone());
                    true
                }
            } else {
                let key = format!("{provider}\u{0}{name}\u{0}{reason}\u{0}{detail}");
                if state.drop_dedup.contains(&key) {
                    false
                } else {
                    state.drop_dedup.insert(key);
                    true
                }
            };
            if !is_claimed {
                continue;
            }
            let text = if sign_in {
                Value::Null
            } else {
                Value::String(drop_text(&reason, &detail, &label, &name))
            };
            let mut entry = Map::new();
            entry.insert("name".to_string(), Value::String(name));
            entry.insert("reason".to_string(), Value::String(reason));
            entry.insert("detail".to_string(), Value::String(detail));
            entry.insert("signIn".to_string(), Value::Bool(sign_in));
            entry.insert("text".to_string(), text);
            claimed.push(Value::Object(entry));
        }
        Ok(Value::Array(claimed))
    })?;
    value_result(value)
}

fn normalize_pairs(value: Option<&Value>) -> Value {
    let mut out: Vec<Value> = Vec::new();
    if let Some(Value::Array(items)) = value {
        for item in items {
            let Some(pair) = item.as_object() else {
                continue;
            };
            let key = js_trim(pair.get("key").and_then(Value::as_str).unwrap_or(""));
            if key.is_empty() {
                continue;
            }
            let mut entry = Map::new();
            entry.insert("key".to_string(), Value::String(key.to_string()));
            entry.insert(
                "value".to_string(),
                Value::String(
                    pair.get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            out.push(Value::Object(entry));
        }
    }
    Value::Array(out)
}

fn normalize_config(config: &Value) -> Result<Value, String> {
    let source = record_of(config)?;
    let mut out = source.clone();
    let stdio = source.get("transport").and_then(Value::as_str) == Some("stdio");
    let name = js_trim(source.get("name").and_then(Value::as_str).unwrap_or(""));
    out.insert("name".to_string(), Value::String(name.to_string()));
    if stdio {
        let command = js_trim(source.get("command").and_then(Value::as_str).unwrap_or(""));
        let args: Vec<Value> = source
            .get("args")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| item.as_str().is_some_and(|text| !js_trim(text).is_empty()))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let passthrough: Vec<Value> = source
            .get("envPassthrough")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(js_trim)
                    .filter(|text| !text.is_empty())
                    .map(|text| Value::String(text.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let working_directory =
            js_trim(source.get("workingDirectory").and_then(Value::as_str).unwrap_or(""));
        out.insert("command".to_string(), Value::String(command.to_string()));
        out.insert("args".to_string(), Value::Array(args));
        out.insert("env".to_string(), normalize_pairs(source.get("env")));
        out.insert("envPassthrough".to_string(), Value::Array(passthrough));
        out.insert(
            "workingDirectory".to_string(),
            Value::String(working_directory.to_string()),
        );
        out.insert("url".to_string(), Value::String(String::new()));
        out.insert("headers".to_string(), Value::Array(Vec::new()));
    } else {
        let url = js_trim(source.get("url").and_then(Value::as_str).unwrap_or(""));
        out.insert("command".to_string(), Value::String(String::new()));
        out.insert("args".to_string(), Value::Array(Vec::new()));
        out.insert("env".to_string(), Value::Array(Vec::new()));
        out.insert("envPassthrough".to_string(), Value::Array(Vec::new()));
        out.insert("workingDirectory".to_string(), Value::String(String::new()));
        out.insert("url".to_string(), Value::String(url.to_string()));
        out.insert("headers".to_string(), normalize_pairs(source.get("headers")));
    }
    Ok(Value::Object(out))
}

fn is_http_url(value: &str) -> bool {
    let trimmed = js_trim(value);
    if trimmed.is_empty() || utf16_len(trimmed) > 2048 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(after) = lower.strip_prefix("http://") {
        after
    } else if let Some(after) = lower.strip_prefix("https://") {
        after
    } else {
        return false;
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return false;
    }
    let hostport = authority
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(authority);
    if let Some(stripped) = hostport.strip_prefix('[') {
        let Some(end) = stripped.find(']') else {
            return false;
        };
        if end == 0 {
            return false;
        }
        let after = &stripped[end + 1..];
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return false;
            };
            if !port.is_empty() && !port.bytes().all(|byte| byte.is_ascii_digit()) {
                return false;
            }
        }
        return true;
    }
    let host = match hostport.split_once(':') {
        Some((host, port)) => {
            if !port.bytes().all(|byte| byte.is_ascii_digit()) {
                return false;
            }
            host
        }
        None => hostport,
    };
    if host.is_empty() {
        return false;
    }
    !host
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
}

fn is_mcp_header_name(key: &str) -> bool {
    let name = js_trim(key);
    name.chars().all(|ch| {
        matches!(
            ch,
            '!' | '#'
                | '$'
                | '%'
                | '&'
                | '\''
                | '*'
                | '+'
                | '.'
                | '^'
                | '_'
                | '`'
                | '|'
                | '~'
                | '-'
                | '0'..='9'
                | 'A'..='Z'
                | 'a'..='z'
        )
    })
}

fn config_error(config: &Map<String, Value>, check_headers: bool) -> Option<String> {
    let name = js_trim(config.get("name").and_then(Value::as_str).unwrap_or(""));
    if name.is_empty() {
        return Some("Enter a name for this MCP server.".to_string());
    }
    if utf16_len(name) > 80 {
        return Some("Use 80 characters or fewer for the name.".to_string());
    }
    let lower = name.to_lowercase();
    if lower == "openbot" || lower == "openbot_browser" || lower == "computer_use" {
        return Some(format!("OpenBot already uses the name {name}."));
    }
    if config.get("transport").and_then(Value::as_str) == Some("stdio") {
        if js_trim(config.get("command").and_then(Value::as_str).unwrap_or("")).is_empty() {
            return Some("Enter the command that launches this server.".to_string());
        }
        return None;
    }
    if !is_http_url(config.get("url").and_then(Value::as_str).unwrap_or("")) {
        return Some("Enter an http or https address.".to_string());
    }
    if check_headers
        && let Some(Value::Array(headers)) = config.get("headers")
    {
        for header in headers {
            let key = header.get("key").and_then(Value::as_str).unwrap_or("");
            if !is_mcp_header_name(key) {
                return Some("Header names cannot contain spaces or symbols such as : ( ) /. Use a name such as Authorization, and put the key or token in Value.".to_string());
            }
        }
    }
    None
}

fn op_prepare_config(args: &[Value]) -> Result<Value, String> {
    let check_headers = bool_value(arg(args, 1)?)?;
    let normalized = normalize_config(arg(args, 0)?)?;
    let error = {
        let map = record_of(&normalized)?;
        config_error(map, check_headers)
    };
    let error_value = error.map_or(Value::Null, Value::String);
    value_result(Value::Array(vec![normalized, error_value]))
}

fn op_test_error(args: &[Value]) -> Result<Value, String> {
    let error = opt_text_arg(args, 0)?;
    let offer_refused = bool_value(arg(args, 1)?)?;
    let proxied_needs = bool_value(arg(args, 2)?)?;
    let place = opt_text_arg(args, 3)?;
    let result = if offer_refused {
        Some(MCP_APP_NEEDED.to_string())
    } else if error.is_none() && proxied_needs {
        Some(
            if place.as_deref() == Some("host") {
                MCP_SIGN_IN_ON_HOST
            } else {
                MCP_SIGN_IN_REQUIRED
            }
            .to_string(),
        )
    } else {
        error
    };
    value_result(result.map_or(Value::Null, Value::String))
}

fn op_message(args: &[Value]) -> Result<Value, String> {
    let key = text_ref(arg(args, 0)?)?;
    let provider = opt_text_arg(args, 1)?.unwrap_or_default();
    let name = opt_text_arg(args, 2)?.unwrap_or_default();
    let text = match key {
        "mcpSignInAppNeeded" => MCP_APP_NEEDED.to_string(),
        "mcpSignInOnHost" => MCP_SIGN_IN_ON_HOST.to_string(),
        "mcpSignInRequired" => MCP_SIGN_IN_REQUIRED.to_string(),
        "mcpOAuthScopeNeeded" => MCP_OAUTH_SCOPE_NEEDED.to_string(),
        "mcpOAuthProxyUnavailable" => MCP_OAUTH_PROXY_UNAVAILABLE.to_string(),
        "mcpSignInAppClientId" => MCP_SIGN_IN_APP_CLIENT_ID.to_string(),
        "mcpSignInAppNoServer" => MCP_SIGN_IN_APP_NO_SERVER.to_string(),
        "mcpSignInAppUnavailable" => MCP_SIGN_IN_APP_UNAVAILABLE.to_string(),
        "mcpServerKeyForProvider" => format!(
            "{provider} could not use the MCP server {name}, because the server asks for a key. Open {name} in Marketplace, Apps, choose Edit, and enter the correct key under Headers."
        ),
        _ => return Err(invalid()),
    };
    value_result(Value::String(text))
}

fn op_proxy_candidate(args: &[Value]) -> Result<Value, String> {
    let config = arg(args, 0)?.as_object().ok_or_else(invalid)?;
    let id = config.get("id").and_then(Value::as_str).unwrap_or("");
    let transport = config
        .get("transport")
        .and_then(Value::as_str)
        .unwrap_or("");
    if transport != "http" || id == "openbot-github" {
        return value_result(Value::Bool(false));
    }
    if let Some(Value::Array(headers)) = config.get("headers") {
        for header in headers {
            let key = header.get("key").and_then(Value::as_str).unwrap_or("");
            if js_trim(key).to_lowercase() == "authorization" {
                return value_result(Value::Bool(false));
            }
        }
    }
    value_result(Value::Bool(true))
}

fn account_fragment(url: &str) -> Option<String> {
    let index = url.find('#')?;
    let fragment = js_trim(&url[index..]);
    let rest = fragment.strip_prefix("#account-")?;
    if (1..=64).contains(&rest.len())
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        Some(fragment.to_string())
    } else {
        None
    }
}

fn without_account_fragment(url: &str) -> String {
    if account_fragment(url).is_none() {
        return url.to_string();
    }
    match url.find('#') {
        Some(index) => url[..index].to_string(),
        None => url.to_string(),
    }
}

fn op_without_account_fragment(args: &[Value]) -> Result<Value, String> {
    let url = text_ref(arg(args, 0)?)?;
    value_result(Value::String(without_account_fragment(url)))
}

fn op_account_fragment(args: &[Value]) -> Result<Value, String> {
    let url = text_ref(arg(args, 0)?)?;
    value_result(account_fragment(url).map_or(Value::Null, Value::String))
}

fn op_account_url(args: &[Value]) -> Result<Value, String> {
    let url = text_ref(arg(args, 0)?)?;
    let id = text_ref(arg(args, 1)?)?;
    value_result(Value::String(configured_account_url(url, id)?))
}

fn configured_account_url(url: &str, id: &str) -> Result<String, String> {
    if !(1..=64).contains(&id.len())
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(invalid());
    }
    let base = match url.find('#') {
        Some(index) => &url[..index],
        None => url,
    };
    Ok(format!("{base}#account-{id}"))
}

fn url_hostname(url: &str) -> Option<String> {
    let trimmed = js_trim(url);
    let (_, rest) = trimmed.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    let hostport = authority
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(authority);
    if let Some(stripped) = hostport.strip_prefix('[') {
        let end = stripped.find(']')?;
        if end == 0 {
            return None;
        }
        return Some(format!("[{}]", &stripped[..end]).to_lowercase());
    }
    let host = hostport.split(':').next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    Some(host.to_lowercase())
}

#[derive(Clone)]
struct UrlParts {
    scheme: String,
    username: String,
    password: Option<String>,
    host: String,
    port: Option<String>,
    pathname: String,
    search: String,
    hash: String,
}

fn url_parse(raw: &str) -> Option<UrlParts> {
    let (scheme, rest) = raw.split_once(':')?;
    if scheme.is_empty()
        || !scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '+' || ch == '-' || ch == '.')
    {
        return None;
    }
    let scheme = scheme.to_lowercase();
    let special = matches!(
        scheme.as_str(),
        "http" | "https" | "ws" | "wss" | "ftp" | "file"
    );
    let mut username = String::new();
    let mut password: Option<String> = None;
    let mut host = String::new();
    let mut port: Option<String> = None;
    let mut tail = rest.to_string();
    if let Some(after_slashes) = rest.strip_prefix("//") {
        let authority_end = after_slashes
            .find(['/', '?', '#'])
            .unwrap_or(after_slashes.len());
        let authority = &after_slashes[..authority_end];
        tail = after_slashes[authority_end..].to_string();
        let hostport = match authority.rsplit_once('@') {
            Some((userinfo, hp)) => {
                match userinfo.split_once(':') {
                    Some((user, pass)) => {
                        username = user.to_string();
                        password = Some(pass.to_string());
                    }
                    None => username = userinfo.to_string(),
                }
                hp.to_string()
            }
            None => authority.to_string(),
        };
        if let Some(stripped) = hostport.strip_prefix('[') {
            let end = stripped.find(']')?;
            host = format!("[{}]", &stripped[..end]);
            let after = &stripped[end + 1..];
            if let Some(port_text) = after.strip_prefix(':')
                && !port_text.is_empty()
            {
                port = Some(port_text.to_string());
            }
        } else {
            match hostport.rsplit_once(':') {
                Some((name, port_text))
                    if !port_text.is_empty() && port_text.chars().all(|ch| ch.is_ascii_digit()) =>
                {
                    host = name.to_string();
                    port = Some(port_text.to_string());
                }
                _ => host = hostport.clone(),
            }
        }
        if special && host.is_empty() && scheme != "file" {
            return None;
        }
    }
    let hash_index = tail.find('#');
    let before_hash = match hash_index {
        Some(index) => &tail[..index],
        None => tail.as_str(),
    };
    let hash = match hash_index {
        Some(index) => tail[index..].to_string(),
        None => String::new(),
    };
    let search_index = before_hash.find('?');
    let pathname = match search_index {
        Some(index) => before_hash[..index].to_string(),
        None => before_hash.to_string(),
    };
    let search = match search_index {
        Some(index) => before_hash[index..].to_string(),
        None => String::new(),
    };
    let pathname = if pathname.is_empty() && special {
        "/".to_string()
    } else {
        pathname
    };
    if special && !pathname.starts_with('/') {
        return None;
    }
    Some(UrlParts {
        scheme,
        username,
        password,
        host,
        port,
        pathname,
        search,
        hash,
    })
}

fn url_default_port(scheme: &str) -> Option<&'static str> {
    match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        "ftp" => Some("21"),
        _ => None,
    }
}

fn url_effective_port(parts: &UrlParts) -> String {
    match &parts.port {
        Some(port) => {
            if url_default_port(&parts.scheme) == Some(port.as_str()) {
                String::new()
            } else {
                port.clone()
            }
        }
        None => String::new(),
    }
}

fn url_href(parts: &UrlParts) -> String {
    let mut out = format!("{}://", parts.scheme);
    if !parts.username.is_empty() || parts.password.is_some() {
        out.push_str(&parts.username);
        if let Some(password) = &parts.password {
            out.push(':');
            out.push_str(password);
        }
        out.push('@');
    }
    out.push_str(&parts.host);
    let port = url_effective_port(parts);
    if !port.is_empty() {
        out.push(':');
        out.push_str(&port);
    }
    out.push_str(&parts.pathname);
    out.push_str(&parts.search);
    out.push_str(&parts.hash);
    out
}

fn url_is_loopback(hostname: &str) -> bool {
    hostname == "localhost" || hostname == "127.0.0.1" || hostname == "[::1]"
}

fn url_normalize_resource(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let mut parts = url_parse(trimmed)?;
    if parts.scheme != "https" && !(parts.scheme == "http" && url_is_loopback(&parts.host)) {
        return None;
    }
    parts.hash = String::new();
    Some(url_href(&parts))
}

fn mcp_oauth_account_key(url: &str) -> Option<String> {
    let resource = url_normalize_resource(url)?;
    match account_fragment(url) {
        Some(fragment) => Some(format!("{resource}{fragment}")),
        None => Some(resource),
    }
}

fn op_account_key(args: &[Value]) -> Result<Value, String> {
    let url = text_ref(arg(args, 0)?)?;
    value_result(mcp_oauth_account_key(url).map_or(Value::Null, Value::String))
}

fn op_proxy_fingerprint(args: &[Value]) -> Result<Value, String> {
    let identity = match arg(args, 0)? {
        Value::String(text) => Some(text.clone()),
        _ => None,
    };
    let mut ids: Vec<Value> = Vec::new();
    if let Some(Value::Array(items)) = args.get(1) {
        for item in items {
            ids.push(Value::String(text_string(item)?));
        }
    }
    let value = Value::Array(vec![
        identity.map(Value::String).unwrap_or(Value::Null),
        Value::Array(ids),
    ]);
    let fingerprint = serde_json::to_string(&value).map_err(|_| "internal".to_string())?;
    value_result(Value::String(fingerprint))
}

fn op_sign_in_states(args: &[Value]) -> Result<Value, String> {
    let rows = arg(args, 0)?.as_array().ok_or_else(invalid)?;
    let mut states: Vec<Value> = Vec::new();
    for row in rows {
        let items = row.as_array().ok_or_else(invalid)?;
        if items.len() != 5 {
            return Err(invalid());
        }
        if items[1].as_str() != Some("http") {
            continue;
        }
        let id = items[0].as_str().ok_or_else(invalid)?.to_string();
        let proxied = items[2] == Value::Bool(true);
        let needs = proxied && items[3] == Value::Bool(true);
        let signed = !needs && items[4] == Value::Bool(true);
        let mut entry = Map::new();
        entry.insert("mcpServerId".to_string(), Value::String(id));
        entry.insert("signedIn".to_string(), Value::Bool(signed));
        entry.insert("needsSignIn".to_string(), Value::Bool(needs));
        states.push(Value::Object(entry));
    }
    value_result(Value::Array(states))
}

fn op_service_sign_ins_view(args: &[Value]) -> Result<Value, String> {
    let hostname = text_ref(arg(args, 0)?)?.to_string();
    let rows = arg(args, 1)?.as_array().ok_or_else(invalid)?;
    let mut plain: Vec<Value> = Vec::new();
    let mut fragmented: Vec<Value> = Vec::new();
    for row in rows {
        let items = row.as_array().ok_or_else(invalid)?;
        if items.len() != 5 {
            return Err(invalid());
        }
        let proxied = items[3] == Value::Bool(true);
        let signed_in = items[4] == Value::Bool(true);
        if !(proxied && signed_in) {
            continue;
        }
        let url = items[2].as_str().ok_or_else(invalid)?.to_string();
        if url_hostname(&url).as_deref() != Some(hostname.as_str()) {
            continue;
        }
        let id = items[0].as_str().ok_or_else(invalid)?.to_string();
        let name = items[1].as_str().ok_or_else(invalid)?.to_string();
        let has_fragment = account_fragment(&url).is_some();
        let stripped = without_account_fragment(&url);
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id));
        entry.insert(
            "name".to_string(),
            if has_fragment {
                Value::String(name)
            } else {
                Value::Null
            },
        );
        entry.insert("url".to_string(), Value::String(stripped));
        entry.insert("sourceUrl".to_string(), Value::String(url));
        if has_fragment {
            fragmented.push(Value::Object(entry));
        } else {
            plain.push(Value::Object(entry));
        }
    }
    plain.extend(fragmented);
    value_result(Value::Array(plain))
}

fn op_sign_in_app_state(args: &[Value]) -> Result<Value, String> {
    let redirect = args
        .first()
        .cloned()
        .unwrap_or(Value::Null);
    let app = args.get(1).cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("redirectUrl".to_string(), redirect);
    out.insert("app".to_string(), app);
    value_result(Value::Object(out))
}

fn op_built_in(args: &[Value]) -> Result<Value, String> {
    let names = args
        .first()
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut servers: Vec<Value> = Vec::new();
    if let Some(computer_use) = args.get(1).filter(|value| !value.is_null()) {
        servers.push(computer_use.clone());
    }
    if let Some(github) = args.get(2).filter(|value| !value.is_null()) {
        let github_name = github.get("name").and_then(Value::as_str);
        let taken = github_name.is_some_and(|name| {
            names
                .iter()
                .any(|candidate| candidate.as_str() == Some(name))
        });
        if !taken {
            servers.push(github.clone());
        }
    }
    value_result(Value::Array(servers))
}

fn save_plan_fields(
    config: &Map<String, Value>,
    rows: &[Value],
    new_id: Option<&str>,
) -> Result<Value, String> {
    match config.get("transport").and_then(Value::as_str) {
        Some("stdio") => return Ok(Value::Object(config.clone())),
        Some("http") => {}
        _ => return Err(invalid()),
    }
    let url = config.get("url").and_then(Value::as_str).unwrap_or("");
    let Some(key) = mcp_oauth_account_key(url) else {
        return Ok(Value::Object(config.clone()));
    };
    let id = config.get("id").and_then(Value::as_str).unwrap_or("");
    let mut saved_matches = false;
    let mut other_matches = false;
    for row in rows {
        let item = record_of(row)?;
        if item.get("transport").and_then(Value::as_str) != Some("http") {
            continue;
        }
        let row_url = item.get("url").and_then(Value::as_str).unwrap_or("");
        if mcp_oauth_account_key(row_url).as_deref() != Some(key.as_str()) {
            continue;
        }
        let row_id = item.get("id").and_then(Value::as_str).unwrap_or("");
        if row_id == id {
            saved_matches = true;
        } else {
            other_matches = true;
        }
    }
    if saved_matches || !other_matches {
        return Ok(Value::Object(config.clone()));
    }
    let new_id = new_id.ok_or_else(invalid)?;
    let mut out = config.clone();
    out.insert(
        "url".to_string(),
        Value::String(configured_account_url(url, new_id)?),
    );
    Ok(Value::Object(out))
}

fn op_save_plan(args: &[Value]) -> Result<Value, String> {
    let config = record_of(arg(args, 0)?)?;
    let rows = arg(args, 1)?.as_array().ok_or_else(invalid)?;
    let new_id = opt_text_arg(args, 2)?;
    let applied = save_plan_fields(config, rows, new_id.as_deref())?;
    let applied_record = record_of(&applied)?;
    let id = applied_record
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let previous = rows
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(id));
    let previous_name = previous
        .and_then(|row| row.get("name"))
        .cloned()
        .unwrap_or(Value::Null);
    let url = applied_record.get("url").cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("url".to_string(), url);
    out.insert("previousName".to_string(), previous_name);
    out.insert(
        "timing".to_string(),
        Value::String(
            if previous.is_some() {
                "now"
            } else {
                "after-background-work"
            }
            .to_string(),
        ),
    );
    value_result(Value::Object(out))
}

fn op_account_config_apply(args: &[Value]) -> Result<Value, String> {
    let config = record_of(arg(args, 0)?)?;
    let rows = arg(args, 1)?.as_array().ok_or_else(invalid)?;
    let new_id = opt_text_arg(args, 2)?;
    let applied = save_plan_fields(config, rows, new_id.as_deref())?;
    value_result(applied)
}

fn op_tool_call_fallback(args: &[Value]) -> Result<Value, String> {
    let provider = text_ref(arg(args, 0)?)?;
    let hidden = bool_value(arg(args, 1)?)?;
    value_result(Value::Bool(provider == "antigravity" || hidden))
}

fn op_fallback_runs(args: &[Value]) -> Result<Value, String> {
    let transport = text_ref(arg(args, 0)?)?;
    let access = opt_text_arg(args, 1)?;
    let enforced = access.as_deref() == Some("workspace");
    value_result(Value::Bool(transport == "http" || !enforced))
}

fn op_agent_fallback(args: &[Value]) -> Result<Value, String> {
    let configs = arg(args, 0)?.as_array().ok_or_else(invalid)?;
    let saved_ids = text_array(arg(args, 1)?)?;
    let agent = arg(args, 2)?.as_object().ok_or_else(invalid)?;
    let github_id = GITHUB_CONNECTOR_MCP_SERVER_ID.to_string();
    let computer_id = COMPUTER_USE_MCP_SERVER_ID.to_string();
    let reserved = RESERVED_MCP_SERVER_NAMES
        .iter()
        .map(|name| name.to_string())
        .collect::<Vec<String>>();
    let computer_enabled = agent.get("computerUse") != Some(&Value::Bool(false));
    let workspace_enforced = agent.get("access").and_then(Value::as_str) == Some("workspace");
    let mut indexes: Vec<Value> = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        let record = record_of(config)?;
        let id = record_text(record, "id")?;
        let name = record_text(record, "name")?;
        let transport = record_text(record, "transport")?;
        let is_reserved = reserved.iter().any(|entry| entry == &js_trim(&name).to_lowercase());
        let selected = id == github_id
            || (id == computer_id && computer_enabled)
            || (saved_ids.contains(&id) && !is_reserved);
        if selected && (transport == "http" || !workspace_enforced) {
            indexes.push(Value::from(index as u64));
        }
    }
    value_result(Value::Array(indexes))
}

fn provider_name(name: &str) -> String {
    name.chars()
        .map(|item| {
            if item.is_ascii_alphanumeric() || item == '_' || item == '-' {
                item
            } else {
                '_'
            }
        })
        .collect()
}

fn find_tool_in_names(names: &[String], tool: &str) -> Option<(usize, String)> {
    let mut found: Option<(usize, String, usize)> = None;
    for (index, name) in names.iter().enumerate() {
        let provider = provider_name(name);
        for server in [name.clone(), provider.clone(), format!("openbot_{provider}")] {
            let prefix = format!("{server}.");
            let Some(remainder) = tool.strip_prefix(&prefix) else {
                continue;
            };
            if remainder.is_empty() {
                continue;
            }
            let length = prefix.chars().count();
            if found.as_ref().is_none_or(|(_, _, best)| length > *best) {
                found = Some((index, remainder.to_string(), length));
            }
        }
    }
    found.map(|(index, remainder, _)| (index, remainder))
}

fn op_find_agent_mcp_tool(args: &[Value]) -> Result<Value, String> {
    let names = text_array(arg(args, 0)?)?;
    let tool = text_ref(arg(args, 1)?)?;
    match find_tool_in_names(&names, tool) {
        Some((index, remainder)) => value_result(Value::Array(vec![
            Value::from(index as u64),
            Value::String(remainder),
        ])),
        None => value_result(Value::Null),
    }
}

fn op_is_server_tool(args: &[Value]) -> Result<Value, String> {
    let tool = text_ref(arg(args, 0)?)?;
    let names = text_array(arg(args, 1)?)?;
    value_result(Value::Bool(names.iter().any(|name| name == tool)))
}

fn without_encoded_data(record: &Map<String, Value>, key: &str) -> Value {
    let mut shown = record.clone();
    if let Some(Value::String(data)) = shown.get(key) {
        let note = format!("[{} characters of base64 data left out]", data.len());
        shown.insert(key.to_string(), Value::String(note));
    }
    Value::Object(shown)
}

fn model_image_url(record: &Map<String, Value>, key: &str) -> Option<String> {
    let mime = record.get("mimeType")?.as_str()?;
    let data = record.get(key)?.as_str()?;
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
        .then(|| format!("data:{mime};base64,{data}"))
}

fn described_content_item(item: &Map<String, Value>) -> Value {
    let text = |value: Value| json!({ "type": "inputText", "text": value.to_string() });
    let Some(resource) = item.get("resource").and_then(Value::as_object) else {
        return text(without_encoded_data(item, "data"));
    };
    if let Some(url) = model_image_url(resource, "blob") {
        return json!({ "type": "inputImage", "imageUrl": url });
    }
    let mut shown = item.clone();
    shown.insert("resource".to_string(), without_encoded_data(resource, "blob"));
    text(Value::Object(shown))
}

fn op_tool_call_response(args: &[Value]) -> Result<Value, String> {
    let data = arg(args, 0)?.as_object().ok_or_else(invalid)?;
    let content = data
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut items: Vec<Value> = Vec::new();
    for entry in content {
        let item = record_of(entry)?;
        let item_type = item.get("type").and_then(Value::as_str).ok_or_else(invalid)?;
        let mut out = Map::new();
        match item_type {
            "text" => {
                out.insert("type".to_string(), Value::String("inputText".to_string()));
                out.insert(
                    "text".to_string(),
                    Value::String(record_text(item, "text")?),
                );
            }
            "image" => {
                let mime = record_text(item, "mimeType")?;
                let data = record_text(item, "data")?;
                out.insert("type".to_string(), Value::String("inputImage".to_string()));
                out.insert(
                    "imageUrl".to_string(),
                    Value::String(format!("data:{mime};base64,{data}")),
                );
            }
            _ => {
                items.push(described_content_item(item));
                continue;
            }
        }
        items.push(Value::Object(out));
    }
    let structured = data.get("structuredContent").unwrap_or(&Value::Null);
    if items.is_empty() {
        let text = if structured.is_null() {
            "{}".to_string()
        } else {
            serde_json::to_string(structured).map_err(|_| "internal".to_string())?
        };
        let mut item = Map::new();
        item.insert("type".to_string(), Value::String("inputText".to_string()));
        item.insert("text".to_string(), Value::String(text));
        items.push(Value::Object(item));
    }
    let is_error = data.get("isError") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(!is_error));
    out.insert("contentItems".to_string(), Value::Array(items));
    value_result(Value::Object(out))
}

fn op_describe_server(args: &[Value]) -> Result<Value, String> {
    let config = arg(args, 0)?.as_object().ok_or_else(invalid)?;
    let sign_ins = arg(args, 1)?.as_array().ok_or_else(invalid)?;
    let addressed_url = arg(args, 2)?.as_str().unwrap_or("");
    let name = config
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let transport = config
        .get("transport")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let enabled = config.get("enabled").and_then(Value::as_bool) == Some(true);
    let mut description = Map::new();
    description.insert("name".to_string(), Value::String(name));
    description.insert("transport".to_string(), Value::String(transport.clone()));
    description.insert("enabled".to_string(), Value::Bool(enabled));
    if transport == "http" {
        let config_id = config.get("id").and_then(Value::as_str).unwrap_or("");
        let sign_in = sign_ins.iter().find_map(|entry| {
            let sign_in_record = entry.as_object()?;
            if sign_in_record.get("mcpServerId").and_then(Value::as_str) == Some(config_id) {
                Some(sign_in_record.clone())
            } else {
                None
            }
        });
        let needs_sign_in = sign_in
            .as_ref()
            .and_then(|entry| entry.get("needsSignIn"))
            .and_then(Value::as_bool)
            == Some(true);
        let signed_in = sign_in
            .as_ref()
            .and_then(|entry| entry.get("signedIn"))
            .and_then(Value::as_bool)
            == Some(true);
        let headers: Vec<Value> = config
            .get("headers")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|entry| entry.as_object())
                    .map(|header| {
                        Value::String(
                            header
                                .get("key")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        description.insert("url".to_string(), Value::String(addressed_url.to_string()));
        description.insert("headerNames".to_string(), Value::Array(headers));
        description.insert("signedIn".to_string(), Value::Bool(signed_in));
        if needs_sign_in {
            description.insert("needsSignIn".to_string(), Value::Bool(true));
        }
    } else {
        let env_names: Vec<Value> = config
            .get("env")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|entry| entry.as_object())
                    .map(|pair| {
                        Value::String(
                            pair.get("key")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut names = env_names;
        if let Some(passthrough) = config.get("envPassthrough").and_then(Value::as_array) {
            names.extend(passthrough.iter().cloned());
        }
        description.insert(
            "command".to_string(),
            Value::String(
                config
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            ),
        );
        description.insert(
            "argumentCount".to_string(),
            Value::from(
                config
                    .get("args")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len) as u64,
            ),
        );
        description.insert("environmentNames".to_string(), Value::Array(names));
        let working_directory = config
            .get("workingDirectory")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !working_directory.is_empty() {
            description.insert(
                "workingDirectory".to_string(),
                Value::String(working_directory),
            );
        }
    }
    value_result(Value::Object(description))
}

fn server_moves(
    saved: &Map<String, Value>,
    next: &Map<String, Value>,
    saved_url_ok: bool,
    next_url_ok: bool,
    saved_origin: &str,
    next_origin: &str,
) -> Result<bool, String> {
    let saved_transport = cached_text(saved, "transport");
    let next_transport = cached_text(next, "transport");
    let command_eq = if saved_transport == "stdio" && next_transport == "stdio" {
        cached_text(saved, "command") == cached_text(next, "command")
    } else {
        true
    };
    let working_directory_eq = if saved_transport == "stdio" && next_transport == "stdio" {
        cached_text(saved, "workingDirectory") == cached_text(next, "workingDirectory")
    } else {
        true
    };
    let saved_args = if saved_transport == "stdio" {
        list_of_strings(saved, "args")
    } else {
        Vec::new()
    };
    let next_args = if next_transport == "stdio" {
        list_of_strings(next, "args")
    } else {
        Vec::new()
    };
    let saved_url = if saved_transport == "stdio" {
        String::new()
    } else {
        cached_text(saved, "url")
    };
    let next_url = if next_transport == "stdio" {
        String::new()
    } else {
        cached_text(next, "url")
    };
    Ok(if saved_transport != next_transport {
        true
    } else if saved_transport == "stdio" {
        !command_eq || !working_directory_eq || saved_args != next_args
    } else if !saved_url_ok || !next_url_ok {
        saved_url != next_url
    } else {
        saved_origin != next_origin
    })
}

fn cached_text(record: &Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn list_of_strings(record: &Map<String, Value>, key: &str) -> Vec<String> {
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

fn op_server_moves(args: &[Value]) -> Result<Value, String> {
    let saved = record_of(arg(args, 0)?)?;
    let next = record_of(arg(args, 1)?)?;
    let saved_url_ok = bool_value(arg(args, 2)?)?;
    let next_url_ok = bool_value(arg(args, 3)?)?;
    let saved_origin = text_ref(arg(args, 4)?)?;
    let next_origin = text_ref(arg(args, 5)?)?;
    let matched = server_moves(
        saved,
        next,
        saved_url_ok,
        next_url_ok,
        saved_origin,
        next_origin,
    )?;
    value_result(Value::Bool(matched))
}

fn server_target(config: &Map<String, Value>, addressed_url: &str) -> String {
    if config.get("transport").and_then(Value::as_str) == Some("http") {
        return addressed_url.to_string();
    }
    let mut line = config
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(Value::Array(args)) = config.get("args") {
        for item in args {
            line.push(' ');
            line.push_str(item.as_str().unwrap_or(""));
        }
    }
    let units: Vec<u16> = line.encode_utf16().collect();
    if units.len() > 500 {
        format!("{}…", String::from_utf16_lossy(&units[..499]))
    } else {
        line
    }
}

fn op_server_target(args: &[Value]) -> Result<Value, String> {
    let config = record_of(arg(args, 0)?)?;
    let addressed_url = text_ref(arg(args, 1)?)?;
    value_result(Value::String(server_target(config, addressed_url)))
}

fn merge_server_value(existing_arg: Option<&Value>, input_arg: &Value) -> Result<Value, String> {
    let existing = match existing_arg {
        Some(Value::Object(map)) => Some(map.clone()),
        _ => None,
    };
    let input = input_arg.as_object().ok_or_else(invalid)?;
    let base: Map<String, Value> = match existing {
        Some(value) => value,
        None => json!({
            "id": "",
            "name": input.get("name").and_then(Value::as_str).unwrap_or(""),
            "transport": if input.get("command").and_then(Value::as_str).is_some_and(|text| !text.is_empty()) {
                "stdio"
            } else {
                "http"
            },
            "enabled": true,
            "command": "",
            "args": [],
            "env": [],
            "envPassthrough": [],
            "workingDirectory": "",
            "url": "",
            "headers": [],
        })
        .as_object()
        .cloned()
        .unwrap_or_default(),
    };
    let transport = match input.get("transport").and_then(Value::as_str) {
        Some(text) => text.to_string(),
        None => {
            if input.get("url").and_then(Value::as_str).is_some_and(|text| !text.is_empty()) {
                "http".to_string()
            } else if input.get("command").and_then(Value::as_str).is_some_and(|text| !text.is_empty()) {
                "stdio".to_string()
            } else {
                cached_text(&base, "transport")
            }
        }
    };
    let same_header = |left: &str, right: &str| -> bool {
        left.trim().to_lowercase() == right.trim().to_lowercase()
    };
    let saved_headers: Vec<Value> = base
        .get("headers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let merged_headers: Vec<Value> = match input.get("headers").and_then(Value::as_array) {
        None => saved_headers.clone(),
        Some(input_headers) => {
            let name_of = |entry: &Value| -> String {
                entry
                    .as_object()
                    .and_then(|record| record.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            let mut merged: Vec<Value> = saved_headers
                .iter()
                .filter(|pair| {
                    pair.as_object().is_some_and(|record| {
                        !input_headers.iter().any(|header| {
                            same_header(&name_of(header), &cached_text(record, "key"))
                        })
                    })
                })
                .cloned()
                .collect();
            for (index, header) in input_headers.iter().enumerate() {
                let duplicated = input_headers[index + 1..]
                    .iter()
                    .any(|later| same_header(&name_of(later), &name_of(header)));
                if duplicated {
                    continue;
                }
                if let Some(record) = header.as_object() {
                    let value = record
                        .get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if !value.is_empty() {
                        merged.push(json!({
                            "key": name_of(header),
                            "value": value,
                        }));
                    }
                }
            }
            merged
        }
    };
    let mut merged = base.clone();
    merged.insert("transport".to_string(), Value::String(transport));
    if let Some(enabled) = input.get("enabled").and_then(Value::as_bool) {
        merged.insert("enabled".to_string(), Value::Bool(enabled));
    }
    for key in ["url", "command", "args", "workingDirectory"] {
        if let Some(value) = input.get(key)
            && !value.is_null()
        {
            merged.insert(key.to_string(), value.clone());
        }
    }
    merged.insert("headers".to_string(), Value::Array(merged_headers));
    Ok(Value::Object(merged))
}

fn op_merge_server(args: &[Value]) -> Result<Value, String> {
    let existing = args.first().filter(|value| !value.is_null());
    let input = arg(args, 1)?;
    value_result(merge_server_value(existing, input)?)
}

fn same_header_name(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

fn op_save_prep(args: &[Value]) -> Result<Value, String> {
    let saved = match args.first() {
        Some(Value::Object(map)) => Some(map),
        _ => None,
    };
    let next = arg(args, 1)?.as_object().ok_or_else(invalid)?;
    let headers = arg(args, 2)?.as_array().ok_or_else(invalid)?;
    let saved_url_ok = bool_value(arg(args, 3)?)?;
    let next_url_ok = bool_value(arg(args, 4)?)?;
    let saved_origin = text_ref(arg(args, 5)?)?;
    let next_origin = text_ref(arg(args, 6)?)?;
    let addressed_url = text_ref(arg(args, 7)?)?;
    let error = config_error_value(next);
    let next_transport = next.get("transport").and_then(Value::as_str).unwrap_or("");
    let headers_http = !headers.is_empty() && next_transport != "http";
    let mut header_values: Vec<Value> = Vec::new();
    let mut unique_names: Vec<String> = Vec::new();
    for header in headers {
        let Some(record) = header.as_object() else {
            continue;
        };
        let value = record.get("value").and_then(Value::as_str).unwrap_or("");
        if !value.is_empty() {
            header_values.push(Value::String(value.to_string()));
        }
        if let Some(name) = record.get("name").and_then(Value::as_str)
            && !unique_names.iter().any(|known| known == name)
        {
            unique_names.push(name.to_string());
        }
    }
    let header_names = unique_names.join(", ");
    let keys_move = match saved {
        Some(saved) => {
            let remaining_headers: Vec<Value> = saved
                .get("headers")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter(|pair| {
                            let pair_key = pair
                                .as_object()
                                .map(|record| cached_text(record, "key"))
                                .unwrap_or_default();
                            !headers.iter().any(|header| {
                                let header_name = header
                                    .as_object()
                                    .and_then(|record| record.get("name"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("");
                                same_header_name(header_name, &pair_key)
                            })
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let has_headers = !remaining_headers.is_empty();
            let has_env = saved
                .get("env")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty());
            let has_passthrough = saved
                .get("envPassthrough")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty());
            let has_secrets = has_headers || has_env || has_passthrough;
            has_secrets
                && server_moves(
                    saved,
                    next,
                    saved_url_ok,
                    next_url_ok,
                    saved_origin,
                    next_origin,
                )?
        }
        None => false,
    };
    let target = server_target(next, addressed_url);
    let error_value = error.map_or(Value::Null, Value::String);
    value_result(Value::Array(vec![
        error_value,
        Value::Bool(headers_http),
        Value::Array(header_values),
        Value::Bool(keys_move),
        Value::String(target),
        Value::String(header_names),
    ]))
}

fn config_error_value(config: &Map<String, Value>) -> Option<String> {
    let name = js_trim(config.get("name").and_then(Value::as_str).unwrap_or(""));
    if name.is_empty() {
        return Some("Enter a name for this MCP server.".to_string());
    }
    if utf16_len(name) > 80 {
        return Some("Use 80 characters or fewer for the name.".to_string());
    }
    let lower = name.to_lowercase();
    if lower == "openbot" || lower == "openbot_browser" || lower == "computer_use" {
        return Some(format!("OpenBot already uses the name {name}."));
    }
    if config.get("transport").and_then(Value::as_str) == Some("stdio") {
        if js_trim(config.get("command").and_then(Value::as_str).unwrap_or("")).is_empty() {
            return Some("Enter the command that launches this server.".to_string());
        }
        return None;
    }
    if !is_http_url(config.get("url").and_then(Value::as_str).unwrap_or("")) {
        return Some("Enter an http or https address.".to_string());
    }
    if let Some(Value::Array(headers)) = config.get("headers") {
        for header in headers {
            let key = header.get("key").and_then(Value::as_str).unwrap_or("");
            if !is_mcp_header_name(key) {
                return Some("Header names cannot contain spaces or symbols such as : ( ) /. Use a name such as Authorization, and put the key or token in Value.".to_string());
            }
        }
    }
    None
}

fn op_app_disabled(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("disabled".to_string()));
    out.insert("server".to_string(), server);
    out.insert(
        "next".to_string(),
        Value::String(APP_DISABLED_NEXT.to_string()),
    );
    value_result(Value::Object(out))
}

fn op_app_ready(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let tool_count = arg(args, 1)?.clone();
    let tools = arg(args, 2)?.clone();
    let zero = tool_count.as_i64() == Some(0);
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("ready".to_string()));
    out.insert("server".to_string(), server);
    out.insert("toolCount".to_string(), tool_count);
    out.insert("tools".to_string(), tools);
    out.insert(
        "next".to_string(),
        Value::String(if zero {
            NO_TOOLS_NEXT.to_string()
        } else {
            APP_ANSWER_NEXT.to_string()
        }),
    );
    value_result(Value::Object(out))
}

fn op_app_not_running(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let error = arg(args, 1)?.clone();
    let setup_steps = arg(args, 2)?.clone();
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("not_running".to_string()));
    out.insert("server".to_string(), server);
    out.insert("error".to_string(), error);
    out.insert("setupSteps".to_string(), setup_steps);
    out.insert(
        "next".to_string(),
        Value::String(APP_SETUP_NEXT.to_string()),
    );
    value_result(Value::Object(out))
}

fn op_test_refused(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let tool_count = arg(args, 1)?.clone();
    let tools = arg(args, 2)?.clone();
    let error = arg(args, 3)?.clone();
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("ready".to_string()));
    out.insert("server".to_string(), server);
    out.insert("toolCount".to_string(), tool_count);
    out.insert("tools".to_string(), tools);
    out.insert("error".to_string(), error);
    out.insert(
        "next".to_string(),
        Value::String(SIGN_IN_APP_NEXT.to_string()),
    );
    value_result(Value::Object(out))
}

fn op_test_offered(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let tool_count = arg(args, 1)?.clone();
    let tools = arg(args, 2)?.clone();
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("ready".to_string()));
    out.insert("server".to_string(), server);
    out.insert("toolCount".to_string(), tool_count);
    out.insert("tools".to_string(), tools);
    out.insert(
        "next".to_string(),
        Value::String(format!("{TEST_OFFER_PREFIX}{SIGN_IN_NEXT}")),
    );
    value_result(Value::Object(out))
}

fn op_outcome_ready(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let tool_count = arg(args, 1)?.clone();
    let tools = arg(args, 2)?.clone();
    let applies = bool_value(arg(args, 3)?)?;
    let zero = tool_count.as_i64() == Some(0);
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("ready".to_string()));
    out.insert("server".to_string(), server);
    out.insert("toolCount".to_string(), tool_count);
    out.insert("tools".to_string(), tools);
    if applies {
        out.insert(
            "appliesFrom".to_string(),
            Value::String("the next turn of each agent".to_string()),
        );
    }
    if zero {
        out.insert("next".to_string(), Value::String(NO_TOOLS_NEXT.to_string()));
    }
    value_result(Value::Object(out))
}

fn op_needs_sign_in_body(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let failure = opt_text_arg(args, 1)?;
    let request_prefix = bool_value(arg(args, 2)?)?;
    let when = if request_prefix { WHEN_REQUEST_PREFIX } else { "" };
    let next = match &failure {
        Some(_) => format!("{when}{FAILURE_PREFIX}{SIGN_IN_NEXT}"),
        None => format!("{when}{SIGN_IN_NEXT}"),
    };
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("needs_sign_in".to_string()));
    out.insert("server".to_string(), server);
    out.insert("next".to_string(), Value::String(next));
    if let Some(error) = failure {
        out.insert("lastSignInError".to_string(), Value::String(error));
    }
    value_result(Value::Object(out))
}

fn op_sign_in_refused_body(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let error = arg(args, 1)?.clone();
    let request_prefix = bool_value(arg(args, 2)?)?;
    let next = if request_prefix {
        format!("{WHEN_REQUEST_PREFIX}{SIGN_IN_APP_NEXT}")
    } else {
        SIGN_IN_APP_NEXT.to_string()
    };
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("error".to_string()));
    out.insert("server".to_string(), server);
    out.insert("error".to_string(), error);
    out.insert("next".to_string(), Value::String(next));
    value_result(Value::Object(out))
}

fn op_needs_key_body(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let error = arg(args, 1)?.clone();
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("needs_key".to_string()));
    out.insert("server".to_string(), server);
    out.insert("error".to_string(), error);
    out.insert(
        "next".to_string(),
        Value::String(NEEDS_KEY_NEXT.to_string()),
    );
    value_result(Value::Object(out))
}

fn op_error_outcome_body(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let error = arg(args, 1)?.clone();
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("error".to_string()));
    out.insert("server".to_string(), server);
    out.insert("error".to_string(), error);
    value_result(Value::Object(out))
}

fn op_save_disabled_body(args: &[Value]) -> Result<Value, String> {
    let server = arg(args, 0)?.clone();
    let mut out = Map::new();
    out.insert("status".to_string(), Value::String("disabled".to_string()));
    out.insert("server".to_string(), server);
    out.insert(
        "appliesFrom".to_string(),
        Value::String("the next turn of each agent".to_string()),
    );
    value_result(Value::Object(out))
}

fn op_mask(args: &[Value]) -> Result<Value, String> {
    let text = text_ref(arg(args, 0)?)?;
    let values = text_array(arg(args, 1)?)?;
    value_result(Value::String(mask_values(text, &values)))
}

fn op_mask_many(args: &[Value]) -> Result<Value, String> {
    let texts = text_array(arg(args, 0)?)?;
    let values = text_array(arg(args, 1)?)?;
    let masked: Vec<Value> = texts
        .iter()
        .map(|text| Value::String(mask_values(text, &values)))
        .collect();
    value_result(Value::Array(masked))
}

fn op_longest_spaced(args: &[Value]) -> Result<Value, String> {
    let values = text_array(arg(args, 0)?)?;
    let mut longest: usize = 0;
    for value in &values {
        if utf16_len(value) < 4 || is_config_literal(value) {
            continue;
        }
        if value.chars().any(char::is_whitespace) {
            longest = longest.max(utf16_len(value));
        }
    }
    value_result(Value::from(longest as u64))
}

fn op_is_inherited(args: &[Value]) -> Result<Value, String> {
    let name = text_ref(arg(args, 0)?)?;
    let value = text_ref(arg(args, 1)?)?;
    let env_value = opt_text_arg(args, 2)?;
    let upper = name.to_ascii_uppercase();
    let matched = USER_PROFILE_VARIABLES.contains(&upper.as_str())
        && env_value.as_deref() == Some(value);
    value_result(Value::Bool(matched))
}

fn op_secret_values(args: &[Value]) -> Result<Value, String> {
    let entries = arg(args, 0)?.as_array().ok_or_else(invalid)?;
    let mut seen: Vec<String> = Vec::new();
    for entry in entries {
        let Some(record) = entry.as_object() else {
            continue;
        };
        for group in ["envValues", "headerValues", "urlValues"] {
            if let Some(items) = record.get(group).and_then(Value::as_array) {
                for item in items.iter().filter_map(Value::as_str) {
                    if utf16_len(item) >= 4 && !seen.iter().any(|known| known == item) {
                        seen.push(item.to_string());
                    }
                }
            }
        }
    }
    value_result(Value::Array(seen.into_iter().map(Value::String).collect()))
}



const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) =
            (state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7]);
        for i in 0..64 {
            let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(big_s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = big_s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut out = String::with_capacity(64);
    for value in state {
        out.push_str(&format!("{value:08x}"));
    }
    out
}

fn reserved_server_name(name: &str) -> bool {
    let lowered = js_trim(name).to_lowercase();
    lowered == "openbot" || lowered == "openbot_browser"
}

fn fingerprint_entry(config: &Value) -> Result<Option<String>, String> {
    let record = config.as_object().ok_or_else(invalid)?;
    let enabled = record.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    let name = record.get("name").and_then(Value::as_str).unwrap_or("");
    if !enabled || reserved_server_name(name) {
        return Ok(None);
    }
    let transport = record.get("transport").and_then(Value::as_str).unwrap_or("");
    let command = record.get("command").and_then(Value::as_str).unwrap_or("");
    let args = list_of_strings(record, "args");
    let env_passthrough = list_of_strings(record, "envPassthrough");
    let env_pairs: Vec<(String, String)> = record
        .get("env")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_object()?;
                    Some((
                        pair.get("key").and_then(Value::as_str).unwrap_or("").to_string(),
                        pair.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                    ))
                })
                .collect::<Vec<(String, String)>>()
        })
        .unwrap_or_default();
    let header_pairs: Vec<(String, String)> = record
        .get("headers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_object()?;
                    Some((
                        pair.get("key").and_then(Value::as_str).unwrap_or("").to_string(),
                        pair.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                    ))
                })
                .collect::<Vec<(String, String)>>()
        })
        .unwrap_or_default();
    let env_keys: Vec<String> = env_pairs.iter().map(|(key, _)| key.clone()).collect();
    let header_keys: Vec<String> = header_pairs.iter().map(|(key, _)| key.clone()).collect();
    let mut secret_pairs: Vec<String> = Vec::new();
    for (key, value) in env_pairs.into_iter().chain(header_pairs.into_iter()) {
        secret_pairs.push(format!("{key}={value}"));
    }
    let digest = sha256_hex(secret_pairs.join("\u{0}").as_bytes());
    let working_directory = record
        .get("workingDirectory")
        .and_then(Value::as_str)
        .unwrap_or("");
    let url = record.get("url").and_then(Value::as_str).unwrap_or("");
    Ok(Some(
        [
            name.to_string(),
            transport.to_string(),
            command.to_string(),
            args.join("\u{0}"),
            env_passthrough.join("\u{0}"),
            env_keys.join("\u{0}"),
            working_directory.to_string(),
            url.to_string(),
            header_keys.join("\u{0}"),
            digest,
        ]
        .join("\u{1}"),
    ))
}

fn fingerprint_values(configs: &[Value]) -> Result<Vec<String>, String> {
    let mut values: Vec<String> = Vec::new();
    for config in configs {
        if let Some(value) = fingerprint_entry(config)? {
            values.push(value);
        }
    }
    values.sort();
    Ok(values)
}

fn op_probe_check(args: &[Value]) -> Result<Value, String> {
    let instance = arg(args, 0)?.clone();
    let id = text_ref(arg(args, 1)?)?.to_string();
    let enabled_config = args.get(2).filter(|value| !value.is_null()).cloned();
    let next = arg(args, 3)?.clone();
    let tool_count = arg(args, 4)?.clone();
    let tools = arg(args, 5)?.clone();
    let route_failed = bool_value(arg(args, 6)?)?;
    let route_present = bool_value(arg(args, 7)?)?;
    let enabled_values = match &enabled_config {
        Some(config) => fingerprint_values(std::slice::from_ref(config))?,
        None => Vec::new(),
    };
    let fingerprint = enabled_values.first().cloned();
    let next_config = match next {
        Value::Object(mut map) => {
            map.insert("enabled".to_string(), Value::Bool(true));
            Value::Object(map)
        }
        other => other,
    };
    let next_values = fingerprint_values(&[next_config])?;
    let enabled_fingerprint = next_values.first().cloned();
    let Some(fingerprint) = fingerprint else {
        return op_probe_transition(&[
            instance,
            Value::String(id),
            Value::Null,
            Value::Null,
            tool_count,
            tools,
            Value::Bool(route_failed),
            Value::Bool(route_present),
        ]);
    };
    let Some(enabled_fingerprint) = enabled_fingerprint else {
        return op_probe_transition(&[
            instance,
            Value::String(id),
            Value::Null,
            Value::Null,
            tool_count,
            tools,
            Value::Bool(route_failed),
            Value::Bool(route_present),
        ]);
    };
    if fingerprint != enabled_fingerprint {
        return value_result(Value::Array(vec![Value::Bool(false), Value::Bool(false)]));
    }
    op_probe_transition(&[
        instance,
        Value::String(id),
        Value::String(fingerprint),
        Value::String(enabled_fingerprint),
        tool_count,
        tools,
        Value::Bool(route_failed),
        Value::Bool(route_present),
    ])
}

fn js_url_origin(raw: &str) -> Option<String> {
    let trimmed = js_trim(raw);
    let parts = url_parse(trimmed)?;
    match parts.scheme.as_str() {
        "http" | "https" | "ws" | "wss" | "ftp" => {
            if parts.host.is_empty() {
                return None;
            }
            let host = parts.host.to_lowercase();
            let port = match &parts.port {
                Some(port) if url_default_port(&parts.scheme) == Some(port.as_str()) => None,
                Some(port) => Some(port.clone()),
                None => None,
            };
            match port {
                Some(port) => Some(format!("{}://{host}:{port}", parts.scheme)),
                None => Some(format!("{}://{host}", parts.scheme)),
            }
        }
        _ => Some("null".to_string()),
    }
}

fn addressed_url(raw: &str) -> String {
    let trimmed = js_trim(raw);
    let Some(parts) = url_parse(trimmed) else {
        return raw.to_string();
    };
    let Some(origin) = js_url_origin(raw) else {
        return raw.to_string();
    };
    format!("{origin}{}", parts.pathname)
}

fn op_list_servers(args: &[Value]) -> Result<Value, String> {
    let configs = arg(args, 0)?.as_array().ok_or_else(invalid)?;
    let built_in = arg(args, 1)?.as_array().ok_or_else(invalid)?;
    let sign_ins = arg(args, 2)?.as_array().ok_or_else(invalid)?;
    let allowed = arg(args, 3)?.as_array().ok_or_else(invalid)?;
    let mut servers: Vec<Value> = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        let url = config.get("url").and_then(Value::as_str).unwrap_or("");
        let addressed = addressed_url(url);
        let mut descriptor = op_value(op_describe_server(&[
            config.clone(),
            Value::Array(sign_ins.clone()),
            Value::String(addressed),
        ])?)?;
        if let Some(map) = descriptor.as_object_mut() {
            map.insert(
                "forYou".to_string(),
                Value::Bool(allowed.get(index).and_then(Value::as_bool).unwrap_or(false)),
            );
        }
        servers.push(descriptor);
    }
    for config in built_in {
        let mut map = Map::new();
        map.insert(
            "name".to_string(),
            Value::String(field_text(config, "name")),
        );
        map.insert(
            "transport".to_string(),
            Value::String(field_text(config, "transport")),
        );
        map.insert("enabled".to_string(), Value::Bool(true));
        map.insert("builtIn".to_string(), Value::Bool(true));
        servers.push(Value::Object(map));
    }
    value_result(Value::Array(servers))
}

fn op_search_start(args: &[Value]) -> Result<Value, String> {
    let configs = arg(args, 0)?.as_array().ok_or_else(invalid)?;
    let sign_ins = arg(args, 1)?.as_array().ok_or_else(invalid)?;
    let mut signed: HashSet<String> = HashSet::new();
    for entry in sign_ins {
        let Some(record) = entry.as_object() else {
            continue;
        };
        if record.get("signedIn") == Some(&Value::Bool(true))
            && let Some(id) = record.get("mcpServerId").and_then(Value::as_str)
        {
            signed.insert(id.to_string());
        }
    }
    let mut out: Vec<Value> = Vec::new();
    for config in configs {
        let enabled = config.get("enabled") == Some(&Value::Bool(true));
        let http = config.get("transport").and_then(Value::as_str) == Some("http");
        let id = config.get("id").and_then(Value::as_str).unwrap_or("");
        if enabled && http && !signed.contains(id) {
            out.push(config.clone());
        }
    }
    value_result(Value::Array(out))
}

fn op_value(value: Value) -> Result<Value, String> {
    value.get("value").cloned().ok_or_else(invalid)
}

fn needs_sign_in(sign_ins: &[Value], config: &Value) -> bool {
    let id = config.get("id").and_then(Value::as_str).unwrap_or("");
    sign_ins.iter().any(|entry| {
        entry.as_object().is_some_and(|record| {
            record.get("mcpServerId").and_then(Value::as_str) == Some(id)
                && record.get("needsSignIn") == Some(&Value::Bool(true))
        })
    })
}

fn describe_config(config: &Value, sign_ins: &[Value]) -> Result<Value, String> {
    let url = config.get("url").and_then(Value::as_str).unwrap_or("");
    op_value(op_describe_server(&[
        config.clone(),
        Value::Array(sign_ins.to_vec()),
        Value::String(addressed_url(url)),
    ])?)
}

fn state_list(state: &Map<String, Value>, key: &str) -> Vec<Value> {
    state
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn state_update_snapshot(state: &mut Map<String, Value>, obs: &Value) {
    if let Some(record) = obs.as_object() {
        if let Some(value) = record.get("l") {
            state.insert("l".to_string(), value.clone());
        }
        if let Some(value) = record.get("b") {
            state.insert("b".to_string(), value.clone());
        }
        if let Some(value) = record.get("s") {
            state.insert("si".to_string(), value.clone());
        }
    }
}

fn flow_action(kind: &str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("k".to_string(), Value::String(kind.to_string()));
    map
}

fn flow_reply(state: Map<String, Value>, mut action: Map<String, Value>) -> Value {
    action.insert("s".to_string(), Value::Object(state));
    Value::Object(action)
}

fn flow_done(state: Map<String, Value>, body: Value) -> Result<Value, String> {
    let mut action = flow_action("z");
    action.insert("b".to_string(), body);
    let mut state = state;
    state.insert("pc".to_string(), Value::String("done".to_string()));
    Ok(flow_reply(state, action))
}

fn flow_null(state: Map<String, Value>) -> Result<Value, String> {
    let mut state = state;
    state.insert("pc".to_string(), Value::String("done".to_string()));
    let action = flow_action("n");
    Ok(flow_reply(state, action))
}

fn flow_terminal(state: Map<String, Value>, mut action: Map<String, Value>) -> Result<Value, String> {
    let mut state = state;
    state.insert("pc".to_string(), Value::String("done".to_string()));
    action.insert("k".to_string(), Value::String("t".to_string()));
    Ok(flow_reply(state, action))
}

fn find_config_by_name(list: &[Value], name: &str) -> Option<Value> {
    list.iter()
        .find(|config| config.get("name").and_then(Value::as_str) == Some(name))
        .cloned()
}

fn lookup_handle_server(state: &Map<String, Value>, name: &str) -> Result<Option<Value>, Value> {
    let list = state_list(state, "l");
    if let Some(config) = find_config_by_name(&list, name) {
        return Ok(Some(config));
    }
    let built_in = state_list(state, "b");
    let is_built_in = built_in
        .iter()
        .any(|config| config.get("name").and_then(Value::as_str) == Some(name));
    let mut action = flow_action("t");
    action.insert("m".to_string(), Value::String("u".to_string()));
    action.insert("n".to_string(), Value::String(name.to_string()));
    action.insert("z".to_string(), Value::Bool(is_built_in));
    Err(Value::Object(action))
}

fn save_prep_values(
    saved: Option<&Value>,
    next: &Value,
    headers: &Value,
) -> Result<Value, String> {
    let saved_value = saved.cloned().unwrap_or(Value::Null);
    let next_record = next.as_object().ok_or_else(invalid)?;
    let next_url = next_record
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("");
    let saved_url = saved
        .and_then(|value| value.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let saved_ok = js_url_origin(saved_url).is_some();
    let next_ok = js_url_origin(next_url).is_some();
    let saved_origin = js_url_origin(saved_url).unwrap_or_default();
    let next_origin = js_url_origin(next_url).unwrap_or_default();
    let addressed = addressed_url(next_url);
    op_value(op_save_prep(&[
        saved_value,
        next.clone(),
        headers.clone(),
        Value::Bool(saved_ok),
        Value::Bool(next_ok),
        Value::String(saved_origin),
        Value::String(next_origin),
        Value::String(addressed),
    ])?)
}

fn approval_for_save(state: &mut Map<String, Value>, prep: &Value) -> Result<Value, String> {
    let next = state
        .get("f")
        .cloned()
        .ok_or_else(invalid)?;
    let next_record = record_of(&next)?;
    let transport = next_record
        .get("transport")
        .and_then(Value::as_str)
        .unwrap_or("");
    let cwd = if transport == "stdio" {
        let working = next_record
            .get("workingDirectory")
            .and_then(Value::as_str)
            .unwrap_or("");
        if working.is_empty() {
            Value::Null
        } else {
            Value::String(working.to_string())
        }
    } else {
        Value::Null
    };
    let entries = prep.as_array().ok_or_else(invalid)?;
    let target = entries.get(4).and_then(Value::as_str).unwrap_or("");
    let header_names = entries.get(5).and_then(Value::as_str).unwrap_or("");
    let saved = state.get("saved").is_some_and(|value| !value.is_null());
    let mut action = flow_action("a");
    action.insert("q".to_string(), Value::Bool(saved));
    action.insert(
        "n".to_string(),
        Value::String(field_text(&next, "name")),
    );
    action.insert("g".to_string(), Value::String(target.to_string()));
    action.insert("h".to_string(), Value::String(header_names.to_string()));
    action.insert("u".to_string(), cwd);
    state.insert("pc".to_string(), Value::String("save_after_approve".to_string()));
    Ok(flow_reply(state.clone(), action))
}

fn start_save(state: &mut Map<String, Value>, marker: &str) -> Result<Value, String> {
    let next = state.get("f").cloned().ok_or_else(invalid)?;
    let list = state_list(state, "l");
    let old_ids: Vec<Value> = list
        .iter()
        .filter_map(|config| config.get("id").and_then(Value::as_str))
        .map(|id| Value::String(id.to_string()))
        .collect();
    state.insert("old".to_string(), Value::Array(old_ids));
    state.insert("aft".to_string(), Value::String(marker.to_string()));
    let mut action = flow_action("v");
    action.insert("c".to_string(), next);
    state.insert("pc".to_string(), Value::String("save_saved".to_string()));
    let reply = flow_reply(state.clone(), action);
    Ok(reply)
}

fn outcome_start(state: &mut Map<String, Value>) -> Result<Value, String> {
    let source = state.get("oc").cloned().ok_or_else(invalid)?;
    let list = state_list(state, "l");
    let g = find_config_by_name(&list, &field_text(&source, "name")).unwrap_or(source);
    let outcome = state.get("oo").cloned().ok_or_else(invalid)?;
    let sign_ins = state_list(state, "si");
    let server = describe_config(&g, &sign_ins)?;
    state.insert("oc".to_string(), g.clone());
    state.insert("osrv".to_string(), server.clone());
    let error = outcome.get("error").cloned().unwrap_or(Value::Null);
    let needs = outcome.get("needs").and_then(Value::as_str);
    if error.is_null() && !needs_sign_in(&sign_ins, &g) {
        let applies = state.get("oa") == Some(&Value::Bool(true));
        let tool_count = outcome.get("toolCount").cloned().unwrap_or(Value::from(0));
        let tools = outcome
            .get("tools")
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        let body = op_value(op_outcome_ready(&[
            server,
            tool_count,
            tools,
            Value::Bool(applies),
        ])?)?;
        return flow_done(state.clone(), body);
    }
    if error.is_null() || needs == Some("sign_in") {
        if needs == Some("sign_in") {
            let mut action = flow_action("o");
            action.insert("c".to_string(), g);
            state.insert("pc".to_string(), Value::String("out_offer".to_string()));
            return Ok(flow_reply(state.clone(), action));
        }
        let mut action = flow_action("s");
        action.insert("c".to_string(), g);
        state.insert("pc".to_string(), Value::String("out_failure".to_string()));
        return Ok(flow_reply(state.clone(), action));
    }
    let error_text = error.as_str().unwrap_or("");
    let mut action = flow_action("j");
    action.insert("x".to_string(), Value::String(error_text.to_string()));
    state.insert("pc".to_string(), Value::String("out_redact".to_string()));
    Ok(flow_reply(state.clone(), action))
}

fn flow_start(mode: &str, data: &Value) -> Result<Value, String> {
    let record = data.as_object().ok_or_else(invalid)?;
    let mut state = Map::new();
    state.insert("mode".to_string(), Value::String(mode.to_string()));
    state.insert(
        "l".to_string(),
        record
            .get("l")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    state.insert(
        "b".to_string(),
        record
            .get("b")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    state.insert(
        "si".to_string(),
        record
            .get("s")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    state.insert(
        "err".to_string(),
        record
            .get("e")
            .cloned()
            .unwrap_or(Value::String(String::new())),
    );
    match mode {
        "h" => {
            let tool = record
                .get("t")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let args = record.get("v").cloned().unwrap_or(Value::Null);
            state.insert("args".to_string(), args.clone());
            match tool {
                "list_mcp_servers" => return Err(invalid()),
                "test_mcp_server" => {
                    let name = args
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?;
                    let config = match lookup_handle_server(&state, name) {
                        Ok(Some(config)) => config,
                        Ok(None) => return Err(invalid()),
                        Err(action) => return flow_terminal(state, record_of(&action)?.clone()),
                    };
                    state.insert("cfg".to_string(), config.clone());
                    state.insert("pc".to_string(), Value::String("test_inspect".to_string()));
                    let mut action = flow_action("i");
                    action.insert("c".to_string(), config);
                    action.insert("t".to_string(), Value::Bool(true));
                    Ok(flow_reply(state, action))
                }
                "save_mcp_server" => {
                    let name = args
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?;
                    let list = state_list(&state, "l");
                    let saved = find_config_by_name(&list, name);
                    state.insert("saved".to_string(), saved.clone().unwrap_or(Value::Null));
                    let base = match saved.as_ref() {
                        Some(config) => merge_server_value(Some(config), &args)?,
                        None => merge_server_value(None, &args)?,
                    };
                    let normalized = normalize_config(&base)?;
                    let mut action = flow_action("c");
                    action.insert("c".to_string(), normalized);
                    state.insert(
                        "pc".to_string(),
                        Value::String("save_account".to_string()),
                    );
                    Ok(flow_reply(state, action))
                }
                "set_mcp_server_enabled" => {
                    let name = args
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?;
                    let enabled = args
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .ok_or_else(invalid)?;
                    let config = match lookup_handle_server(&state, name) {
                        Ok(Some(config)) => config,
                        Ok(None) => return Err(invalid()),
                        Err(action) => return flow_terminal(state, record_of(&action)?.clone()),
                    };
                    let id = field_text(&config, "id");
                    let cfg_name = field_text(&config, "name");
                    state.insert("id".to_string(), Value::String(id));
                    state.insert("name".to_string(), Value::String(cfg_name.clone()));
                    state.insert("en".to_string(), Value::Bool(enabled));
                    let mut action = flow_action("p");
                    action.insert(
                        "p".to_string(),
                        Value::String(if enabled { "e" } else { "d" }.to_string()),
                    );
                    action.insert("n".to_string(), Value::String(cfg_name));
                    state.insert(
                        "pc".to_string(),
                        Value::String("set_after_approve".to_string()),
                    );
                    Ok(flow_reply(state, action))
                }
                "remove_mcp_server" => {
                    let name = args
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?;
                    let config = match lookup_handle_server(&state, name) {
                        Ok(Some(config)) => config,
                        Ok(None) => return Err(invalid()),
                        Err(action) => return flow_terminal(state, record_of(&action)?.clone()),
                    };
                    let id = field_text(&config, "id");
                    let cfg_name = field_text(&config, "name");
                    state.insert("id".to_string(), Value::String(id));
                    state.insert("name".to_string(), Value::String(cfg_name.clone()));
                    let mut action = flow_action("p");
                    action.insert("p".to_string(), Value::String("r".to_string()));
                    action.insert("n".to_string(), Value::String(cfg_name));
                    state.insert(
                        "pc".to_string(),
                        Value::String("remove_after_approve".to_string()),
                    );
                    Ok(flow_reply(state, action))
                }
                _ => Err(invalid()),
            }
        }
        "m" => {
            let config = record.get("c").cloned().ok_or_else(invalid)?;
            state.insert("cfg".to_string(), config.clone());
            state.insert(
                "setup".to_string(),
                record
                    .get("p")
                    .cloned()
                    .unwrap_or(Value::Array(Vec::new())),
            );
            let sign_ins = state_list(&state, "si");
            let server = describe_config(&config, &sign_ins)?;
            state.insert("srv".to_string(), server.clone());
            if config.get("enabled") != Some(&Value::Bool(true)) {
                let body = op_value(op_app_disabled(&[server])?)?;
                return flow_done(state, body);
            }
            state.insert("pc".to_string(), Value::String("app_inspect".to_string()));
            let mut action = flow_action("i");
            action.insert("c".to_string(), config);
            action.insert("t".to_string(), Value::Bool(false));
            Ok(flow_reply(state, action))
        }
        "s" => {
            let config = record.get("c").cloned().ok_or_else(invalid)?;
            state.insert("cfg".to_string(), config.clone());
            let sign_ins = state_list(&state, "si");
            let server = describe_config(&config, &sign_ins)?;
            state.insert("srv".to_string(), server);
            state.insert(
                "pc".to_string(),
                Value::String("search_inspect".to_string()),
            );
            let mut action = flow_action("i");
            action.insert("c".to_string(), config);
            action.insert("t".to_string(), Value::Bool(false));
            Ok(flow_reply(state, action))
        }
        _ => Err(invalid()),
    }
}

fn flow_step(mut state: Map<String, Value>, obs: &Value) -> Result<Value, String> {
    state_update_snapshot(&mut state, obs);
    let pc = state
        .get("pc")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match pc.as_str() {
        "test_inspect" => {
            state.insert("oo".to_string(), obs.clone());
            state.insert("oa".to_string(), Value::Bool(false));
            state.insert("op".to_string(), Value::Bool(false));
            let error = obs.get("error").cloned().unwrap_or(Value::Null);
            if error.is_null() {
                let config = state.get("cfg").cloned().ok_or_else(invalid)?;
                let mut action = flow_action("o");
                action.insert("c".to_string(), config);
                state.insert("pc".to_string(), Value::String("test_offer".to_string()));
                Ok(flow_reply(state, action))
            } else {
                let config = state.get("cfg").cloned().ok_or_else(invalid)?;
                state.insert("oc".to_string(), config);
                outcome_start(&mut state)
            }
        }
        "test_offer" => {
            let offer = obs.as_str().unwrap_or("none");
            let config = state.get("cfg").cloned().ok_or_else(invalid)?;
            let outcome = state.get("oo").cloned().ok_or_else(invalid)?;
            if offer == "refused" {
                let sign_ins = state_list(&state, "si");
                let server = describe_config(&config, &sign_ins)?;
                let tool_count = outcome.get("toolCount").cloned().unwrap_or(Value::from(0));
                let tools = outcome
                    .get("tools")
                    .cloned()
                    .unwrap_or(Value::Array(Vec::new()));
                let error = state
                    .get("err")
                    .cloned()
                    .unwrap_or(Value::String(String::new()));
                let body = op_value(op_test_refused(&[
                    server,
                    tool_count,
                    tools,
                    error,
                ])?)?;
                return flow_done(state, body);
            }
            if offer == "offered" {
                let mut action = flow_action("s");
                action.insert("c".to_string(), config);
                state.insert(
                    "pc".to_string(),
                    Value::String("test_offered_done".to_string()),
                );
                return Ok(flow_reply(state, action));
            }
            state.insert("oc".to_string(), config);
            state.insert("oa".to_string(), Value::Bool(false));
            state.insert("op".to_string(), Value::Bool(false));
            outcome_start(&mut state)
        }
        "test_offered_done" => {
            let config = state.get("cfg").cloned().ok_or_else(invalid)?;
            let outcome = state.get("oo").cloned().ok_or_else(invalid)?;
            let sign_ins = state_list(&state, "si");
            let server = describe_config(&config, &sign_ins)?;
            let tool_count = outcome.get("toolCount").cloned().unwrap_or(Value::from(0));
            let tools = outcome
                .get("tools")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            let body = op_value(op_test_offered(&[server, tool_count, tools])?)?;
            flow_done(state, body)
        }
        "save_account" => {
            state.insert("f".to_string(), obs.clone());
            let saved = state
                .get("saved")
                .filter(|value| !value.is_null())
                .cloned();
            let args = state.get("args").cloned().unwrap_or(Value::Null);
            let headers = args
                .get("headers")
                .and_then(Value::as_array)
                .map(|items| Value::Array(items.clone()))
                .unwrap_or(Value::Array(Vec::new()));
            let prep = save_prep_values(saved.as_ref(), obs, &headers)?;
            let entries = prep.as_array().ok_or_else(invalid)?;
            if let Some(error) = entries.first().and_then(Value::as_str)
                && !error.is_empty()
            {
                let mut action = flow_action("t");
                action.insert("m".to_string(), Value::String("c".to_string()));
                action.insert("x".to_string(), Value::String(error.to_string()));
                return flow_terminal(state, action);
            }
            let headers_http = entries.get(1).and_then(Value::as_bool) == Some(true);
            let next = state.get("f").cloned().ok_or_else(invalid)?;
            if headers_http {
                let mut action = flow_action("t");
                action.insert("m".to_string(), Value::String("h".to_string()));
                action.insert("n".to_string(), Value::String(field_text(&next, "name")));
                return flow_terminal(state, action);
            }
            let header_values = entries
                .get(2)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let keys_move = entries.get(3).and_then(Value::as_bool) == Some(true);
            state.insert("prep".to_string(), prep.clone());
            if !header_values.is_empty() {
                let mut action = flow_action("k");
                action.insert("v".to_string(), Value::Array(header_values));
                state.insert("pc".to_string(), Value::String("save_keys".to_string()));
                return Ok(flow_reply(state, action));
            }
            if keys_move {
                let saved = state.get("saved").cloned().unwrap_or(Value::Null);
                let mut action = flow_action("t");
                action.insert("m".to_string(), Value::String("k".to_string()));
                action.insert("n".to_string(), Value::String(field_text(&saved, "name")));
                return flow_terminal(state, action);
            }
            approval_for_save(&mut state, &prep)
        }
        "save_keys" => {
            let approved = obs.as_bool().unwrap_or(false);
            let next = state.get("f").cloned().ok_or_else(invalid)?;
            if !approved {
                let mut action = flow_action("t");
                action.insert("m".to_string(), Value::String("p".to_string()));
                action.insert("n".to_string(), Value::String(field_text(&next, "name")));
                return flow_terminal(state, action);
            }
            let prep = state.get("prep").cloned().unwrap_or(Value::Null);
            let entries = prep.as_array().cloned().unwrap_or_default();
            let keys_move = entries.get(3).and_then(Value::as_bool) == Some(true);
            if keys_move {
                let saved = state.get("saved").cloned().unwrap_or(Value::Null);
                let mut action = flow_action("t");
                action.insert("m".to_string(), Value::String("k".to_string()));
                action.insert("n".to_string(), Value::String(field_text(&saved, "name")));
                return flow_terminal(state, action);
            }
            approval_for_save(&mut state, &prep)
        }
        "save_after_approve" => {
            let next = state.get("f").cloned().ok_or_else(invalid)?;
            let enabled = next.get("enabled") == Some(&Value::Bool(true));
            if !enabled {
                start_save(&mut state, "disabled")
            } else {
                state.insert("pc".to_string(), Value::String("save_inspect".to_string()));
                let mut action = flow_action("i");
                action.insert("c".to_string(), next);
                action.insert("t".to_string(), Value::Bool(false));
                Ok(flow_reply(state, action))
            }
        }
        "save_inspect" => {
            state.insert("oo".to_string(), obs.clone());
            let next = state.get("f").cloned().ok_or_else(invalid)?;
            let error = obs.get("error").cloned().unwrap_or(Value::Null);
            let needs = obs.get("needs").cloned().unwrap_or(Value::Null);
            if !error.is_null() && needs.is_null() {
                let mut action = flow_action("t");
                action.insert("m".to_string(), Value::String("n".to_string()));
                action.insert(
                    "x".to_string(),
                    Value::String(error.as_str().unwrap_or("").to_string()),
                );
                action.insert("c".to_string(), next);
                return flow_terminal(state, action);
            }
            start_save(&mut state, "outcome")
        }
        "save_saved" => {
            let next = state.get("f").cloned().ok_or_else(invalid)?;
            let name = field_text(&next, "name");
            let list = state_list(&state, "l");
            let old = state_list(&state, "old");
            let old_ids: Vec<String> = old
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            let added = list.iter().find_map(|config| {
                let id = config.get("id").and_then(Value::as_str).unwrap_or("");
                if !old_ids.iter().any(|known| known == id)
                    && config.get("name").and_then(Value::as_str) == Some(name.as_str())
                {
                    Some(config.clone())
                } else {
                    None
                }
            });
            if let Some(added) = added {
                let mut action = flow_action("d");
                action.insert("c".to_string(), added);
                state.insert("pc".to_string(), Value::String("save_added".to_string()));
                return Ok(flow_reply(state, action));
            }
            save_after_added(&mut state)
        }
        "save_added" => save_after_added(&mut state),
        "out_offer" => {
            let offer = obs.as_str().unwrap_or("none");
            let config = state.get("oc").cloned().ok_or_else(invalid)?;
            if offer == "refused" {
                let server = state.get("osrv").cloned().ok_or_else(invalid)?;
                let error = state
                    .get("err")
                    .cloned()
                    .unwrap_or(Value::String(String::new()));
                let prefix = state.get("op") == Some(&Value::Bool(true));
                let body = op_value(op_sign_in_refused_body(&[
                    server,
                    error,
                    Value::Bool(prefix),
                ])?)?;
                return flow_done(state, body);
            }
            let mut action = flow_action("s");
            action.insert("c".to_string(), config);
            state.insert("pc".to_string(), Value::String("out_failure".to_string()));
            Ok(flow_reply(state, action))
        }
        "out_failure" => {
            let config = state.get("oc").cloned().ok_or_else(invalid)?;
            let mut action = flow_action("f");
            action.insert("c".to_string(), config);
            state.insert("pc".to_string(), Value::String("out_needs_body".to_string()));
            Ok(flow_reply(state, action))
        }
        "out_needs_body" => {
            let server = state.get("osrv").cloned().ok_or_else(invalid)?;
            let failure = if obs.is_null() {
                Value::Null
            } else {
                obs.clone()
            };
            let prefix = state.get("op") == Some(&Value::Bool(true));
            let body = op_value(op_needs_sign_in_body(&[
                server,
                failure,
                Value::Bool(prefix),
            ])?)?;
            flow_done(state, body)
        }
        "out_redact" => {
            let server = state.get("osrv").cloned().ok_or_else(invalid)?;
            let outcome = state.get("oo").cloned().ok_or_else(invalid)?;
            let needs = outcome.get("needs").and_then(Value::as_str);
            let body = if needs == Some("key") {
                op_value(op_needs_key_body(&[server, obs.clone()])?)?
            } else {
                op_value(op_error_outcome_body(&[server, obs.clone()])?)?
            };
            flow_done(state, body)
        }
        "set_after_approve" => {
            let id = state.get("id").cloned().unwrap_or(Value::Null);
            let enabled = state.get("en").cloned().unwrap_or(Value::Bool(false));
            let mut action = flow_action("e");
            action.insert("x".to_string(), id);
            action.insert("z".to_string(), enabled);
            state.insert(
                "pc".to_string(),
                Value::String("set_after_effect".to_string()),
            );
            Ok(flow_reply(state, action))
        }
        "set_after_effect" => {
            let name = state.get("name").cloned().unwrap_or(Value::Null);
            let enabled = state.get("en").cloned().unwrap_or(Value::Bool(false));
            let mut body = Map::new();
            body.insert("name".to_string(), name);
            body.insert("enabled".to_string(), enabled);
            body.insert(
                "appliesFrom".to_string(),
                Value::String("the next turn of each agent".to_string()),
            );
            flow_done(state, Value::Object(body))
        }
        "remove_after_approve" => {
            let id = state.get("id").cloned().unwrap_or(Value::Null);
            let mut action = flow_action("x");
            action.insert("x".to_string(), id);
            state.insert(
                "pc".to_string(),
                Value::String("remove_after_effect".to_string()),
            );
            Ok(flow_reply(state, action))
        }
        "remove_after_effect" => {
            let id = state.get("id").cloned().unwrap_or(Value::Null);
            let mut action = flow_action("r");
            action.insert("x".to_string(), id);
            state.insert("pc".to_string(), Value::String("remove_done".to_string()));
            Ok(flow_reply(state, action))
        }
        "remove_done" => {
            let name = state.get("name").cloned().unwrap_or(Value::Null);
            let mut body = Map::new();
            body.insert("name".to_string(), name);
            body.insert("removed".to_string(), Value::Bool(true));
            body.insert(
                "appliesFrom".to_string(),
                Value::String("the next turn of each agent".to_string()),
            );
            flow_done(state, Value::Object(body))
        }
        "app_inspect" => {
            state.insert("oo".to_string(), obs.clone());
            let config = state.get("cfg").cloned().ok_or_else(invalid)?;
            let server = state.get("srv").cloned().ok_or_else(invalid)?;
            let sign_ins = state_list(&state, "si");
            let error = obs.get("error").cloned().unwrap_or(Value::Null);
            let needs = obs.get("needs").cloned().unwrap_or(Value::Null);
            if error.is_null() && !needs_sign_in(&sign_ins, &config) {
                let tool_count = obs.get("toolCount").cloned().unwrap_or(Value::from(0));
                let tools = obs
                    .get("tools")
                    .cloned()
                    .unwrap_or(Value::Array(Vec::new()));
                let body = op_value(op_app_ready(&[server, tool_count, tools])?)?;
                return flow_done(state, body);
            }
            let setup = state_list(&state, "setup");
            if !error.is_null() && needs.is_null() && !setup.is_empty() {
                let mut action = flow_action("j");
                action.insert(
                    "x".to_string(),
                    Value::String(error.as_str().unwrap_or("").to_string()),
                );
                state.insert(
                    "pc".to_string(),
                    Value::String("app_redact".to_string()),
                );
                return Ok(flow_reply(state, action));
            }
            state.insert("oc".to_string(), config);
            state.insert("oa".to_string(), Value::Bool(false));
            state.insert("op".to_string(), Value::Bool(false));
            outcome_start(&mut state)
        }
        "app_redact" => {
            let server = state.get("srv").cloned().ok_or_else(invalid)?;
            let setup = state.get("setup").cloned().unwrap_or(Value::Array(Vec::new()));
            let body = op_value(op_app_not_running(&[server, obs.clone(), setup])?)?;
            flow_done(state, body)
        }
        "search_inspect" => {
            state.insert("oo".to_string(), obs.clone());
            let config = state.get("cfg").cloned().ok_or_else(invalid)?;
            let sign_ins = state_list(&state, "si");
            let error = obs.get("error").cloned().unwrap_or(Value::Null);
            let needs = obs.get("needs").and_then(Value::as_str);
            let keep = needs == Some("sign_in")
                || (error.is_null() && needs_sign_in(&sign_ins, &config));
            if !keep {
                return flow_null(state);
            }
            if needs == Some("sign_in") {
                let mut action = flow_action("o");
                action.insert("c".to_string(), config);
                state.insert(
                    "pc".to_string(),
                    Value::String("search_offer".to_string()),
                );
                return Ok(flow_reply(state, action));
            }
            let mut action = flow_action("s");
            action.insert("c".to_string(), config);
            state.insert(
                "pc".to_string(),
                Value::String("search_failure".to_string()),
            );
            Ok(flow_reply(state, action))
        }
        "search_offer" => {
            let offer = obs.as_str().unwrap_or("none");
            let config = state.get("cfg").cloned().ok_or_else(invalid)?;
            if offer == "refused" {
                let sign_ins = state_list(&state, "si");
                let server = describe_config(&config, &sign_ins)?;
                let error = state
                    .get("err")
                    .cloned()
                    .unwrap_or(Value::String(String::new()));
                let body = op_value(op_sign_in_refused_body(&[
                    server,
                    error,
                    Value::Bool(true),
                ])?)?;
                return flow_done(state, body);
            }
            let mut action = flow_action("s");
            action.insert("c".to_string(), config);
            state.insert(
                "pc".to_string(),
                Value::String("search_failure".to_string()),
            );
            Ok(flow_reply(state, action))
        }
        "search_failure" => {
            let config = state.get("cfg").cloned().ok_or_else(invalid)?;
            let mut action = flow_action("f");
            action.insert("c".to_string(), config);
            state.insert(
                "pc".to_string(),
                Value::String("search_body".to_string()),
            );
            Ok(flow_reply(state, action))
        }
        "search_body" => {
            let config = state.get("cfg").cloned().ok_or_else(invalid)?;
            let server = state.get("srv").cloned().ok_or_else(invalid)?;
            let failure = if obs.is_null() {
                Value::Null
            } else {
                obs.clone()
            };
            let body = op_value(op_needs_sign_in_body(&[
                server,
                failure,
                Value::Bool(true),
            ])?)?;
            let _ = config;
            flow_done(state, body)
        }
        _ => Err(invalid()),
    }
}

fn save_after_added(state: &mut Map<String, Value>) -> Result<Value, String> {
    let marker = state
        .get("aft")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let next = state.get("f").cloned().ok_or_else(invalid)?;
    if marker == "disabled" {
        let list = state_list(state, "l");
        let g = find_config_by_name(&list, &field_text(&next, "name")).unwrap_or(next);
        let sign_ins = state_list(state, "si");
        let server = describe_config(&g, &sign_ins)?;
        let body = op_value(op_save_disabled_body(&[server])?)?;
        flow_done(state.clone(), body)
    } else {
        state.insert(
            "pc".to_string(),
            Value::String("outcome_ready".to_string()),
        );
        state.insert("oc".to_string(), next);
        state.insert("oa".to_string(), Value::Bool(true));
        state.insert("op".to_string(), Value::Bool(false));
        outcome_start(state)
    }
}

fn op_flow(args: &[Value]) -> Result<Value, String> {
    let state_value = arg(args, 0)?;
    let mode = text_ref(arg(args, 1)?)?;
    let data = arg(args, 2)?;
    let obs = arg(args, 3)?;
    if state_value.is_null() {
        return value_result(flow_start(mode, data)?);
    }
    let state = state_value.as_object().cloned().ok_or_else(invalid)?;
    let action = flow_step(state, obs)?;
    value_result(action)
}


fn gw_reply(state: Map<String, Value>, mut action: Map<String, Value>) -> Value {
    action.insert("s".to_string(), Value::Object(state));
    Value::Object(action)
}

fn gw_done(mut state: Map<String, Value>, fields: Vec<(&str, Value)>) -> Value {
    state.insert("pc".to_string(), Value::String("done".to_string()));
    let mut action = flow_action("z");
    for (key, value) in fields {
        action.insert(key.to_string(), value);
    }
    gw_reply(state, action)
}

fn gw_error(state: Map<String, Value>, text: &str) -> Value {
    let mut action = flow_action("ef");
    action.insert("x".to_string(), Value::String(text.to_string()));
    let mut state = state;
    state.insert("pc".to_string(), Value::String("done".to_string()));
    gw_reply(state, action)
}

fn gw_error_se(state: Map<String, Value>, text: &str) -> Value {
    let mut action = flow_action("es");
    action.insert("x".to_string(), Value::String(text.to_string()));
    let mut state = state;
    state.insert("pc".to_string(), Value::String("done".to_string()));
    gw_reply(state, action)
}


fn gw_base_state(instance: &Value, mode: &str) -> Map<String, Value> {
    let mut state = Map::new();
    state.insert("S".to_string(), instance.clone());
    state.insert("m".to_string(), Value::String(mode.to_string()));
    state
}

fn gw_list(record: &Map<String, Value>) -> Vec<Value> {
    record
        .get("l")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn gw_find_by_id(list: &[Value], id: &str) -> Value {
    list.iter()
        .find(|config| config.get("id").and_then(Value::as_str) == Some(id))
        .cloned()
        .unwrap_or(Value::Null)
}

fn gw_call_action(state: &Map<String, Value>, github: bool) -> Result<Value, String> {
    let mut action = flow_action("call");
    action.insert(
        "c".to_string(),
        state.get("c").cloned().unwrap_or(Value::Null),
    );
    action.insert(
        "x".to_string(),
        state.get("x").cloned().unwrap_or(Value::Null),
    );
    action.insert(
        "w".to_string(),
        state.get("w").cloned().unwrap_or(Value::Null),
    );
    action.insert("q".to_string(), Value::Bool(github));
    let state = state.clone();
    Ok(gw_reply(state, action))
}

fn gw_start_call(record: &Map<String, Value>, instance: &Value) -> Result<Value, String> {
    let config = record.get("c").cloned().ok_or_else(invalid)?;
    let name = record.get("x").cloned().unwrap_or(Value::Null);
    let args = record.get("w").cloned().unwrap_or(Value::Null);
    let has_oauth = record.get("h").and_then(Value::as_bool).unwrap_or(false);
    let github = config.get("id").and_then(Value::as_str) == Some("openbot-github");
    let mut state = gw_base_state(instance, "c");
    state.insert("c".to_string(), config);
    state.insert("x".to_string(), name);
    state.insert("w".to_string(), args);
    state.insert("h".to_string(), Value::Bool(has_oauth));
    if github {
        state.insert(
            "pc".to_string(),
            Value::String("call_after_gh".to_string()),
        );
        let action = flow_action("gh");
        Ok(gw_reply(state, action))
    } else {
        state.insert("pc".to_string(), Value::String("call_after".to_string()));
        gw_call_action(&state, false)
    }
}

fn gw_start_save(record: &Map<String, Value>, instance: &Value) -> Result<Value, String> {
    let config = record.get("c").cloned().ok_or_else(invalid)?;
    let config_record = config.as_object().ok_or_else(invalid)?;
    let mut projection = Map::new();
    for key in ["id", "transport", "url"] {
        if let Some(value) = config_record.get(key) {
            projection.insert(key.to_string(), value.clone());
        }
    }
    let rows = record
        .get("l")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let uuid = record.get("u").cloned().unwrap_or(Value::Null);
    let plan = op_value(op_save_plan(&[
        Value::Object(projection),
        rows,
        uuid,
    ])?)?;
    let url = plan.get("url").cloned().unwrap_or(Value::String(String::new()));
    let timing = plan
        .get("timing")
        .cloned()
        .unwrap_or(Value::String("now".to_string()));
    let previous_name = plan.get("previousName").cloned().unwrap_or(Value::Null);
    let mut saved_config = config.clone();
    if let Some(map) = saved_config.as_object_mut() {
        map.insert("url".to_string(), url);
    }
    let config_name = config.get("name").cloned().unwrap_or(Value::Null);
    let mut state = gw_base_state(instance, "v");
    state.insert("c".to_string(), saved_config.clone());
    state.insert("tm".to_string(), timing);
    state.insert("nm".to_string(), Value::Array(vec![config_name, previous_name]));
    state.insert("pc".to_string(), Value::String("save_done".to_string()));
    let mut action = flow_action("sv");
    action.insert("c".to_string(), saved_config);
    Ok(gw_reply(state, action))
}

fn gw_start_remove(record: &Map<String, Value>, instance: &Value) -> Result<Value, String> {
    let id = record
        .get("i")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let list = gw_list(record);
    let found = gw_find_by_id(&list, &id);
    let found_name = found.get("name").cloned().unwrap_or(Value::Null);
    let mut state = gw_base_state(instance, "d");
    state.insert("i".to_string(), Value::String(id.clone()));
    state.insert("h".to_string(), record.get("h").cloned().unwrap_or(Value::Bool(false)));
    state.insert("f".to_string(), found);
    state.insert("nm".to_string(), Value::Array(vec![found_name]));
    state.insert("pc".to_string(), Value::String("remove_done".to_string()));
    let mut action = flow_action("rm");
    action.insert("x".to_string(), Value::String(id));
    Ok(gw_reply(state, action))
}

fn gw_start_set(record: &Map<String, Value>, instance: &Value) -> Result<Value, String> {
    let id = record
        .get("i")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let enabled = record.get("z").and_then(Value::as_bool).unwrap_or(false);
    let list = gw_list(record);
    let found = gw_find_by_id(&list, &id);
    let found_name = found.get("name").cloned().unwrap_or(Value::Null);
    let mut state = gw_base_state(instance, "e");
    state.insert("i".to_string(), Value::String(id.clone()));
    state.insert("z".to_string(), Value::Bool(enabled));
    state.insert("nm".to_string(), Value::Array(vec![found_name]));
    state.insert("pc".to_string(), Value::String("set_done".to_string()));
    let mut action = flow_action("se");
    action.insert("x".to_string(), Value::String(id));
    action.insert("z".to_string(), Value::Bool(enabled));
    Ok(gw_reply(state, action))
}

fn gw_start_sign_out(record: &Map<String, Value>, instance: &Value) -> Result<Value, String> {
    let id = record
        .get("i")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let list = gw_list(record);
    let has_oauth = record.get("h").and_then(Value::as_bool).unwrap_or(false);
    let found = list
        .iter()
        .find(|config| {
            config.get("id").and_then(Value::as_str) == Some(id.as_str())
                && config.get("transport").and_then(Value::as_str) == Some("http")
        })
        .cloned();
    let mut state = gw_base_state(instance, "o");
    if let Some(config) = found.as_ref()
        && has_oauth
    {
        let url = config.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        if let Some(instance) = state.get("S").cloned() {
            let _ = op_clear_failure_url(&[instance, Value::String(url.clone())]);
        }
        state.insert("pc".to_string(), Value::String("signout_hook".to_string()));
        let mut action = flow_action("so");
        action.insert("x".to_string(), Value::String(url));
        return Ok(gw_reply(state, action));
    }
    state.insert("pc".to_string(), Value::String("signout_done".to_string()));
    let action = flow_action("si");
    Ok(gw_reply(state, action))
}

fn gw_start_save_app(record: &Map<String, Value>, instance: &Value) -> Result<Value, String> {
    let input = record.get("x").cloned().ok_or_else(invalid)?;
    let input_record = input.as_object().ok_or_else(invalid)?;
    let id = input_record
        .get("mcpServerId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let list = gw_list(record);
    let has_oauth = record.get("h").and_then(Value::as_bool).unwrap_or(false);
    let found = list
        .iter()
        .find(|config| {
            config.get("id").and_then(Value::as_str) == Some(id.as_str())
                && config.get("transport").and_then(Value::as_str) == Some("http")
        })
        .cloned();
    let mut state = gw_base_state(instance, "a");
    state.insert("i".to_string(), Value::String(id));
    let Some(config) = found else {
        return Ok(gw_error_se(state, MCP_SIGN_IN_APP_NO_SERVER));
    };
    if !has_oauth {
        return Ok(gw_error_se(state, MCP_SIGN_IN_APP_UNAVAILABLE));
    }
    let client_id = input_record
        .get("clientId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if js_trim(&client_id).is_empty() {
        return Ok(gw_error_se(state, MCP_SIGN_IN_APP_CLIENT_ID));
    }
    state.insert("c".to_string(), config.clone());
    state.insert("ci".to_string(), Value::String(client_id));
    state.insert(
        "cs".to_string(),
        input_record.get("clientSecret").cloned().unwrap_or(Value::Null),
    );
    state.insert(
        "sc".to_string(),
        input_record
            .get("scope")
            .cloned()
            .unwrap_or(Value::String(String::new())),
    );
    state.insert("pc".to_string(), Value::String("app_before_h".to_string()));
    let mut action = flow_action("h");
    action.insert("c".to_string(), config);
    Ok(gw_reply(state, action))
}

fn gw_start_remove_app(record: &Map<String, Value>, instance: &Value) -> Result<Value, String> {
    let input = record.get("x").cloned().ok_or_else(invalid)?;
    let input_record = input.as_object().ok_or_else(invalid)?;
    let id = input_record
        .get("mcpServerId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let list = gw_list(record);
    let has_oauth = record.get("h").and_then(Value::as_bool).unwrap_or(false);
    let found = list
        .iter()
        .find(|config| {
            config.get("id").and_then(Value::as_str) == Some(id.as_str())
                && config.get("transport").and_then(Value::as_str) == Some("http")
        })
        .cloned();
    let mut state = gw_base_state(instance, "r");
    state.insert("i".to_string(), Value::String(id));
    let Some(config) = found else {
        return Ok(gw_error_se(state, MCP_SIGN_IN_APP_NO_SERVER));
    };
    if !has_oauth {
        return Ok(gw_error_se(state, MCP_SIGN_IN_APP_UNAVAILABLE));
    }
    let url = config.get("url").and_then(Value::as_str).unwrap_or("").to_string();
    state.insert("pc".to_string(), Value::String("rem_after".to_string()));
    let mut action = flow_action("ra");
    action.insert("x".to_string(), Value::String(url));
    Ok(gw_reply(state, action))
}

fn gw_start(mode: &str, data: &Value, instance: &Value) -> Result<Value, String> {
    let record = data.as_object().ok_or_else(invalid)?;
    match mode {
        "c" => return gw_start_call(record, instance),
        "v" => return gw_start_save(record, instance),
        "d" => return gw_start_remove(record, instance),
        "e" => return gw_start_set(record, instance),
        "o" => return gw_start_sign_out(record, instance),
        "a" => return gw_start_save_app(record, instance),
        "r" => return gw_start_remove_app(record, instance),
        _ => {}
    }
    let raw_config = record.get("c").ok_or_else(invalid)?;
    let check_headers = mode != "i";
    let normalized = normalize_config(raw_config)?;
    let normalized_map = record_of(&normalized)?;
    if let Some(error) = config_error(normalized_map, check_headers) {
        let mut state = Map::new();
        return Ok(gw_error(state, &error));
    }
    let mut state = Map::new();
    state.insert("S".to_string(), instance.clone());
    state.insert("m".to_string(), Value::String(mode.to_string()));
    state.insert("c".to_string(), normalized);
    state.insert(
        "h".to_string(),
        Value::Bool(record.get("h").and_then(Value::as_bool).unwrap_or(false)),
    );
    state.insert(
        "p".to_string(),
        record.get("p").cloned().unwrap_or(Value::Null),
    );
    state.insert(
        "w".to_string(),
        Value::Bool(record.get("w").and_then(Value::as_bool).unwrap_or(false)),
    );
    state.insert(
        "d".to_string(),
        Value::Bool(record.get("d").and_then(Value::as_bool).unwrap_or(false)),
    );
    state.insert(
        "u".to_string(),
        Value::String(
            raw_config
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ),
    );
    if mode == "i" {
        let authority = if state.get("h") == Some(&Value::Bool(true)) {
            "a"
        } else {
            "n"
        };
        state.insert(
            "pc".to_string(),
            Value::String("inspect_done".to_string()),
        );
        let mut action = flow_action("insp");
        action.insert("c".to_string(), state.get("c").cloned().unwrap_or(Value::Null));
        action.insert("m".to_string(), Value::String(authority.to_string()));
        action.insert("p".to_string(), Value::String("here".to_string()));
        return Ok(gw_reply(state, action));
    }
    let interactive = mode == "l"
        || record.get("i").and_then(Value::as_bool).unwrap_or(false);
    let has_oauth = state.get("h") == Some(&Value::Bool(true));
    let open = state.get("w") == Some(&Value::Bool(true));
    state.insert("i".to_string(), Value::Bool(interactive));
    if interactive {
        let authority = if has_oauth && open {
            "o"
        } else if has_oauth {
            "f"
        } else {
            "n"
        };
        state.insert(
            "pc".to_string(),
            Value::String("test_interactive".to_string()),
        );
        let mut action = flow_action("insp");
        action.insert("c".to_string(), state.get("c").cloned().unwrap_or(Value::Null));
        action.insert("m".to_string(), Value::String(authority.to_string()));
        action.insert(
            "p".to_string(),
            state.get("p").cloned().unwrap_or(Value::Null),
        );
        return Ok(gw_reply(state, action));
    }
    let stored = record.get("s").and_then(Value::as_bool).unwrap_or(false);
    let authority = if stored && has_oauth { "a" } else { "n" };
    state.insert(
        "am".to_string(),
        Value::String(authority.to_string()),
    );
    state.insert(
        "pc".to_string(),
        Value::String("test_probe".to_string()),
    );
    let mut action = flow_action("insp");
    action.insert("c".to_string(), state.get("c").cloned().unwrap_or(Value::Null));
    action.insert("m".to_string(), Value::String(authority.to_string()));
    action.insert(
        "p".to_string(),
        state.get("p").cloned().unwrap_or(Value::Null),
    );
    Ok(gw_reply(state, action))
}

fn gw_after_p(state: Map<String, Value>, outcome: &Value) -> Result<Value, String> {
    let mut state = state;
    state.insert("o".to_string(), outcome.clone());
    state.insert("pc".to_string(), Value::String("test_after_probe".to_string()));
    let mut action = flow_action("probe");
    action.insert("c".to_string(), state.get("c").cloned().unwrap_or(Value::Null));
    action.insert("o".to_string(), outcome.clone());
    Ok(gw_reply(state, action))
}

fn gw_step(mut state: Map<String, Value>, obs: &Value) -> Result<Value, String> {
    let pc = state
        .get("pc")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match pc.as_str() {
        "inspect_done" => {
            state.insert("o".to_string(), obs.clone());
            let tested = data_flag(&state, "d");
            if tested {
                state.insert("o".to_string(), obs.clone());
                let mut action = flow_action("probe");
                action.insert("c".to_string(), state.get("c").cloned().unwrap_or(Value::Null));
                action.insert("o".to_string(), obs.clone());
                state.insert("pc".to_string(), Value::String("inspect_probe_done".to_string()));
                Ok(gw_reply(state, action))
            } else {
                Ok(gw_done(
                    state,
                    vec![("o", obs.clone())],
                ))
            }
        }
        "inspect_probe_done" => {
            let outcome = state.get("o").cloned().unwrap_or(Value::Null);
            Ok(gw_done(state, vec![("o", outcome)]))
        }
        "test_interactive" => {
            let tool_count = obs.get("toolCount").cloned().unwrap_or(Value::from(0));
            let error = obs.get("error").cloned().unwrap_or(Value::Null);
            state.insert("n".to_string(), tool_count.clone());
            state.insert("e".to_string(), error.clone());
            let sign_in_mode = state.get("m").and_then(Value::as_str) == Some("l");
            if sign_in_mode {
                let url = state
                    .get("u")
                    .cloned()
                    .unwrap_or(Value::String(String::new()));
                state.insert(
                    "pc".to_string(),
                    Value::String("signin_after_result".to_string()),
                );
                let mut action = flow_action("signres");
                action.insert("x".to_string(), url);
                action.insert("e".to_string(), error);
                Ok(gw_reply(state, action))
            } else {
                Ok(gw_done(
                    state,
                    vec![("n", tool_count), ("e", error)],
                ))
            }
        }
        "signin_after_result" => {
            let tool_count = state.get("n").cloned().unwrap_or(Value::from(0));
            let error = state.get("e").cloned().unwrap_or(Value::Null);
            Ok(gw_done(state, vec![("n", tool_count), ("e", error)]))
        }
        "test_probe" => {
            state.insert("o".to_string(), obs.clone());
            let config = state.get("c").cloned().ok_or_else(invalid)?;
            let authority = state.get("am").and_then(Value::as_str).unwrap_or("n");
            let needs_sign_in = obs.get("needs").and_then(Value::as_str) == Some("sign_in");
            let transport_http = config.get("transport").and_then(Value::as_str) == Some("http");
            let has_oauth = state.get("h") == Some(&Value::Bool(true));
            if needs_sign_in && authority == "a" && has_oauth && transport_http {
                let url = config.get("url").and_then(Value::as_str).unwrap_or("").to_string();
                state.insert("pc".to_string(), Value::String("p_tok".to_string()));
                let mut action = flow_action("tok");
                action.insert("x".to_string(), Value::String(url));
                Ok(gw_reply(state, action))
            } else {
                gw_after_p(state, obs)
            }
        }
        "p_tok" => {
            if obs.is_null() {
                let outcome = state.get("o").cloned().unwrap_or(Value::Null);
                gw_after_p(state, &outcome)
            } else {
                let config = state.get("c").cloned().ok_or_else(invalid)?;
                let url = config.get("url").and_then(Value::as_str).unwrap_or("").to_string();
                state.insert("pc".to_string(), Value::String("p_ref".to_string()));
                let mut action = flow_action("ref");
                action.insert("x".to_string(), Value::String(url));
                action.insert("y".to_string(), obs.clone());
                Ok(gw_reply(state, action))
            }
        }
        "p_ref" => {
            if obs.is_null() {
                let outcome = state.get("o").cloned().unwrap_or(Value::Null);
                gw_after_p(state, &outcome)
            } else {
                state.insert("r".to_string(), obs.clone());
                let config = state.get("c").cloned().ok_or_else(invalid)?;
                let authority = state.get("am").cloned().unwrap_or(Value::String("n".to_string()));
                let place = state.get("p").cloned().unwrap_or(Value::Null);
                state.insert("pc".to_string(), Value::String("p_second".to_string()));
                let mut action = flow_action("insp");
                action.insert("c".to_string(), config);
                action.insert("m".to_string(), authority);
                action.insert("p".to_string(), place);
                Ok(gw_reply(state, action))
            }
        }
        "p_second" => {
            state.insert("o".to_string(), obs.clone());
            if obs.get("needs").and_then(Value::as_str) != Some("sign_in") {
                gw_after_p(state, obs)
            } else {
                let config = state.get("c").cloned().ok_or_else(invalid)?;
                let url = config.get("url").and_then(Value::as_str).unwrap_or("").to_string();
                let refreshed = state.get("r").cloned().unwrap_or(Value::String(String::new()));
                state.insert("pc".to_string(), Value::String("p_end".to_string()));
                let mut action = flow_action("endref");
                action.insert("x".to_string(), Value::String(url));
                action.insert("y".to_string(), refreshed);
                Ok(gw_reply(state, action))
            }
        }
        "p_end" => {
            let outcome = state.get("o").cloned().unwrap_or(Value::Null);
            if obs.as_bool() == Some(true) {
                state.insert("pc".to_string(), Value::String("p_after_hook".to_string()));
                let mut action = flow_action("hook");
                action.insert("t".to_string(), Value::String("now".to_string()));
                Ok(gw_reply(state, action))
            } else {
                gw_after_p_outcome(state, &outcome)
            }
        }
        "p_after_hook" => {
            let outcome = state.get("o").cloned().unwrap_or(Value::Null);
            gw_after_p_outcome(state, &outcome)
        }
        "test_after_probe" => {
            let outcome = state.get("o").cloned().unwrap_or(Value::Null);
            let error = outcome.get("error").cloned().unwrap_or(Value::Null);
            let needs = outcome.get("needs").and_then(Value::as_str);
            let config = state.get("c").cloned().ok_or_else(invalid)?;
            if error.is_null() || needs == Some("sign_in") {
                state.insert("pc".to_string(), Value::String("test_offer".to_string()));
                let mut action = flow_action("offer");
                action.insert("c".to_string(), config);
                Ok(gw_reply(state, action))
            } else {
                state.insert("ref".to_string(), Value::Bool(false));
                state.insert("pc".to_string(), Value::String("test_u".to_string()));
                let mut action = flow_action("u");
                action.insert("c".to_string(), config);
                Ok(gw_reply(state, action))
            }
        }
        "test_offer" => {
            let refused = obs.as_str() == Some("refused");
            state.insert("ref".to_string(), Value::Bool(refused));
            let config = state.get("c").cloned().ok_or_else(invalid)?;
            state.insert("pc".to_string(), Value::String("test_u".to_string()));
            let mut action = flow_action("u");
            action.insert("c".to_string(), config);
            Ok(gw_reply(state, action))
        }
        "test_u" => {
            let outcome = state.get("o").cloned().unwrap_or(Value::Null);
            let error = outcome.get("error").cloned().unwrap_or(Value::Null);
            let refused = state.get("ref").and_then(Value::as_bool).unwrap_or(false);
            let proxied = obs.as_bool().unwrap_or(false);
            let place = state.get("p").cloned().unwrap_or(Value::Null);
            let result = op_value(op_test_error(&[
                error,
                Value::Bool(refused),
                Value::Bool(proxied),
                place,
            ])?)?;
            let tool_count = outcome.get("toolCount").cloned().unwrap_or(Value::from(0));
            Ok(gw_done(
                state,
                vec![("n", tool_count), ("e", result)],
            ))
        }
        "call_after_gh" => {
            state.insert("gh".to_string(), obs.clone());
            gw_call_action(&state, true)
        }
        "call_after" => {
            let result = obs.get("v").cloned().unwrap_or(Value::Null);
            let token = obs.get("t").cloned().unwrap_or(Value::Null);
            let refused = result
                .as_object()
                .and_then(|record| record.get("refusedScope").cloned());
            let has_oauth = state.get("h") == Some(&Value::Bool(true));
            if let Some(scope) = refused
                && has_oauth
                && let Some(token) = token.as_str()
            {
                let config = state.get("c").cloned().ok_or_else(invalid)?;
                let url = config.get("url").and_then(Value::as_str).unwrap_or("").to_string();
                state.insert("pc".to_string(), Value::String("call_scope_done".to_string()));
                let mut action = flow_action("sc");
                action.insert("x".to_string(), Value::String(url));
                action.insert("y".to_string(), Value::String(token.to_string()));
                action.insert("sc".to_string(), scope);
                return Ok(gw_reply(state, action));
            }
            Ok(gw_done(state, vec![("r", result)]))
        }
        "call_scope_done" => {
            let mut error = Map::new();
            error.insert(
                "error".to_string(),
                Value::String(MCP_OAUTH_SCOPE_NEEDED.to_string()),
            );
            Ok(gw_done(state, vec![("r", Value::Object(error))]))
        }
        "save_done" => {
            let saved = obs.get("s").cloned().unwrap_or(Value::Null);
            let list = obs.get("l").cloned().unwrap_or(Value::Array(Vec::new()));
            let instance = state.get("S").cloned().unwrap_or(Value::Null);
            if let Some(id) = saved.get("id").cloned() {
                let _ = op_bump_reconnect(&[instance.clone(), id]);
            }
            let names = state.get("nm").cloned().unwrap_or(Value::Array(Vec::new()));
            let _ = op_changed(&[instance, names]);
            state.insert("l".to_string(), list);
            let timing = state.get("tm").cloned().unwrap_or(Value::String("now".to_string()));
            state.insert("pc".to_string(), Value::String("hook_list_done".to_string()));
            let mut action = flow_action("hook");
            action.insert("t".to_string(), timing);
            Ok(gw_reply(state, action))
        }
        "hook_list_done" => {
            let list = obs.get("l").cloned().unwrap_or(Value::Array(Vec::new()));
            Ok(gw_done(state, vec![("v", list)]))
        }
        "remove_done" => {
            let instance = state.get("S").cloned().unwrap_or(Value::Null);
            let id = state.get("i").cloned().unwrap_or(Value::Null);
            let _ = op_remove_server(&[instance.clone(), id]);
            let names = state.get("nm").cloned().unwrap_or(Value::Array(Vec::new()));
            let _ = op_changed(&[instance, names]);
            state.insert("pc".to_string(), Value::String("remove_hook_done".to_string()));
            let mut action = flow_action("hook");
            action.insert("t".to_string(), Value::String("now".to_string()));
            Ok(gw_reply(state, action))
        }
        "remove_hook_done" => {
            let list = obs.get("l").cloned().unwrap_or(Value::Array(Vec::new()));
            state.insert("l".to_string(), list.clone());
            let instance = state.get("S").cloned().unwrap_or(Value::Null);
            let f = state.get("f").cloned().unwrap_or(Value::Null);
            let has_oauth = state.get("h") == Some(&Value::Bool(true));
            let forget = op_value(op_remove_outcome(&[instance, f.clone(), list.clone()])?)?
                .as_bool()
                .unwrap_or(false);
            if forget && has_oauth && f.is_object() {
                let url = f.get("url").cloned().unwrap_or(Value::String(String::new()));
                state.insert("pc".to_string(), Value::String("remove_forget_done".to_string()));
                let mut action = flow_action("fg");
                action.insert("x".to_string(), url);
                return Ok(gw_reply(state, action));
            }
            Ok(gw_done(state, vec![("v", list)]))
        }
        "remove_forget_done" => {
            let list = state.get("l").cloned().unwrap_or(Value::Array(Vec::new()));
            Ok(gw_done(state, vec![("v", list)]))
        }
        "set_done" => {
            let instance = state.get("S").cloned().unwrap_or(Value::Null);
            let id = state.get("i").cloned().unwrap_or(Value::Null);
            let enabled = state.get("z") == Some(&Value::Bool(true));
            if enabled {
                let _ = op_bump_reconnect(&[instance.clone(), id]);
            }
            let names = state.get("nm").cloned().unwrap_or(Value::Array(Vec::new()));
            let _ = op_changed(&[instance, names]);
            state.insert("pc".to_string(), Value::String("hook_list_done".to_string()));
            let mut action = flow_action("hook");
            action.insert(
                "t".to_string(),
                Value::String(
                    if enabled {
                        "after-background-work"
                    } else {
                        "now"
                    }
                    .to_string(),
                ),
            );
            Ok(gw_reply(state, action))
        }
        "signout_hook" => {
            state.insert("pc".to_string(), Value::String("signout_si".to_string()));
            let mut action = flow_action("hook");
            action.insert("t".to_string(), Value::String("now".to_string()));
            Ok(gw_reply(state, action))
        }
        "signout_si" => {
            state.insert("pc".to_string(), Value::String("signout_done".to_string()));
            let action = flow_action("si");
            Ok(gw_reply(state, action))
        }
        "signout_done" => Ok(gw_done(state, vec![("si", obs.clone())])),
        "app_before_h" => {
            state.insert("bh".to_string(), obs.clone());
            let url = state
                .get("c")
                .and_then(|config| config.get("url"))
                .cloned()
                .unwrap_or(Value::String(String::new()));
            let mut sa = Map::new();
            sa.insert(
                "clientId".to_string(),
                state.get("ci").cloned().unwrap_or(Value::String(String::new())),
            );
            sa.insert(
                "clientSecret".to_string(),
                state.get("cs").cloned().unwrap_or(Value::Null),
            );
            sa.insert(
                "scope".to_string(),
                state.get("sc").cloned().unwrap_or(Value::String(String::new())),
            );
            state.insert("pc".to_string(), Value::String("app_after_save".to_string()));
            let mut action = flow_action("sa");
            action.insert("x".to_string(), url);
            action.insert("sa".to_string(), Value::Object(sa));
            Ok(gw_reply(state, action))
        }
        "app_after_save" => {
            state.insert("sv".to_string(), obs.clone());
            let config = state.get("c").cloned().ok_or_else(invalid)?;
            state.insert("pc".to_string(), Value::String("app_after_h".to_string()));
            let mut action = flow_action("h");
            action.insert("c".to_string(), config);
            Ok(gw_reply(state, action))
        }
        "app_after_h" => {
            let before = state.get("bh").and_then(Value::as_bool).unwrap_or(false);
            let after = obs.as_bool().unwrap_or(false);
            let saved = state.get("sv").and_then(Value::as_bool).unwrap_or(false);
            if saved || after != before {
                state.insert("pc".to_string(), Value::String("app_final_hook".to_string()));
                let mut action = flow_action("hook");
                action.insert("t".to_string(), Value::String("now".to_string()));
                Ok(gw_reply(state, action))
            } else {
                let id = state.get("i").cloned().unwrap_or(Value::Null);
                state.insert("pc".to_string(), Value::String("app_final".to_string()));
                let mut action = flow_action("ia");
                action.insert("x".to_string(), id);
                Ok(gw_reply(state, action))
            }
        }
        "app_final_hook" => {
            let id = state.get("i").cloned().unwrap_or(Value::Null);
            state.insert("pc".to_string(), Value::String("app_final".to_string()));
            let mut action = flow_action("ia");
            action.insert("x".to_string(), id);
            Ok(gw_reply(state, action))
        }
        "app_final" => Ok(gw_done(state, vec![("ap", obs.clone())])),
        "rem_after" => {
            if obs.as_bool() == Some(true) {
                state.insert("pc".to_string(), Value::String("rem_final_hook".to_string()));
                let mut action = flow_action("hook");
                action.insert("t".to_string(), Value::String("now".to_string()));
                Ok(gw_reply(state, action))
            } else {
                let id = state.get("i").cloned().unwrap_or(Value::Null);
                state.insert("pc".to_string(), Value::String("rem_final".to_string()));
                let mut action = flow_action("ia");
                action.insert("x".to_string(), id);
                Ok(gw_reply(state, action))
            }
        }
        "rem_final_hook" => {
            let id = state.get("i").cloned().unwrap_or(Value::Null);
            state.insert("pc".to_string(), Value::String("rem_final".to_string()));
            let mut action = flow_action("ia");
            action.insert("x".to_string(), id);
            Ok(gw_reply(state, action))
        }
        "rem_final" => Ok(gw_done(state, vec![("ap", obs.clone())])),
        _ => Err(invalid()),
    }
}

fn gw_after_p_outcome(state: Map<String, Value>, outcome: &Value) -> Result<Value, String> {
    let mut state = state;
    state.insert("o".to_string(), outcome.clone());
    state.insert("pc".to_string(), Value::String("test_after_probe".to_string()));
    let mut action = flow_action("probe");
    action.insert("c".to_string(), state.get("c").cloned().unwrap_or(Value::Null));
    action.insert("o".to_string(), outcome.clone());
    Ok(gw_reply(state, action))
}

fn data_flag(state: &Map<String, Value>, key: &str) -> bool {
    state.get(key) == Some(&Value::Bool(true))
}

fn op_gw_flow(args: &[Value]) -> Result<Value, String> {
    let state_value = arg(args, 0)?;
    let mode = text_ref(arg(args, 1)?)?;
    let data = arg(args, 2)?;
    let obs = arg(args, 3)?;
    let instance = args.get(4).cloned().unwrap_or(Value::Null);
    if state_value.is_null() {
        return value_result(gw_start(mode, data, &instance)?);
    }
    let state = state_value.as_object().cloned().ok_or_else(invalid)?;
    let action = gw_step(state, obs)?;
    value_result(action)
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .and_then(|name| name.strip_prefix("mcpFlow."))
        .ok_or_else(invalid)?;
    let args = args_of(&request)?;
    match op {
        "createState" => op_create_state(),
        "dropState" => op_drop_state(args),
        "changed" => op_changed(args),
        "removeServer" => op_remove_server(args),
        "bumpReconnect" => op_bump_reconnect(args),
        "reconnects" => op_reconnects(args),
        "recordFailedStart" => op_record_failed_start(args),
        "probeTransition" => op_probe_transition(args),
        "removeOutcome" => op_remove_outcome(args),
        "signInResult" => op_sign_in_result(args),
        "signInFailureForUrl" => op_sign_in_failure_for_url(args),
        "clearFailureUrl" => op_clear_failure_url(args),
        "claimDrops" => op_claim_drops(args),
        "prepareConfig" => op_prepare_config(args),
        "testError" => op_test_error(args),
        "message" => op_message(args),
        "proxyCandidate" => op_proxy_candidate(args),
        "withoutAccountFragment" => op_without_account_fragment(args),
        "accountFragment" => op_account_fragment(args),
        "accountUrl" => op_account_url(args),
        "accountKey" => op_account_key(args),
        "proxyFingerprint" => op_proxy_fingerprint(args),
        "signInStates" => op_sign_in_states(args),
        "serviceSignInsView" => op_service_sign_ins_view(args),
        "signInAppState" => op_sign_in_app_state(args),
        "builtIn" => op_built_in(args),
        "savePlan" => op_save_plan(args),
        "accountConfigApply" => op_account_config_apply(args),
        "toolCallFallback" => op_tool_call_fallback(args),
        "fallbackRuns" => op_fallback_runs(args),
        "agentFallback" => op_agent_fallback(args),
        "findAgentMcpTool" => op_find_agent_mcp_tool(args),
        "isServerTool" => op_is_server_tool(args),
        "toolCallResponse" => op_tool_call_response(args),
        "describeServer" => op_describe_server(args),
        "serverMoves" => op_server_moves(args),
        "serverTarget" => op_server_target(args),
        "mergeServer" => op_merge_server(args),
        "savePrep" => op_save_prep(args),
        "appDisabled" => op_app_disabled(args),
        "appReady" => op_app_ready(args),
        "appNotRunning" => op_app_not_running(args),
        "testRefused" => op_test_refused(args),
        "testOffered" => op_test_offered(args),
        "outcomeReady" => op_outcome_ready(args),
        "needsSignInBody" => op_needs_sign_in_body(args),
        "signInRefusedBody" => op_sign_in_refused_body(args),
        "needsKeyBody" => op_needs_key_body(args),
        "errorOutcomeBody" => op_error_outcome_body(args),
        "saveDisabledBody" => op_save_disabled_body(args),
        "mask" => op_mask(args),
        "maskMany" => op_mask_many(args),
        "longestSpaced" => op_longest_spaced(args),
        "isInherited" => op_is_inherited(args),
        "secretValues" => op_secret_values(args),
        "listServers" => op_list_servers(args),
        "searchStart" => op_search_start(args),
        "flow" => op_flow(args),
        "probeCheck" => op_probe_check(args),
        "gwFlow" => op_gw_flow(args),
        _ => Err(invalid()),
    }
}
