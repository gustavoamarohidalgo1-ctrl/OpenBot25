use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

fn js_slice_tail_utf16(text: &str, count: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= count {
        return text.to_string();
    }
    String::from_utf16_lossy(&units[units.len() - count..])
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
}

fn plugin_path(record: &Value) -> Option<String> {
    let object = record.as_object()?;
    let install_path = object.get("installPath").and_then(Value::as_str)?;
    match object.get("scope") {
        None => Some(install_path.to_string()),
        Some(Value::String(scope)) if scope == "user" => Some(install_path.to_string()),
        _ => None,
    }
}

fn op_home_enabled_plugins(input: &Map<String, Value>) -> Result<Value, String> {
    let settings = input.get("settings").and_then(Value::as_object);
    let mut enabled = Vec::new();
    if let Some(plugins) = settings
        .and_then(|record| record.get("enabledPlugins"))
        .and_then(Value::as_object)
    {
        for (id, on) in plugins {
            if on == &Value::Bool(true) {
                enabled.push(Value::String(id.clone()));
            }
        }
    }
    value_result(Value::Array(enabled))
}

fn op_home_setup_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let settings = input.get("settings").and_then(Value::as_object);
    let enabled: Vec<String> = input
        .get("enabled")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let installed = input.get("installed").and_then(Value::as_object);
    let records = installed
        .and_then(|record| record.get("plugins"))
        .and_then(Value::as_object);
    let mut paths = Vec::new();
    for id in enabled {
        let record = records.and_then(|value| value.get(&id));
        let path = match record {
            Some(Value::Array(items)) => items.iter().find_map(plugin_path),
            Some(value) => plugin_path(value),
            None => None,
        };
        if let Some(path) = path {
            paths.push(Value::String(path));
        }
    }
    let hooks = settings
        .filter(|record| record.get("disableAllHooks") != Some(&Value::Bool(true)))
        .and_then(|record| record.get("hooks"))
        .and_then(Value::as_object)
        .filter(|hooks| !hooks.is_empty())
        .map(|hooks| Value::Object(hooks.clone()))
        .unwrap_or(Value::Null);
    value_result(json!({ "paths": paths, "hooks": hooks }))
}

fn op_terminal_refusal(input: &Map<String, Value>) -> Result<Value, String> {
    let namespace = input.get("namespace").and_then(Value::as_str).unwrap_or("");
    let name = input.get("name").and_then(Value::as_str).unwrap_or("");
    if namespace != "openbot" {
        return value_result(Value::Bool(false));
    }
    let no_update = "routine_no_update";
    let terminal = name == no_update || name == "channel_result" || name == "channel_reply";
    if !terminal {
        return value_result(Value::Bool(false));
    }
    let first_text = input
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str);
    let Some(first_text) = first_text else {
        return value_result(Value::Bool(false));
    };
    let Ok(Value::Object(record)) = serde_json::from_str::<Value>(first_text) else {
        return value_result(Value::Bool(false));
    };
    let is_no_update = name == no_update;
    let result = if is_no_update {
        record.get("status").and_then(Value::as_str) != Some("quiet")
    } else {
        record.get("accepted").and_then(Value::as_bool) == Some(false)
    };
    value_result(Value::Bool(result))
}

fn op_client_labels(input: &Map<String, Value>) -> Result<Value, String> {
    let mut merged = input
        .get("environment")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let labels = [
        ("CLAUDE_AGENT_SDK_CLIENT_APP", "openbot/0.1.0"),
        ("CLAUDE_CODE_ARTIFACT", "0"),
        ("CLAUDE_CODE_ENTRYPOINT", "openbot"),
        ("CLAUDE_CODE_SILENT_TURN_REMINDER", "0"),
        ("CLAUDE_CODE_TODO_REMINDER_MODE", "off"),
    ];
    for (key, value) in labels {
        merged.insert(key.to_string(), Value::String(value.to_string()));
    }
    let has_api_key = input
        .get("environment")
        .and_then(Value::as_object)
        .and_then(|environment| environment.get("ANTHROPIC_API_KEY"))
        .is_some_and(json_truthy);
    if has_api_key {
        merged.insert(
            "CLAUDE_CODE_ENTRYPOINT".to_string(),
            Value::String("sdk-ts".to_string()),
        );
    }
    value_result(Value::Object(merged))
}

