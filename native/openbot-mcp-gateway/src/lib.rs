use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

const MCP_APP_NEEDED: &str = "The sign-in server cannot register OpenBot as an app. Your account is not the cause. To connect, open this server in Marketplace, Apps, click Test connection, then add a sign-in app.";
const MCP_SIGN_IN_ON_HOST: &str = "This server asks for a sign-in. Sign in to it in OpenBot on the host computer.";
const MCP_SIGN_IN_REQUIRED: &str = "This server asks you to sign in. Choose Sign in to continue in your browser.";
const MCP_OAUTH_SCOPE_NEEDED: &str = "The MCP server needs more access for this request than the sign-in gives. The sign-in is kept for the other tools. The user must sign in to the server again in OpenBot and allow the access that it asks for.";
const MCP_OAUTH_PROXY_UNAVAILABLE: &str = "OpenBot could not start its local sign-in connection for this server. Restart OpenBot, then try again.";
const MCP_SIGN_IN_APP_CLIENT_ID: &str = "Enter the client ID of the sign-in app.";
const MCP_SIGN_IN_APP_NO_SERVER: &str = "Save this MCP server as a URL server before you add a sign-in app.";
const MCP_SIGN_IN_APP_UNAVAILABLE: &str = "This computer cannot keep a sign-in app.";

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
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

fn record_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn req_text(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn req_bool(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match record.get(key) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(str::to_string)
}

fn mg_op_drop_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let code = match text_of("reason").as_str() {
        "failed_in_provider" => "detail",
        "unsupported_schema" => "unsupported",
        "command_not_found" if record.get("isProgramPath") == Some(&Value::Bool(true)) => "missing",
        _ => "generic",
    };
    value_result(Value::String(code.to_string()))
}

fn mg_op_sign_ins(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let configs = record.get("configs").and_then(Value::as_array).cloned().unwrap_or_default();
    let needs: Vec<bool> = record
        .get("needsFlags")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item == &Value::Bool(true)).collect())
        .unwrap_or_default();
    let signed: Vec<bool> = record
        .get("signedInFlags")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item == &Value::Bool(true)).collect())
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        if config.get("transport").and_then(Value::as_str) != Some("http") {
            continue;
        }
        let needs_sign_in = needs.get(index).copied().unwrap_or(false);
        let mut entry = Map::new();
        entry.insert(
            "mcpServerId".to_string(),
            Value::String(config.get("id").and_then(Value::as_str).unwrap_or("").to_string()),
        );
        entry.insert(
            "signedIn".to_string(),
            Value::Bool(!needs_sign_in && signed.get(index).copied().unwrap_or(false)),
        );
        entry.insert("needsSignIn".to_string(), Value::Bool(needs_sign_in));
        out.push(Value::Object(entry));
    }
    value_result(Value::Array(out))
}

fn mg_op_service_sign_ins(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |entry: &Value, key: &str| entry.get(key) == Some(&Value::Bool(true));
    let rows: Vec<Value> = record
        .get("rows")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|row| flag(row, "proxied") && flag(row, "signedIn") && flag(row, "hostnameOk"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let mut ordered: Vec<Value> = Vec::new();
    for wants_fragment in [false, true] {
        for row in &rows {
            let has_fragment = row.get("fragment").is_some_and(Value::is_string);
            if has_fragment != wants_fragment {
                continue;
            }
            let mut entry = Map::new();
            entry.insert(
                "id".to_string(),
                Value::String(row.get("id").and_then(Value::as_str).unwrap_or("").to_string()),
            );
            entry.insert(
                "name".to_string(),
                if has_fragment {
                    Value::String(row.get("name").and_then(Value::as_str).unwrap_or("").to_string())
                } else {
                    Value::Null
                },
            );
            entry.insert(
                "url".to_string(),
                Value::String(row.get("strippedUrl").and_then(Value::as_str).unwrap_or("").to_string()),
            );
            ordered.push(Value::Object(entry));
        }
    }
    value_result(Value::Array(ordered))
}

fn mg_op_account_config(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let rewrite = flag("isHttp") && flag("accountPresent") && !flag("savedMatches") && flag("otherMatches");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(rewrite));
    Ok(Value::Object(result))
}

