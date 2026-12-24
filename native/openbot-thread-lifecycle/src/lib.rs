use ring::digest::{Context, SHA256};
use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const CODEX_MCP_ADAPTER_VERSION: i64 = 10;
const AGENT_INSTRUCTIONS_FILE_BYTES: i64 = 128_000;
const CODEX_MCP_STARTUP_GRACE_MS: i64 = 10_000;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn map_flag(value: &Map<String, Value>, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut context = Context::new(&SHA256);
    context.update(bytes);
    let digest = context.finish();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in digest.as_ref() {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn js_utf16_cmp(left: &str, right: &str) -> Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

fn sort_strings(mut items: Vec<String>) -> Vec<String> {
    items.sort_by(|left, right| js_utf16_cmp(left, right));
    items
}

fn string_list(input: &Map<String, Value>, key: &str) -> Vec<Value> {
    input
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn value_to_js_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(value_to_js_text)
            .collect::<Vec<String>>()
            .join(","),
        Value::Object(_record) => "[object Object]".to_string(),
    }
}

fn sorted_entries(record: &Map<String, Value>) -> Vec<Value> {
    let mut entries: Vec<(String, String, Value)> = record
        .iter()
        .map(|(key, value)| {
            let joined = format!("{},{}", key, value_to_js_text(value));
            (joined, key.clone(), value.clone())
        })
        .collect();
    entries.sort_by(|left, right| js_utf16_cmp(&left.0, &right.0));
    entries
        .into_iter()
        .map(|(_, key, value)| Value::Array(vec![Value::String(key), value]))
        .collect()
}

fn bool_or_default(agent: &Map<String, Value>, defaults: &Map<String, Value>, key: &str) -> bool {
    match agent.get(key) {
        Some(Value::Bool(value)) => *value,
        _ => defaults.get(key).and_then(Value::as_bool).unwrap_or(false),
    }
}

fn field_or_null(record: &Map<String, Value>, key: &str) -> Value {
    record.get(key).cloned().unwrap_or(Value::Null)
}

fn string_assignment(
    input: &Map<String, Value>,
    approvals: &Value,
    legacy_section_ids: Option<&[String]>,
) -> Result<Value, String> {
    let agent = input
        .get("agent")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let defaults = input
        .get("defaults")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let dynamic_tools = input
        .get("dynamicTools")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let mcp_fingerprint = input
        .get("mcpFingerprint")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let disabled_keys: Vec<String> = match input.get("disabledKeys").and_then(Value::as_array) {
        Some(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        None => input
            .get("disabled")
            .and_then(Value::as_object)
            .map(|record| record.keys().cloned().collect())
            .unwrap_or_default(),
    };
    let disabled_values: Vec<Value> = sort_strings(disabled_keys)
        .into_iter()
        .map(Value::String)
        .collect();
    let bin_directories = field_or_null(input, "binDirectories");
    let command_aliases = field_or_null(input, "commandAliases");
    let folders = string_list(input, "folders");
    let unwritable = string_list(input, "unwritable");
    let excluded = string_list(input, "excluded");
    let mut agent_values = vec![
        field_or_null(agent, "name"),
        field_or_null(agent, "title"),
        field_or_null(agent, "description"),
    ];
    if agent.get("access").and_then(Value::as_str) == Some("workspace") {
        agent_values.push(Value::String("workspace".to_string()));
    }
    if !folders.is_empty() {
        let mut row = vec![Value::String("folders".to_string())];
        row.extend(folders);
        agent_values.push(Value::Array(row));
    }
    if !unwritable.is_empty() {
        let mut row = vec![Value::String("unwritable-folders".to_string())];
        row.extend(unwritable);
        agent_values.push(Value::Array(row));
    }
    if !excluded.is_empty() {
        let mut row = vec![Value::String("excluded".to_string())];
        row.extend(excluded);
        agent_values.push(Value::Array(row));
    }
    if bool_or_default(agent, &defaults, "allowAutomation") {
        agent_values.push(Value::String("automation".to_string()));
    }
    if bool_or_default(agent, &defaults, "quickAcknowledgement") {
        agent_values.push(Value::String("quick-acknowledgement".to_string()));
    }
    if !defaults
        .get("commitCoAuthor")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        agent_values.push(Value::String("no-commit-co-author".to_string()));
    }
    let catalog_commands = string_list(input, "catalogCommands");
    let memory_enabled = agent.get("memory") != Some(&Value::Bool(false));
    let mut outer = vec![
        dynamic_tools,
        mcp_fingerprint,
        Value::Array(disabled_values),
        approvals.clone(),
        Value::Array(vec![bin_directories, command_aliases]),
        Value::from(CODEX_MCP_ADAPTER_VERSION),
        Value::Array(agent_values),
    ];
    if let Some(environment) = input.get("environment").and_then(Value::as_object)
        && !environment.is_empty()
    {
        outer.push(Value::Array(sorted_entries(environment)));
    }
    if let Some(ids) = legacy_section_ids {
        let sorted: Vec<Value> = sort_strings(ids.to_vec())
            .into_iter()
            .map(Value::String)
            .collect();
        outer.push(Value::Array(sorted));
    }
    if let Some(proxy) = input.get("proxy").and_then(Value::as_str)
        && !proxy.is_empty()
    {
        outer.push(Value::String(proxy.to_string()));
    }
    match input.get("instructionsFileName") {
        Some(Value::String(name)) if name == "AGENTS.md" => {}
        Some(value) => outer.push(Value::Array(vec![
            Value::String("instructions-file".to_string()),
            value.clone(),
        ])),
        None => outer.push(Value::Array(vec![
            Value::String("instructions-file".to_string()),
            Value::Null,
        ])),
    }
    if let Some(text) = input
        .get("instructionsFoundText")
        .and_then(Value::as_str)
        && !text.is_empty()
    {
        outer.push(Value::Array(vec![
            Value::String("instructions".to_string()),
            Value::String(text.to_string()),
        ]));
    }
    if !catalog_commands.is_empty() {
        let mut row = vec![Value::String("catalog-commands".to_string())];
        row.extend(catalog_commands);
        outer.push(Value::Array(row));
    }
    outer.push(Value::String("codex-computer-use-off".to_string()));
    if !memory_enabled {
        outer.push(Value::String("memory-off".to_string()));
    }
    Ok(Value::Array(outer))
}

fn fingerprint_hash(
    input: &Map<String, Value>,
    approvals: &Value,
    legacy_section_ids: Option<&[String]>,
) -> Result<String, String> {
    let array = string_assignment(input, approvals, legacy_section_ids)?;
    let text = serde_json::to_string(&array).map_err(|_| invalid())?;
    Ok(sha256_hex(text.as_bytes()))
}

fn tool_fingerprint(input: &Map<String, Value>) -> Result<String, String> {
    let approvals = input.get("approvals").cloned().ok_or_else(invalid)?;
    let legacy_section_ids: Option<Vec<String>> = match input.get("legacySectionIds") {
        Some(Value::Array(items)) => {
            let mut ids = Vec::with_capacity(items.len());
            for item in items {
                ids.push(item.as_str().ok_or_else(invalid)?.to_string());
            }
            Some(ids)
        }
        _ => None,
    };
    fingerprint_hash(input, &approvals, legacy_section_ids.as_deref())
}

fn mcp_set_fingerprint(input: &Map<String, Value>) -> Result<String, String> {
    let mcp_fingerprint = field_or_null(input, "mcpFingerprint");
    let proxied = field_or_null(input, "proxied");
    let bin_directories = field_or_null(input, "binDirectories");
    let command_aliases = field_or_null(input, "commandAliases");
    let outer = Value::Array(vec![
        mcp_fingerprint,
        proxied,
        Value::Array(vec![bin_directories, command_aliases]),
    ]);
    let text = serde_json::to_string(&outer).map_err(|_| invalid())?;
    Ok(sha256_hex(text.as_bytes()))
}

fn decode_tool_approvals(value: &Value) -> Option<Vec<Value>> {
    let entries = value.as_array()?;
    let mut approvals = Vec::with_capacity(entries.len());
    for entry in entries {
        let pair = entry.as_array()?;
        let key = pair.first()?.as_str()?;
        let tools = pair.get(1)?;
        if !tools.is_object() {
            return None;
        }
        approvals.push(Value::Array(vec![
            Value::String(key.to_string()),
            tools.clone(),
        ]));
    }
    Some(approvals)
}

fn approval_revoked_from_checks(checks: &[Value]) -> bool {
    let mut revoked = false;
    for check in checks {
        let kind = check.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind == "changed" {
            let before_present = check
                .get("beforePresent")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let after_present = check
                .get("afterPresent")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let before = check.get("beforeJson").and_then(Value::as_str);
            let after = check.get("afterJson").and_then(Value::as_str);
            if before_present != after_present || before != after {
                revoked = true;
            }
        }
        if kind == "added" {
            let is_new = check.get("isNew").and_then(Value::as_bool).unwrap_or(false);
            let is_approve = check
                .get("isApprove")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if is_new && !is_approve {
                revoked = true;
            }
        }
    }
    revoked
}

fn approval_revoked_from_session_current(
    session: &Value,
    current: &Value,
) -> Result<bool, String> {
    let session_pairs = session.as_array().ok_or_else(invalid)?;
    let current_pairs = current.as_array().ok_or_else(invalid)?;
    let tools_of = |pairs: &[Value]| -> HashMap<String, Map<String, Value>> {
        let mut map = HashMap::new();
        for pair in pairs {
            if let (Some(key), Some(tools)) = (
                pair.get(0).and_then(Value::as_str),
                pair.get(1).and_then(Value::as_object),
            ) {
                map.insert(key.to_string(), tools.clone());
            }
        }
        map
    };
    let before = tools_of(session_pairs);
    let now = tools_of(current_pairs);
    let mut built = Vec::new();
    for pair in session_pairs {
        let Some(key) = pair.get(0).and_then(Value::as_str) else {
            return Err(invalid());
        };
        let Some(tools) = pair.get(1).and_then(Value::as_object) else {
            return Err(invalid());
        };
        for (tool, setting) in tools {
            let after = now.get(key).and_then(|current_tools| current_tools.get(tool));
            built.push(serde_json::json!({
                "kind": "changed",
                "beforePresent": true,
                "afterPresent": after.is_some(),
                "beforeJson": serde_json::to_string(setting).ok(),
                "afterJson": after.and_then(|value| serde_json::to_string(value).ok()),
            }));
        }
    }
    for pair in current_pairs {
        let Some(key) = pair.get(0).and_then(Value::as_str) else {
            return Err(invalid());
        };
        let Some(tools) = pair.get(1).and_then(Value::as_object) else {
            return Err(invalid());
        };
        for (tool, setting) in tools {
            let is_new = before
                .get(key)
                .and_then(|before_tools| before_tools.get(tool))
                .is_none();
            let is_approve = matches!(
                setting
                    .as_object()
                    .and_then(|record| record.get("approval_mode")),
                Some(Value::String(mode)) if mode == "approve"
            );
            built.push(serde_json::json!({
                "kind": "added",
                "isNew": is_new,
                "isApprove": is_approve,
            }));
        }
    }
    Ok(approval_revoked_from_checks(&built))
}

fn decision_result(decision: &str, fingerprint: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("decision".to_string(), Value::String(decision.to_string()));
    result.insert(
        "fingerprint".to_string(),
        Value::String(fingerprint.to_string()),
    );
    Ok(Value::Object(result))
}

fn tool_manifest_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let stored_text = input
        .get("storedText")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let current_approvals = input.get("approvals").cloned().ok_or_else(invalid)?;
    let current_fingerprint = fingerprint_hash(input, &current_approvals, None)?;
    let section_ids: Option<Vec<String>> = match input.get("sectionIds") {
        Some(Value::Array(items)) => {
            let mut ids = Vec::with_capacity(items.len());
            for item in items {
                ids.push(item.as_str().ok_or_else(invalid)?.to_string());
            }
            Some(ids)
        }
        _ => None,
    };
    let (stored_fingerprint, tail) = match stored_text.find('\n') {
        Some(index) => (&stored_text[..index], Some(&stored_text[index + 1..])),
        None => (stored_text, None),
    };
    if stored_fingerprint == current_fingerprint {
        return decision_result("current", &current_fingerprint);
    }
    if let Some(ids) = &section_ids
        && stored_fingerprint == fingerprint_hash(input, &current_approvals, Some(ids))?
    {
        return decision_result("write", &current_fingerprint);
    }
    let Some(tail) = tail else {
        return decision_result("reject", &current_fingerprint);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(tail) else {
        return decision_result("reject", &current_fingerprint);
    };
    let Some(session_items) = decode_tool_approvals(&parsed) else {
        return decision_result("reject", &current_fingerprint);
    };
    let session_approvals = Value::Array(session_items);
    if approval_revoked_from_session_current(&session_approvals, &current_approvals)? {
        return decision_result("reject", &current_fingerprint);
    }
    let mut matched = stored_fingerprint == fingerprint_hash(input, &session_approvals, None)?;
    if !matched
        && let Some(ids) = &section_ids
    {
        matched = stored_fingerprint == fingerprint_hash(input, &session_approvals, Some(ids))?;
    }
    if matched {
        decision_result("write", &current_fingerprint)
    } else {
        decision_result("reject", &current_fingerprint)
    }
}

fn copy_present(target: &mut Map<String, Value>, input: &Map<String, Value>, key: &str) {
    if let Some(value) = input.get(key) {
        target.insert(key.to_string(), value.clone());
    }
}

fn instructions_build(input: &Map<String, Value>) -> Result<Value, String> {
    let mut options = Map::new();
    if let Some(folders) = input.get("folders")
        && !folders.is_null()
    {
        options.insert("folders".to_string(), folders.clone());
    }
    for key in [
        "computerUseInOwnChat",
        "computerUseNotReady",
        "sideThread",
        "passwordVault",
        "vaultItems",
        "serverHost",
        "hostedStorageGb",
        "agentCursorDrawn",
        "computerUseOnWayland",
        "computerUseInputRefused",
        "computerUseForegroundInput",
        "responseStyle",
        "memoryReview",
        "skillRevision",
        "memoryLimit",
        "storedMemoryCount",
    ] {
        copy_present(&mut options, input, key);
    }
    let turn_context = map_flag(input, "turnContext");
    let claude_turn_context = map_flag(input, "claudeTurnContext");
    let memory_enabled = map_flag(input, "memoryEnabled");
    options.insert(
        "memoriesInTurns".to_string(),
        Value::Bool(memory_enabled && turn_context),
    );
    options.insert("teammatesInTurns".to_string(), Value::Bool(turn_context));
    options.insert("savedLoginsInTurns".to_string(), Value::Bool(turn_context));
    options.insert(
        "instructionsFileInTurns".to_string(),
        Value::Bool(claude_turn_context),
    );
    options.insert(
        "agentContextInTurns".to_string(),
        Value::Bool(claude_turn_context),
    );
    for key in [
        "sectionTeammates",
        "homeSkills",
        "workspaceSkills",
    ] {
        copy_present(&mut options, input, key);
    }
    options.insert(
        "httpMcpServers".to_string(),
        Value::Bool(map_flag(input, "hasHttpServer")),
    );
    options.insert(
        "mcpApps".to_string(),
        Value::Bool(map_flag(input, "hasMcpApps")),
    );
    copy_present(&mut options, input, "deferredMcpServers");
    let mcp_tools_by_tool_call = map_flag(input, "mcpToolsByToolCall");
    options.insert(
        "mcpToolsByToolCall".to_string(),
        Value::Bool(mcp_tools_by_tool_call),
    );
    options.insert(
        "catalogAsMcpTools".to_string(),
        Value::Bool(map_flag(input, "catalogAsMcpTools")),
    );
    options.insert(
        "openCodeExecute".to_string(),
        Value::Bool(map_flag(input, "openCodeExecute")),
    );
    copy_present(&mut options, input, "instructionsFileName");
    copy_present(&mut options, input, "instructionsFile");
    if mcp_tools_by_tool_call {
        let tool_catalog = input
            .get("toolCatalog")
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        options.insert("toolCatalog".to_string(), tool_catalog);
    }
    let mut result = Map::new();
    result.insert("options".to_string(), Value::Object(options));
    Ok(Value::Object(result))
}

fn insert_all(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
}

fn codex_config(input: &Map<String, Value>) -> Result<Value, String> {
    let mcp_servers = input
        .get("mcpServers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut config = Map::new();
    if !mcp_servers.is_empty() {
        config.insert("mcp_servers".to_string(), Value::Object(mcp_servers));
    }
    config.insert(
        "tools".to_string(),
        serde_json::json!({
            "update_plan": { "enabled": true },
            "experimental_request_user_input": { "enabled": false },
        }),
    );
    config.insert(
        "model_reasoning_effort".to_string(),
        input
            .get("modelReasoningEffort")
            .cloned()
            .unwrap_or(Value::Null),
    );
    if let Some(features) = input.get("featuresConfig").and_then(Value::as_object) {
        insert_all(&mut config, features);
    }
    if let Some(prompt) = input.get("promptSettings").and_then(Value::as_object) {
        insert_all(&mut config, prompt);
    }
    for key in [
        "plugins.computer-use@openai-bundled.enabled",
        "plugins.unified-computer-use@openai-bundled.enabled",
        "plugins.browser@openai-bundled.enabled",
        "plugins.browser@openai-curated-remote.enabled",
        "plugins.chrome@openai-bundled.enabled",
        "plugins.chrome-dev@openai-bundled.enabled",
        "plugins.chrome-internal@openai-bundled.enabled",
    ] {
        config.insert(key.to_string(), Value::Bool(false));
    }
    if !map_flag(input, "keepsHostedWebSearch") {
        config.insert(
            "web_search".to_string(),
            Value::String("disabled".to_string()),
        );
    }
    config.insert(
        "project_doc_max_bytes".to_string(),
        Value::from(AGENT_INSTRUCTIONS_FILE_BYTES),
    );
    config.insert(
        "mcp_optional_startup_grace_ms".to_string(),
        Value::from(CODEX_MCP_STARTUP_GRACE_MS),
    );
    let mut namespaces = string_list(input, "baseDirectNamespaces");
    namespaces.extend(string_list(input, "directNamespaces"));
    config.insert(
        "features.code_mode.direct_only_tool_namespaces".to_string(),
        Value::Array(namespaces),
    );
    if let Some(sandbox) = input.get("sandboxConfig").and_then(Value::as_object) {
        insert_all(&mut config, sandbox);
    }
    for source_key in ["commandCertificates", "environment"] {
        if let Some(entries) = input.get(source_key).and_then(Value::as_object) {
            for (name, value) in entries {
                config.insert(
                    format!("shell_environment_policy.set.{name}"),
                    value.clone(),
                );
            }
        }
    }
    let mut result = Map::new();
    result.insert("config".to_string(), Value::Object(config));
    Ok(Value::Object(result))
}

fn start_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = input
        .get("provider")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let reason = input.get("reason").and_then(Value::as_str);
    let sessions = input
        .get("sessions")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let start_reason = match reason {
        Some(value) => value.to_string(),
        None => match sessions.last() {
            Some(previous) => {
                if previous.get("provider").and_then(Value::as_str) == Some(provider) {
                    "retired-session".to_string()
                } else {
                    "provider-switch".to_string()
                }
            }
            None => "new-session".to_string(),
        },
    };
    let replaced = if start_reason == "missing-session" {
        Value::Null
    } else {
        sessions
            .iter()
            .rev()
            .find(|session| session.get("provider").and_then(Value::as_str) == Some(provider))
            .and_then(|session| session.get("externalSessionId").and_then(Value::as_str))
            .map(|id| Value::String(id.to_string()))
            .unwrap_or(Value::Null)
    };
    let mut result = Map::new();
    result.insert(
        "startReason".to_string(),
        Value::String(start_reason.clone()),
    );
    result.insert("replacedExternalSessionId".to_string(), replaced);
    result.insert(
        "key".to_string(),
        Value::String(format!("{provider}:{start_reason}")),
    );
    Ok(Value::Object(result))
}

fn stale_files(input: &Map<String, Value>) -> Result<Value, String> {
    let retained: HashSet<String> = input
        .get("retained")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let files = input
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut stale = Vec::new();
    for file in files {
        let name = file.as_str().ok_or_else(invalid)?;
        if name.len() == 64
            && name
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && !retained.contains(name)
        {
            stale.push(Value::String(name.to_string()));
        }
    }
    Ok(Value::Array(stale))
}

fn param_bundle(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input
        .get("agent")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let provider = input
        .get("clientProvider")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let access_enforced = map_flag(input, "accessEnforced");
    let asks_first = map_flag(input, "asksFirst");
    let approval_policy = if asks_first && !access_enforced {
        "untrusted"
    } else {
        "on-request"
    };
    let owner_computer_use = map_flag(input, "ownerComputerUseEnabled");
    let agent_computer_use = agent.get("computerUse") != Some(&Value::Bool(false));
    let is_task = map_flag(input, "isTaskThread");
    let is_routine = map_flag(input, "isRoutineThread");
    let has_channel = map_flag(input, "hasChannel");
    let concurrent = map_flag(input, "concurrentTurns");
    let computer_use_in_own_chat = is_task && !is_routine && owner_computer_use;
    let runs_beside = is_task || (has_channel && concurrent);
    let mut params = Map::new();
    params.insert(
        "approvalPolicy".to_string(),
        Value::String(approval_policy.to_string()),
    );
    if map_flag(input, "toolSandbox") && access_enforced {
        params.insert("workspaceOnly".to_string(), Value::Bool(true));
        let excluded = string_list(input, "excludedFolders");
        if !excluded.is_empty() {
            params.insert("excludedFolders".to_string(), Value::Array(excluded));
        }
        params.insert(
            "writeAreas".to_string(),
            Value::Array(string_list(input, "writeAreas")),
        );
    }
    if provider != "codex" && !agent_computer_use {
        params.insert("computerUse".to_string(), Value::Bool(false));
    }
    if provider != "codex" {
        let agent_id = agent
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        params.insert(
            "openbotAgentId".to_string(),
            Value::String(agent_id.to_string()),
        );
    }
    if (provider == "claude" || provider == "grok") && has_channel {
        params.insert("channelTools".to_string(), Value::Bool(true));
    }
    let hidden = string_list(input, "hidden");
    if !hidden.is_empty() {
        params.insert(
            "excludedInstructionFiles".to_string(),
            Value::Array(hidden),
        );
    }
    let mut result = Map::new();
    result.insert("params".to_string(), Value::Object(params));
    result.insert(
        "computerUseInOwnChat".to_string(),
        Value::Bool(computer_use_in_own_chat),
    );
    result.insert("runsBesideOwnChat".to_string(), Value::Bool(runs_beside));
    Ok(Value::Object(result))
}

fn runs_background(input: &Map<String, Value>) -> Result<bool, String> {
    let has_filter = map_flag(input, "hasProviderFilter");
    let sessions = input
        .get("sessions")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let holds = input
        .get("holds")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let providers: Vec<&str> = input
        .get("providers")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for (index, session) in sessions.iter().enumerate() {
        if session.get("state").and_then(Value::as_str) != Some("active") {
            continue;
        }
        if has_filter {
            let provider = session.get("provider").and_then(Value::as_str);
            if !provider.is_some_and(|value| providers.contains(&value)) {
                continue;
            }
        }
        let hold = holds
            .get(index)
            .and_then(Value::as_str)
            .unwrap_or("skip");
        if hold == "failure" || hold == "true" {
            return Ok(true);
        }
    }
    Ok(false)
}

fn instructions_file(input: &Map<String, Value>) -> Result<Value, String> {
    let file = input.get("file").cloned().unwrap_or(Value::Null);
    let sent = input.get("sent").cloned().unwrap_or(Value::Null);
    let names = input
        .get("fileNames")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut hidden = Vec::new();
    if map_flag(input, "cliReadsProjectFiles") {
        let read: Vec<&str> = input
            .get("readNames")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let missing: Vec<&str> = input
            .get("missingNames")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let sent_name = sent
            .as_object()
            .and_then(|record| record.get("fileName"))
            .and_then(Value::as_str);
        for name in names {
            let Some(name_text) = name.as_str() else {
                continue;
            };
            let was_read = read.contains(&name_text);
            let sent_here = sent_name == Some(name_text);
            let missing_here = missing.contains(&name_text);
            if !was_read && (sent_here || missing_here) {
                hidden.push(Value::String(name_text.to_string()));
            }
        }
    }
    let file_name = file
        .as_object()
        .and_then(|record| record.get("fileName"))
        .and_then(Value::as_str)
        .unwrap_or("AGENTS.md");
    let mut out = Map::new();
    out.insert("fileName".to_string(), Value::String(file_name.to_string()));
    out.insert("found".to_string(), file);
    out.insert("file".to_string(), sent);
    out.insert("hiddenFromCli".to_string(), Value::Array(hidden));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "featuresConfig" => {
            let base = request
                .get("base")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let version_unknown = field_bool(&request, "versionUnknown");
            let takes_164 = field_bool(&request, "takes164");
            let takes_162 = field_bool(&request, "takes162");
            let mut out = Map::new();
            for (key, value) in base {
                if !version_unknown && !takes_164 && key == "features.mcp_tool_list_changed" {
                    continue;
                }
                if !version_unknown && !takes_164 && !takes_162 && key == "features.multi_agent_v2_dynamic_tools" {
                    continue;
                }
                out.insert(key.clone(), value.clone());
            }
            let mut result = Map::new();
            result.insert("config".to_string(), Value::Object(out));
            Ok(Value::Object(result))
        }
        "waitingForMcpStartup" => {
            let params = request
                .get("params")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(invalid)?;
            let grace = request.get("graceMs").and_then(Value::as_i64).ok_or_else(invalid)?;
            let mut out_params = params;
            if let Some(Value::Object(config)) = out_params.get_mut("config") {
                config.insert(
                    "mcp_optional_startup_grace_ms".to_string(),
                    Value::from(grace),
                );
            }
            let mut result = Map::new();
            result.insert("params".to_string(), Value::Object(out_params));
            Ok(Value::Object(result))
        }
        "approvalsValid" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut valid = true;
            for entry in entries {
                let pair = entry.as_array().ok_or_else(invalid)?;
                if pair.len() != 2 {
                    return Err(invalid());
                }
                if pair[0].as_str().is_none() || !matches!(pair[1], Value::Object(_)) {
                    valid = false;
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(valid));
            Ok(Value::Object(result))
        }
        "approvalRevoked" => {
            let checks: Vec<Value> = match request.get("session").and_then(Value::as_array) {
                Some(session) => {
                    let current = request.get("current").and_then(Value::as_array).ok_or_else(invalid)?;
                    let session_value = Value::Array(session.clone());
                    let current_value = Value::Array(current.clone());
                    let built = approval_revoked_from_session_current(&session_value, &current_value)?;
                    let mut result = Map::new();
                    result.insert("value".to_string(), Value::Bool(built));
                    return Ok(Value::Object(result));
                }
                None => request.get("checks").and_then(Value::as_array).ok_or_else(invalid)?.clone(),
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(approval_revoked_from_checks(&checks)));
            Ok(Value::Object(result))
        }
        "missingSessionFile" => {
            let is_error = field_bool(&request, "isError");
            let code = request.get("code").and_then(Value::as_str);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(is_error && code == Some("ENOENT")));
            Ok(Value::Object(result))
        }
        "sha256" => {
            let text = request.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
            value_result(Value::String(sha256_hex(text.as_bytes())))
        }
        "toolFingerprint" => {
            let input = request.as_object().ok_or_else(invalid)?;
            value_result(Value::String(tool_fingerprint(input)?))
        }
        "mcpSetFingerprint" => {
            let input = request.as_object().ok_or_else(invalid)?;
            value_result(Value::String(mcp_set_fingerprint(input)?))
        }
        "toolManifestDecision" => {
            let input = request.as_object().ok_or_else(invalid)?;
            tool_manifest_decision(input)
        }
        "instructionsBuild" => {
            let input = request.as_object().ok_or_else(invalid)?;
            instructions_build(input)
        }
        "codexConfig" => {
            let input = request.as_object().ok_or_else(invalid)?;
            codex_config(input)
        }
        "startPlan" => {
            let input = request.as_object().ok_or_else(invalid)?;
            start_plan(input)
        }
        "staleFiles" => {
            let input = request.as_object().ok_or_else(invalid)?;
            value_result(stale_files(input)?)
        }
        "paramBundle" => {
            let input = request.as_object().ok_or_else(invalid)?;
            param_bundle(input)
        }
        "runsBackground" => {
            let input = request.as_object().ok_or_else(invalid)?;
            value_result(Value::Bool(runs_background(input)?))
        }
        "instructionsFile" => {
            let input = request.as_object().ok_or_else(invalid)?;
            instructions_file(input)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_lifecycle_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_lifecycle_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