fn op_mcp_startup_environment(input: &Map<String, Value>) -> Result<Value, String> {
    let timeout = input
        .get("timeout")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mut out = Map::new();
    if timeout.is_empty() {
        out.insert(
            "MCP_TIMEOUT".to_string(),
            Value::String("60000".to_string()),
        );
    }
    value_result(Value::Object(out))
}

fn op_short_prompt_cache(input: &Map<String, Value>) -> Result<Value, String> {
    let any_present = input
        .get("present")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_bool() == Some(true)));
    let mut out = Map::new();
    if !any_present {
        out.insert(
            "CLAUDE_CODE_PROMPT_CACHE_TTL".to_string(),
            Value::String("5m".to_string()),
        );
        out.insert(
            "CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL".to_string(),
            Value::String("5m".to_string()),
        );
    }
    value_result(Value::Object(out))
}

fn op_fast_mode_warning(input: &Map<String, Value>) -> Result<Value, String> {
    let reason = input.get("reason").and_then(Value::as_str).unwrap_or("");
    let code = match reason {
        "extra_usage_disabled" => "needsCredits",
        "free" => "notOnPlan",
        "not_first_party" => "notFirstParty",
        "model_not_allowed" => "modelNotAllowed",
        "disabled_by_env" | "preference" => "turnedOff",
        "pending" | "sdk_opt_in_required" => "",
        _ => "unavailable",
    };
    let key = match code {
        "needsCredits" => Some("status.provider.claudeFastModeNeedsUsageCredits"),
        "notOnPlan" => Some("status.provider.claudeFastModeNotOnPlan"),
        "notFirstParty" => Some("status.provider.claudeFastModeNotFirstParty"),
        "modelNotAllowed" => Some("status.provider.claudeFastModeModelNotAllowed"),
        "turnedOff" => Some("status.provider.claudeFastModeTurnedOff"),
        "" => None,
        _ => Some("status.provider.claudeFastModeUnavailable"),
    };
    value_result(key.map_or(Value::Null, |value| Value::String(value.to_string())))
}

fn op_turn_error_message(input: &Map<String, Value>) -> Result<Value, String> {
    let code = input.get("code").and_then(Value::as_str).unwrap_or("");
    let text = input.get("text").and_then(Value::as_str).unwrap_or("");
    let mapping = match code {
        "externalKey" => Some(("error.provider.claudeExternalApiKeyRefused", None)),
        "apiKeyNoCredit" => Some(("error.provider.claudeApiKeyNoCredit", None)),
        "accountNoCredit" => Some(("error.provider.claudeAccountNoCredit", None)),
        "blocked" => Some(("error.provider.claudeServiceBlocked", None)),
        "signInExpired" => Some(("error.provider.signInExpired", Some("claude"))),
        "noSandbox" => Some(("error.agent.claudeNoSandbox", None)),
        "raw" => return value_result(json!({ "raw": text })),
        _ => None,
    };
    match mapping {
        Some((key, provider)) => value_result(json!({ "key": key, "provider": provider })),
        None => value_result(Value::Null),
    }
}

fn op_stderr_tail(input: &Map<String, Value>) -> Result<Value, String> {
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Claude Code process (?:exited with code|terminated by signal) [^.]*$")
            .expect("valid regex")
    });
    let message = input.get("message").and_then(Value::as_str).unwrap_or("");
    if !PATTERN.is_match(message) {
        return value_result(Value::Null);
    }
    let text = input.get("text").and_then(Value::as_str).unwrap_or("");
    let tail = js_slice_tail_utf16(text, 2_048);
    let trimmed = js_trim(&tail);
    if trimmed.is_empty() {
        value_result(Value::Null)
    } else {
        value_result(Value::String(trimmed.to_string()))
    }
}