fn mg_op_claim_drop(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let claimed = if text_of("reason") == "command_not_found" {
        record.get("reportedMissing").and_then(Value::as_str) != Some(text_of("detail").as_str())
    } else {
        record.get("reportedHas") != Some(&Value::Bool(true))
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(claimed));
    Ok(Value::Object(result))
}

fn mg_op_sign_in_app(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("redirectUrl".to_string(), record.get("redirectUrl").cloned().unwrap_or(Value::Null));
    out.insert("app".to_string(), record.get("app").cloned().unwrap_or(Value::Null));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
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
    fn bump(&mut self, id: &str) {
        self.sequence += 1;
        self.reconnects.insert(id.to_string(), self.sequence);
    }
}

fn registry() -> &'static Mutex<HashMap<u64, GatewayState>> {
    static REGISTRY: OnceLock<Mutex<HashMap<u64, GatewayState>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_registry() -> Result<std::sync::MutexGuard<'static, HashMap<u64, GatewayState>>, String> {
    registry().lock().map_err(|_| "internal".to_string())
}

fn with_state<F>(request: &Value, run: F) -> Result<Value, String>
where
    F: FnOnce(&mut GatewayState) -> Result<Value, String>,
{
    let record = record_of(request)?;
    let instance = record.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut all = lock_registry()?;
    let state = all.get_mut(&instance).ok_or_else(invalid)?;
    run(state)
}

fn op_create_state() -> Result<Value, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let instance = NEXT.fetch_add(1, Ordering::Relaxed);
    lock_registry()?.insert(instance, GatewayState {
        drop_dedup: HashSet::new(),
        missing: HashMap::new(),
        probe_tools: HashMap::new(),
        failed_start: HashSet::new(),
        reconnects: HashMap::new(),
        sequence: 0,
        sign_in_failures: HashMap::new(),
    });
    Ok(serde_json::json!({ "instance": instance }))
}

fn op_drop_state(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let instance = record.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    lock_registry()?.remove(&instance);
    Ok(serde_json::json!({}))
}

fn op_changed(request: &Value) -> Result<Value, String> {
    with_state(request, |state| {
        state.drop_dedup.clear();
        if let Some(names) = request.get("names").and_then(Value::as_array) {
            for name in names {
                if let Some(text) = name.as_str() {
                    state.missing.remove(text);
                }
            }
        }
        Ok(serde_json::json!({}))
    })
}

fn op_remove_server(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let id = req_text(record, "id")?;
    with_state(request, |state| {
        state.failed_start.remove(&id);
        state.reconnects.remove(&id);
        Ok(serde_json::json!({}))
    })
}

fn op_bump_reconnect(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let id = req_text(record, "id")?;
    with_state(request, |state| {
        state.bump(&id);
        Ok(serde_json::json!({}))
    })
}

fn op_reconnects(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let id = req_text(record, "id")?;
    with_state(request, |state| {
        let count = state.reconnects.get(&id).copied().unwrap_or(0);
        Ok(serde_json::json!({ "count": count }))
    })
}

fn op_record_failed_start(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let id = req_text(record, "id")?;
    with_state(request, |state| {
        state.failed_start.insert(id);
        Ok(serde_json::json!({}))
    })
}