fn op_npm_wrapper_target(input: &Map<String, Value>) -> Result<Value, String> {
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)"(%dp0%\\([^"%]+\.(?:exe|js)))"\s+%\*"#).expect("valid regex")
    });
    let text = input.get("text").and_then(Value::as_str).unwrap_or("");
    let target = PATTERN
        .captures(text)
        .and_then(|captures| captures.get(1))
        .map(|matched| Value::String(matched.as_str().to_string()))
        .unwrap_or(Value::Null);
    value_result(target)
}

fn op_clear_needs_auth_marks(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(marks) = input.get("marks").and_then(Value::as_object) else {
        return value_result(json!({ "write": false, "kept": null }));
    };
    let names: Vec<&str> = input
        .get("names")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let is_mark = |name: &str| {
        marks
            .get(name)
            .and_then(Value::as_object)
            .and_then(|mark| mark.get("timestamp"))
            .is_some_and(Value::is_number)
    };
    if !names.iter().any(|name| is_mark(name)) {
        return value_result(json!({ "write": false, "kept": null }));
    }
    let mut kept = Map::new();
    for (name, mark) in marks {
        if !(names.contains(&name.as_str()) && is_mark(name)) {
            kept.insert(name.clone(), mark.clone());
        }
    }
    value_result(json!({ "write": true, "kept": kept }))
}

fn op_thread_from_fragments(input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = input.get("threadId").and_then(Value::as_str).unwrap_or("");
    let fragments = input
        .get("fragments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut turns: Vec<Value> = Vec::new();
    let mut current_id: Option<String> = None;
    for fragment in fragments {
        let turn_id = fragment
            .get("turnId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let items = fragment
            .get("items")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        if current_id.as_deref() == Some(turn_id.as_str()) {
            if let Some(Value::Object(turn)) = turns.first_mut() {
                let mut combined = match turn.get("items") {
                    Some(Value::Array(existing)) => existing.clone(),
                    _ => Vec::new(),
                };
                if let Value::Array(new_items) = &items {
                    combined.extend(new_items.iter().cloned());
                }
                turn.insert("items".to_string(), Value::Array(combined));
            }
            continue;
        }
        let mut turn = Map::new();
        turn.insert("id".to_string(), Value::String(turn_id.clone()));
        let status = fragment
            .get("status")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or_else(|| Value::String("completed".to_string()));
        turn.insert("status".to_string(), status);
        if let Some(started_at) = fragment.get("startedAt") {
            turn.insert("startedAt".to_string(), started_at.clone());
        }
        turn.insert("items".to_string(), items);
        turns.insert(0, Value::Object(turn));
        current_id = Some(turn_id);
    }
    value_result(json!({ "thread": { "id": thread_id, "turns": turns } }))
}

fn op_parse_auth_status(input: &Map<String, Value>) -> Result<Value, String> {
    let stdout = input.get("stdout").and_then(Value::as_str).unwrap_or("");
    let parsed = serde_json::from_str::<Value>(stdout).ok();
    let value = match parsed {
        Some(Value::Object(record))
            if record.get("loggedIn").and_then(Value::as_bool).is_some() =>
        {
            Value::Object(record)
        }
        _ => Value::Null,
    };
    value_result(value)
}

fn reset_seconds_value(value: Option<f64>) -> Option<f64> {
    match value {
        Some(value) if value.is_finite() && value > 0.0 => {
            if value > 100_000_000_000.0 {
                Some(value / 1_000.0)
            } else {
                Some(value)
            }
        }
        _ => None,
    }
}

fn op_usage_limit_refusal(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").cloned().unwrap_or(Value::Null);
    let api_error = message
        .get("api_error")
        .and_then(Value::as_str)
        .unwrap_or("");
    let info = message
        .get("api_error_params")
        .and_then(Value::as_object)
        .and_then(|params| params.get("rate_limit_info"))
        .and_then(Value::as_object);
    let status = info
        .and_then(|entry| entry.get("status"))
        .and_then(Value::as_str);
    if api_error != "usage_limit_reached" && status != Some("rejected") {
        return value_result(Value::Null);
    }
    let resets_at = info
        .and_then(|entry| entry.get("resetsAt"))
        .and_then(Value::as_f64)
        .and_then(|value| reset_seconds_value(Some(value)));
    value_result(json!({ "resetsAt": resets_at }))
}

fn op_completed_tool_input(input: &Map<String, Value>) -> Result<Value, String> {
    let value = input.get("input").and_then(Value::as_object);
    let mut result = Map::new();
    if let Some(record) = value {
        for key in ["skill", "command", "file_path", "path"] {
            if let Some(Value::String(text)) = record.get(key) {
                result.insert(key.to_string(), Value::String(text.clone()));
            }
        }
    }
    value_result(Value::Object(result))
}

fn op_failed_mcp_servers(input: &Map<String, Value>) -> Result<Value, String> {
    let servers = input
        .get("servers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut failed = Vec::new();
    for server in servers {
        let name = server.get("name").and_then(Value::as_str).unwrap_or("");
        let status = server.get("status").and_then(Value::as_str).unwrap_or("");
        if !name.is_empty() && status == "failed" {
            failed.push(Value::String(name.to_string()));
        }
    }
    value_result(Value::Array(failed))
}

fn op_normalize_effort(input: &Map<String, Value>) -> Result<Value, String> {
    let effort = input.get("effort").and_then(Value::as_str).unwrap_or("");
    let normalized = if matches!(effort, "low" | "medium" | "high" | "xhigh" | "max") {
        effort
    } else {
        "high"
    };
    value_result(Value::String(normalized.to_string()))
}

fn op_take_prompt(input: &Map<String, Value>) -> Result<Value, String> {
    let mut kept: Vec<String> = input
        .get("ids")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let uuid = input.get("uuid").and_then(Value::as_str).unwrap_or("");
    if !kept.iter().any(|existing| existing == uuid) {
        kept.push(uuid.to_string());
    }
    while kept.len() > 1_000 {
        kept.remove(0);
    }
    value_result(Value::Array(kept.into_iter().map(Value::String).collect()))
}

fn custom_api_host(base_url: Option<&str>) -> String {
    let Some(raw) = base_url else {
        return String::new();
    };
    let trimmed = raw.trim();
    let Some(rest) = trimmed.split_once("://").map(|(_, rest)| rest) else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let without_user = match authority.rsplit_once('@') {
        Some((_, host)) => host,
        None => authority,
    };
    let host = if without_user.starts_with('[') {
        match without_user.find(']') {
            Some(end) => &without_user[..=end],
            None => without_user,
        }
    } else {
        without_user.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host == "api.anthropic.com" {
        String::new()
    } else {
        host.to_string()
    }
}

fn select_env_value<'a>(
    sign_in_env: Option<&'a Map<String, Value>>,
    cli_environment: Option<&'a Map<String, Value>>,
    name: &str,
) -> Option<&'a Value> {
    if let Some(value) = sign_in_env.and_then(|env| env.get(name))
        && !value.is_null()
    {
        return Some(value);
    }
    cli_environment.and_then(|env| env.get(name))
}

fn op_profile_start(input: &Map<String, Value>) -> Result<Value, String> {
    let sign_in_env = input
        .get("signInSettings")
        .and_then(Value::as_object)
        .and_then(|settings| settings.get("env"))
        .and_then(Value::as_object);
    let cli_environment = input.get("cliEnvironment").and_then(Value::as_object);
    let variables: Vec<&str> = input
        .get("variables")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let first_party_api = variables
        .iter()
        .all(|name| !select_env_value(sign_in_env, cli_environment, name).is_some_and(json_truthy));
    let base_url = select_env_value(sign_in_env, cli_environment, "ANTHROPIC_BASE_URL")
        .and_then(Value::as_str);
    let host = custom_api_host(base_url);
    let custom_host = if host.is_empty() {
        Value::Null
    } else {
        Value::String(host)
    };
    value_result(json!({
        "firstPartyApi": first_party_api,
        "customApiHost": custom_host
    }))
}

fn op_open_turn_input(input: &Map<String, Value>) -> Result<Value, String> {
    let record = input.get("params").and_then(Value::as_object);
    let text_field = |key: &str| -> Value {
        record
            .and_then(|params| params.get(key))
            .and_then(Value::as_str)
            .map_or(Value::Null, |text| Value::String(text.to_string()))
    };
    let write_areas = record
        .and_then(|params| params.get("writeAreas"))
        .and_then(Value::as_array)
        .map(|items| {
            Value::Array(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|area| Value::String(area.to_string()))
                    .collect(),
            )
        })
        .unwrap_or(Value::Null);
    let text = record
        .and_then(|params| params.get("input"))
        .and_then(Value::as_array)
        .map(|items| {
            let texts: Vec<&str> = items
                .iter()
                .filter_map(Value::as_object)
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect();
            texts.join("\n")
        })
        .unwrap_or_default();
    value_result(json!({
        "writeAreas": write_areas,
        "requestedModel": text_field("model"),
        "requestedEffort": text_field("effort"),
        "clientId": text_field("clientUserMessageId"),
        "clientTurnId": text_field("clientTurnId"),
        "text": text,
    }))
}

fn op_open_turn_message(input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = input.get("threadId").and_then(Value::as_str).unwrap_or("");
    let turn_id = input.get("turnId").and_then(Value::as_str).unwrap_or("");
    let text = input.get("text").and_then(Value::as_str).unwrap_or("");
    let context: Vec<Value> = input
        .get("context")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>()
        })
        .unwrap_or_default()
        .into_iter()
        .map(|block| json!({ "type": "text", "text": block }))
        .collect();
    let images = input
        .get("images")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let content = if context.is_empty() && images.is_empty() {
        Value::String(text.to_string())
    } else {
        let mut blocks = context;
        blocks.push(json!({ "type": "text", "text": text }));
        blocks.extend(images);
        Value::Array(blocks)
    };
    value_result(json!({
        "type": "user",
        "message": { "role": "user", "content": content },
        "parent_tool_use_id": null,
        "uuid": turn_id,
        "session_id": thread_id
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = request.as_object().ok_or_else(invalid)?;
    let op = text_field(input, "op")?;
    let action = op.strip_prefix("clientPureLogic.").ok_or_else(invalid)?;
    match action {
        "homeEnabledPlugins" => op_home_enabled_plugins(input),
        "homeSetupPlan" => op_home_setup_plan(input),
        "terminalRefusal" => op_terminal_refusal(input),
        "clientLabels" => op_client_labels(input),
        "mcpStartupEnvironment" => op_mcp_startup_environment(input),
        "shortPromptCache" => op_short_prompt_cache(input),
        "fastModeWarning" => op_fast_mode_warning(input),
        "turnErrorMessage" => op_turn_error_message(input),
        "stderrTail" => op_stderr_tail(input),
        "npmWrapperTarget" => op_npm_wrapper_target(input),
        "clearNeedsAuthMarks" => op_clear_needs_auth_marks(input),
        "threadFromFragments" => op_thread_from_fragments(input),
        "parseAuthStatus" => op_parse_auth_status(input),
        "usageLimitRefusal" => op_usage_limit_refusal(input),
        "completedToolInput" => op_completed_tool_input(input),
        "failedMcpServers" => op_failed_mcp_servers(input),
        "normalizeEffort" => op_normalize_effort(input),
        "takePrompt" => op_take_prompt(input),
        "profileStart" => op_profile_start(input),
        "openTurnInput" => op_open_turn_input(input),
        "openTurnMessage" => op_open_turn_message(input),
        _ => Err(invalid()),
    }
}