fn op_claim_drop(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let provider = req_text(record, "provider")?;
    let name = req_text(record, "name")?;
    let reason = req_text(record, "reason")?;
    let detail = req_text(record, "detail")?;
    with_state(request, |state| {
        let claimed = if reason == "command_not_found" {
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
        Ok(serde_json::json!({ "claimed": claimed }))
    })
}

fn op_probe_transition(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let id = req_text(record, "id")?;
    let route_failed = req_bool(record, "routeFailed")?;
    let route_present = req_bool(record, "routePresent")?;
    let tool_count = record.get("toolCount").and_then(Value::as_i64).ok_or_else(invalid)?;
    let tools = record.get("tools").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut names: Vec<String> = Vec::with_capacity(tools.len());
    for tool in tools {
        names.push(tool.as_str().ok_or_else(invalid)?.to_string());
    }
    names.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    let mut parts: Vec<String> = Vec::with_capacity(names.len() + 1);
    parts.push(tool_count.to_string());
    parts.extend(names);
    let tool_key = parts.join("\u{0}");
    let fingerprint = opt_text(record, "fingerprint");
    let enabled_fingerprint = opt_text(record, "enabledFingerprint");
    with_state(request, |state| {
        let Some(fp) = fingerprint.as_deref() else {
            return Ok(serde_json::json!({ "refresh": false, "reportFailed": false }));
        };
        if enabled_fingerprint.as_deref() != Some(fp) {
            return Ok(serde_json::json!({ "refresh": false, "reportFailed": false }));
        }
        let failed = (route_present && route_failed) || state.failed_start.contains(&id);
        if state.probe_tools.get(fp).map(String::as_str) == Some(tool_key.as_str()) && !failed {
            return Ok(serde_json::json!({ "refresh": false, "reportFailed": false }));
        }
        state.bump(&id);
        let report_failed = failed && route_present;
        if failed {
            state.failed_start.remove(&id);
        }
        state.probe_tools.insert(fp.to_string(), tool_key);
        Ok(serde_json::json!({ "refresh": true, "reportFailed": report_failed }))
    })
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

fn op_sign_in_outcome(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let key = opt_text(record, "key");
    let error = opt_text(record, "error");
    let enabled_ids: Vec<String> = record
        .get("enabledIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    with_state(request, |state| {
        let refresh = apply_sign_in_outcome(state, key, error, &enabled_ids);
        Ok(serde_json::json!({ "refresh": refresh }))
    })
}

fn op_delete_sign_in_failure(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let key = req_text(record, "key")?;
    with_state(request, |state| {
        state.sign_in_failures.remove(&key);
        Ok(serde_json::json!({}))
    })
}

fn op_sign_in_failure(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let key = req_text(record, "key")?;
    with_state(request, |state| {
        let error = state.sign_in_failures.get(&key).cloned();
        Ok(serde_json::json!({ "error": error }))
    })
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
                Value::String(pair.get("value").and_then(Value::as_str).unwrap_or("").to_string()),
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
        let working_directory = js_trim(source.get("workingDirectory").and_then(Value::as_str).unwrap_or(""));
        out.insert("command".to_string(), Value::String(command.to_string()));
        out.insert("args".to_string(), Value::Array(args));
        out.insert("env".to_string(), normalize_pairs(source.get("env")));
        out.insert("envPassthrough".to_string(), Value::Array(passthrough));
        out.insert("workingDirectory".to_string(), Value::String(working_directory.to_string()));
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
    let hostport = authority.rsplit_once('@').map(|(_, host)| host).unwrap_or(authority);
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
    let (host, port) = match hostport.split_once(':') {
        Some((host, port)) => {
            if !port.bytes().all(|byte| byte.is_ascii_digit()) {
                return false;
            }
            (host, port)
        }
        None => (hostport, ""),
    };
    let _ = port;
    if host.is_empty() {
        return false;
    }
    !host.chars().any(|ch| ch.is_whitespace() || ch.is_control())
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

fn op_prepare_config(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let config = record.get("config").ok_or_else(invalid)?;
    let check_headers = record.get("checkHeaders") == Some(&Value::Bool(true));
    let normalized = normalize_config(config)?;
    let error = {
        let map = record_of(&normalized)?;
        config_error(map, check_headers)
    };
    Ok(serde_json::json!({ "config": normalized, "error": error }))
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

fn op_format_drop_text(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let reason = req_text(record, "reason")?;
    let detail = req_text(record, "detail")?;
    let provider = req_text(record, "provider")?;
    let name = req_text(record, "name")?;
    let text = drop_text(&reason, &detail, &provider, &name);
    Ok(serde_json::json!({ "text": text }))
}

fn op_test_error(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let error = opt_text(record, "error");
    let offer_refused = record.get("offerRefused") == Some(&Value::Bool(true));
    let proxied_needs = record.get("proxiedNeedsSignIn") == Some(&Value::Bool(true));
    let place = opt_text(record, "place");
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
    Ok(serde_json::json!({ "error": result }))
}

fn op_message(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let key = req_text(record, "key")?;
    let provider = opt_text(record, "provider").unwrap_or_default();
    let name = opt_text(record, "name").unwrap_or_default();
    let text = match key.as_str() {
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
    Ok(serde_json::json!({ "text": text }))
}

fn op_proxy_candidate(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let config = record.get("config").and_then(Value::as_object).ok_or_else(invalid)?;
    let id = config.get("id").and_then(Value::as_str).unwrap_or("");
    let transport = config.get("transport").and_then(Value::as_str).unwrap_or("");
    if transport != "http" || id == "openbot-github" {
        return Ok(serde_json::json!({ "candidate": false }));
    }
    if let Some(Value::Array(headers)) = config.get("headers") {
        for header in headers {
            let key = header.get("key").and_then(Value::as_str).unwrap_or("");
            if js_trim(key).to_lowercase() == "authorization" {
                return Ok(serde_json::json!({ "candidate": false }));
            }
        }
    }
    Ok(serde_json::json!({ "candidate": true }))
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

fn op_account_fragment(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let url = req_text(record, "url")?;
    Ok(serde_json::json!({ "fragment": account_fragment(&url) }))
}

fn op_without_account_fragment(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let url = req_text(record, "url")?;
    Ok(serde_json::json!({ "url": without_account_fragment(&url) }))
}

fn op_account_url(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let url = req_text(record, "url")?;
    let id = req_text(record, "id")?;
    if !(1..=64).contains(&id.len())
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(invalid());
    }
    let base = match url.find('#') {
        Some(index) => &url[..index],
        None => url.as_str(),
    };
    Ok(serde_json::json!({ "url": format!("{base}#account-{id}") }))
}

fn url_hostname(url: &str) -> Option<String> {
    let trimmed = js_trim(url);
    let (_, rest) = trimmed.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    let hostport = authority.rsplit_once('@').map(|(_, host)| host).unwrap_or(authority);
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

fn op_proxy_fingerprint(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let identity = match record.get("identity") {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    };
    let mut ids: Vec<Value> = Vec::new();
    if let Some(Value::Array(items)) = record.get("ids") {
        for item in items {
            let text = item.as_str().ok_or_else(invalid)?;
            ids.push(Value::String(text.to_string()));
        }
    }
    let value = Value::Array(vec![
        identity.map(Value::String).unwrap_or(Value::Null),
        Value::Array(ids),
    ]);
    let fingerprint = serde_json::to_string(&value).map_err(|_| "internal".to_string())?;
    Ok(serde_json::json!({ "fingerprint": fingerprint }))
}

fn op_sign_in_states(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let rows = record.get("rows").and_then(Value::as_array).ok_or_else(invalid)?;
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
        states.push(serde_json::json!({
            "mcpServerId": id,
            "signedIn": signed,
            "needsSignIn": needs,
        }));
    }
    Ok(serde_json::json!({ "states": states }))
}

fn op_service_sign_ins_view(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let hostname = req_text(record, "hostname")?;
    let rows = record.get("rows").and_then(Value::as_array).ok_or_else(invalid)?;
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
        let entry = serde_json::json!({
            "id": id,
            "name": if has_fragment { Some(name) } else { None },
            "url": stripped,
            "sourceUrl": url,
        });
        if has_fragment {
            fragmented.push(entry);
        } else {
            plain.push(entry);
        }
    }
    plain.extend(fragmented);
    Ok(serde_json::json!({ "rows": plain }))
}

fn op_sign_in_app_state(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let redirect = record.get("redirectUrl").cloned().unwrap_or(Value::Null);
    let app = record.get("app").cloned().unwrap_or(Value::Null);
    Ok(serde_json::json!({ "redirectUrl": redirect, "app": app }))
}

fn op_built_in(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let names = record.get("names").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut servers: Vec<Value> = Vec::new();
    if let Some(computer_use) = record.get("computerUse").filter(|value| !value.is_null()) {
        servers.push(computer_use.clone());
    }
    if let Some(github) = record.get("github").filter(|value| !value.is_null()) {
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
    Ok(serde_json::json!({ "servers": servers }))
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
    let special = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp" | "file");
    let mut username = String::new();
    let mut password: Option<String> = None;
    let mut host = String::new();
    let mut port: Option<String> = None;
    let mut tail = rest.to_string();
    if let Some(after_slashes) = rest.strip_prefix("//") {
        let authority_end = after_slashes.find(['/', '?', '#']).unwrap_or(after_slashes.len());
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

fn op_account_key(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let url = req_text(record, "url")?;
    Ok(serde_json::json!({ "key": mcp_oauth_account_key(&url) }))
}

fn op_account_config_apply(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let config = record.get("config").ok_or_else(invalid)?;
    let config_map = record_of(config)?;
    match config_map.get("transport").and_then(Value::as_str) {
        Some("stdio") => return Ok(config.clone()),
        Some("http") => {}
        _ => return Err(invalid()),
    }
    let url = config_map.get("url").and_then(Value::as_str).unwrap_or("");
    let Some(key) = mcp_oauth_account_key(url) else {
        return Err(invalid());
    };
    let rows = record.get("rows").and_then(Value::as_array).ok_or_else(invalid)?;
    let id = config_map.get("id").and_then(Value::as_str).unwrap_or("");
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
        return Ok(config.clone());
    }
    let new_id = req_text(record, "newId")?;
    let mut out = config_map.clone();
    out.insert("url".to_string(), Value::String(configured_account_url(url, &new_id)?));
    Ok(Value::Object(out))
}

fn op_save_plan(request: &Value) -> Result<Value, String> {
    let config = op_account_config_apply(request)?;
    let id = config.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
    let rows = request.get("rows").and_then(Value::as_array).ok_or_else(invalid)?;
    let previous = rows.iter().find(|row| row.get("id").and_then(Value::as_str) == Some(id));
    Ok(serde_json::json!({
        "url": config.get("url"),
        "previousName": previous.and_then(|row| row.get("name")),
        "timing": if previous.is_some() { "now" } else { "after-background-work" }
    }))
}

fn op_remove_outcome(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let removed = record.get("removed").filter(|value| !value.is_null());
    let key = removed.and_then(|config| {
        let map = config.as_object()?;
        if map.get("transport").and_then(Value::as_str) != Some("http") {
            return None;
        }
        mcp_oauth_account_key(map.get("url").and_then(Value::as_str).unwrap_or(""))
    });
    let rows = record.get("rows").and_then(Value::as_array).ok_or_else(invalid)?;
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
    with_state(request, |state| {
        if forget
            && let Some(account) = &key
        {
            state.sign_in_failures.remove(account);
        }
        Ok(serde_json::json!({ "forget": forget }))
    })
}

fn op_sign_in_result(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let url = req_text(record, "url")?;
    let key = mcp_oauth_account_key(&url);
    let error = opt_text(record, "error");
    let rows = record.get("enabledRows").and_then(Value::as_array).ok_or_else(invalid)?;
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
    with_state(request, |state| {
        let refresh = apply_sign_in_outcome(state, key, error, &enabled_ids);
        Ok(serde_json::json!({ "refresh": refresh }))
    })
}

fn op_sign_in_failure_for_url(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let url = req_text(record, "url")?;
    let key = mcp_oauth_account_key(&url);
    with_state(request, |state| {
        let error = key.and_then(|account| state.sign_in_failures.get(&account).cloned());
        Ok(serde_json::json!({ "error": error }))
    })
}

fn op_clear_failure_url(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let url = req_text(record, "url")?;
    let key = mcp_oauth_account_key(&url);
    with_state(request, |state| {
        if let Some(account) = key {
            state.sign_in_failures.remove(&account);
        }
        Ok(serde_json::json!({}))
    })
}

fn op_claim_drops(request: &Value) -> Result<Value, String> {
    let record = record_of(request)?;
    let provider = req_text(record, "provider")?;
    let label = req_text(record, "providerLabel")?;
    let drops = record.get("drops").and_then(Value::as_array).ok_or_else(invalid)?;
    with_state(request, |state| {
        let mut claimed: Vec<Value> = Vec::new();
        for drop in drops {
            let item = record_of(drop)?;
            let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let reason = item.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
            let detail = item.get("detail").and_then(Value::as_str).unwrap_or("").to_string();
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
                None
            } else {
                Some(drop_text(&reason, &detail, &label, &name))
            };
            claimed.push(serde_json::json!({
                "name": name,
                "reason": reason,
                "detail": detail,
                "signIn": sign_in,
                "text": text,
            }));
        }
        Ok(serde_json::json!({ "claimed": claimed }))
    })
}

fn positional(op: &str, args: &[Value]) -> Result<Value, String> {
    let names: &[&str] = match op {
        "createState" => &[],
        "dropState" => &["instance"],
        "changed" => &["instance", "names"],
        "removeServer" => &["instance", "id"],
        "bumpReconnect" => &["instance", "id"],
        "reconnects" => &["instance", "id"],
        "recordFailedStart" => &["instance", "id"],
        "claimDrop" => &["instance", "provider", "name", "reason", "detail"],
        "probeTransition" => &[
            "instance",
            "id",
            "fingerprint",
            "enabledFingerprint",
            "toolCount",
            "tools",
            "routeFailed",
            "routePresent",
        ],
        "signInOutcome" => &["instance", "key", "error", "enabledIds"],
        "deleteSignInFailure" => &["instance", "key"],
        "signInFailure" => &["instance", "key"],
        "prepareConfig" => &["config", "checkHeaders"],
        "formatDropText" => &["reason", "detail", "provider", "name"],
        "testError" => &["error", "offerRefused", "proxiedNeedsSignIn", "place"],
        "message" => &["key", "provider", "name"],
        "proxyCandidate" => &["config"],
        "accountFragment" => &["url"],
        "withoutAccountFragment" => &["url"],
        "accountUrl" => &["url", "id"],
        "accountConfig" => &["isHttp", "accountPresent", "savedMatches", "otherMatches"],
        "proxyFingerprint" => &["identity", "ids"],
        "signInStates" => &["rows"],
        "serviceSignInsView" => &["hostname", "rows"],
        "signInAppState" => &["redirectUrl", "app"],
        "builtIn" => &["names", "computerUse", "github"],
        "accountKey" => &["url"],
        "accountConfigApply" | "savePlan" => &["config", "rows", "newId"],
        "removeOutcome" => &["instance", "removed", "rows"],
        "signInResult" => &["instance", "url", "error", "enabledRows"],
        "signInFailureForUrl" => &["instance", "url"],
        "clearFailureUrl" => &["instance", "url"],
        "claimDrops" => &["instance", "provider", "providerLabel", "drops"],
        _ => return Err(invalid()),
    };
    if args.len() > names.len() {
        return Err(invalid());
    }
    let mut out = Map::new();
    out.insert("op".to_string(), Value::String(op.to_string()));
    for (name, value) in names.iter().zip(args) {
        out.insert((*name).to_string(), value.clone());
    }
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    let request = if let Some(args) = request.get("args").and_then(Value::as_array) {
        positional(&op, args)?
    } else {
        request
    };
    match op.as_str() {
        "accountConfig" => mg_op_account_config(&request),
        "claimDropReport" => mg_op_claim_drop(&request),
        "signInApp" => mg_op_sign_in_app(&request),
        "dropText" => mg_op_drop_text(&request),
        "signIns" => mg_op_sign_ins(&request),
        "serviceSignIns" => mg_op_service_sign_ins(&request),
        "createState" => op_create_state(),
        "dropState" => op_drop_state(&request),
        "changed" => op_changed(&request),
        "removeServer" => op_remove_server(&request),
        "bumpReconnect" => op_bump_reconnect(&request),
        "reconnects" => op_reconnects(&request),
        "recordFailedStart" => op_record_failed_start(&request),
        "claimDrop" => op_claim_drop(&request),
        "probeTransition" => op_probe_transition(&request),
        "signInOutcome" => op_sign_in_outcome(&request),
        "deleteSignInFailure" => op_delete_sign_in_failure(&request),
        "signInFailure" => op_sign_in_failure(&request),
        "prepareConfig" => op_prepare_config(&request),
        "formatDropText" => op_format_drop_text(&request),
        "testError" => op_test_error(&request),
        "message" => op_message(&request),
        "proxyCandidate" => op_proxy_candidate(&request),
        "accountFragment" => op_account_fragment(&request),
        "withoutAccountFragment" => op_without_account_fragment(&request),
        "accountUrl" => op_account_url(&request),
        "proxyFingerprint" => op_proxy_fingerprint(&request),
        "signInStates" => op_sign_in_states(&request),
        "serviceSignInsView" => op_service_sign_ins_view(&request),
        "signInAppState" => op_sign_in_app_state(&request),
        "builtIn" => op_built_in(&request),
        "accountKey" => op_account_key(&request),
        "accountConfigApply" => op_account_config_apply(&request),
        "savePlan" => op_save_plan(&request),
        "removeOutcome" => op_remove_outcome(&request),
        "signInResult" => op_sign_in_result(&request),
        "signInFailureForUrl" => op_sign_in_failure_for_url(&request),
        "clearFailureUrl" => op_clear_failure_url(&request),
        "claimDrops" => op_claim_drops(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_gateway_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_gateway_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
