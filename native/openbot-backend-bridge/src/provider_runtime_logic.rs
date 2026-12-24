use serde_json::{Map, Value, json};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_str<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn object_field<'a>(
    input: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Map<String, Value>, String> {
    input
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(invalid)
}

fn string_array(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
}

fn optional_string_array(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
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

fn insert_all(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
}

fn op_compose_params(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_field(input, "m")?;
    let config = input
        .get("g")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let workspace = object_field(input, "w")?;
    let bundle = object_field(input, "b")?;
    let instructions = object_field(input, "i")?;
    let provider = opt_str(input, "c").unwrap_or("");
    let agent = input.get("a").and_then(Value::as_object);
    let mut out = Map::new();
    match mode {
        "start" => {
            insert_all(&mut out, &config);
            if let Some(value) = agent.and_then(|record| record.get("model")) {
                out.insert("model".to_string(), value.clone());
            }
            if let Some(value) = agent.and_then(|record| record.get("reasoningEffort")) {
                out.insert("effort".to_string(), value.clone());
            }
            insert_all(&mut out, workspace);
            insert_all(&mut out, bundle);
            out.insert(
                "approvalsReviewer".to_string(),
                Value::String("user".to_string()),
            );
            out.insert(
                "sandbox".to_string(),
                input.get("sandbox").cloned().unwrap_or(Value::Null),
            );
            insert_all(&mut out, instructions);
            out.insert(
                "serviceName".to_string(),
                Value::String("openbot".to_string()),
            );
            out.insert(
                "dynamicTools".to_string(),
                input.get("d").cloned().unwrap_or(Value::Array(Vec::new())),
            );
        }
        "thread" => {
            out.insert(
                "threadId".to_string(),
                Value::String(text_field(input, "t")?.to_string()),
            );
            if let Some(value) = agent.and_then(|record| record.get("model")) {
                out.insert("model".to_string(), value.clone());
            }
            if let Some(value) = agent.and_then(|record| record.get("reasoningEffort")) {
                out.insert("effort".to_string(), value.clone());
            }
            insert_all(&mut out, workspace);
            insert_all(&mut out, bundle);
            out.insert(
                "approvalsReviewer".to_string(),
                Value::String("user".to_string()),
            );
            out.insert(
                "sandbox".to_string(),
                input.get("sandbox").cloned().unwrap_or(Value::Null),
            );
            insert_all(&mut out, instructions);
            if provider != "codex" {
                out.insert(
                    "dynamicTools".to_string(),
                    input.get("d").cloned().unwrap_or(Value::Array(Vec::new())),
                );
            }
            insert_all(&mut out, &config);
        }
        _ => return Err(invalid()),
    }
    Ok(Value::Object(out))
}

fn op_fingerprint_fields(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    for (short, long) in [
        ("a", "agent"),
        ("d", "defaults"),
        ("dt", "dynamicTools"),
        ("mf", "mcpFingerprint"),
        ("ap", "approvals"),
        ("bd", "binDirectories"),
        ("ca", "commandAliases"),
        ("fo", "folders"),
        ("uw", "unwritable"),
        ("ex", "excluded"),
        ("cc", "catalogCommands"),
        ("en", "environment"),
        ("pr", "proxy"),
        ("if", "instructionsFileName"),
        ("ft", "instructionsFoundText"),
    ] {
        out.insert(
            long.to_string(),
            input.get(short).cloned().unwrap_or(Value::Null),
        );
    }
    let disabled_keys: Vec<Value> = input
        .get("di")
        .and_then(Value::as_object)
        .map(|record| record.keys().cloned().map(Value::String).collect())
        .unwrap_or_default();
    out.insert("disabledKeys".to_string(), Value::Array(disabled_keys));
    Ok(Value::Object(out))
}

fn op_handoff_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let is_execution = flag(input, "e");
    let is_task = flag(input, "t");
    let branch = flag(input, "br");
    let imported = flag(input, "im");
    let sessions = string_array(input, "ss")?;
    if is_execution && !is_task {
        return Ok(json!({ "k": true, "ns": [], "as": [] }));
    }
    if sessions.is_empty() && !branch && !imported {
        return Ok(json!({ "k": true, "ns": [], "as": [] }));
    }
    let recent = input
        .get("rc")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut needed: Vec<String> = Vec::new();
    let mut assignments: Vec<Value> = Vec::new();
    let mut seen_turns: Vec<(String, String)> = Vec::new();
    for row in recent {
        let record = row.as_object().ok_or_else(invalid)?;
        let provider_session_id = match record.get("s").and_then(Value::as_str) {
            Some(value) => value,
            None => continue,
        };
        let session_id = match sessions
            .iter()
            .find(|id| id.as_str() == provider_session_id)
        {
            Some(value) => value.clone(),
            None => continue,
        };
        let turn_id = match record.get("t").and_then(Value::as_str) {
            Some(text) if !text.is_empty() => text.to_string(),
            _ => continue,
        };
        let key = (session_id.clone(), turn_id.clone());
        if seen_turns.contains(&key) {
            continue;
        }
        seen_turns.push(key);
        if !needed.contains(&session_id) {
            needed.push(session_id.clone());
        }
        let message_id = record
            .get("i")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        assignments.push(json!([message_id, session_id, turn_id]));
    }
    Ok(json!({
        "k": false,
        "ns": needed,
        "as": assignments
    }))
}

fn op_session_name(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "c") {
        return Ok(Value::Null);
    }
    let agent_name = text_field(input, "a")?;
    let prefix = "OpenBot · ";
    let name = format!("{prefix}{agent_name}");
    let current = match input.get("n") {
        Some(Value::Null) | None => None,
        Some(Value::String(text)) => Some(text.as_str()),
        _ => return Err(invalid()),
    };
    match current {
        Some(existing) if existing == name => Ok(Value::Null),
        Some(existing) if !existing.starts_with(prefix) => Ok(Value::Null),
        _ => Ok(Value::String(name)),
    }
}

fn op_instructions_options(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let memory_enabled = agent.get("memory") != Some(&Value::Bool(false));
    let computer_use_enabled = agent.get("computerUse") != Some(&Value::Bool(false));
    let turn_context = flag(input, "tc");
    let claude_turn_context = flag(input, "ct");
    let mcp_tools_by_tool_call = flag(input, "mt");
    let mcp_servers = input
        .get("ms")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_http = mcp_servers
        .iter()
        .any(|server| server.get("transport").and_then(Value::as_str) == Some("http"));
    let has_mcp_apps = mcp_servers
        .iter()
        .any(|server| server.get("id").and_then(Value::as_str) != Some("openbot-computer-use"));
    let has_computer_use = mcp_servers
        .iter()
        .any(|server| server.get("id").and_then(Value::as_str) == Some("openbot-computer-use"));
    let mut options = Map::new();
    if let Some(folders) = input.get("f")
        && !folders.is_null()
    {
        options.insert("folders".to_string(), folders.clone());
    }
    for (key, value) in [
        ("computerUseInOwnChat", Value::Bool(flag(input, "cu"))),
        (
            "computerUseNotReady",
            Value::Bool(computer_use_enabled && !has_computer_use),
        ),
        ("sideThread", Value::Bool(flag(input, "sd"))),
        ("passwordVault", Value::Bool(flag(input, "pv"))),
        (
            "vaultItems",
            input.get("vi").cloned().unwrap_or(Value::Null),
        ),
        ("serverHost", Value::Bool(flag(input, "sh"))),
        (
            "hostedStorageGb",
            input.get("hg").cloned().unwrap_or(Value::Null),
        ),
        ("agentCursorDrawn", Value::Bool(flag(input, "cd"))),
        ("computerUseOnWayland", Value::Bool(flag(input, "cw"))),
        ("computerUseInputRefused", Value::Bool(flag(input, "ci"))),
        ("computerUseForegroundInput", Value::Bool(flag(input, "cf"))),
        (
            "responseStyle",
            input.get("rs").cloned().unwrap_or(Value::Null),
        ),
        ("memoryReview", Value::Bool(flag(input, "mr"))),
        ("skillRevision", Value::Bool(flag(input, "sk"))),
        (
            "memoryLimit",
            input.get("ml").cloned().unwrap_or(Value::Null),
        ),
        (
            "storedMemoryCount",
            input.get("sc").cloned().unwrap_or(Value::Null),
        ),
    ] {
        options.insert(key.to_string(), value);
    }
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
    for (key, default) in [
        ("se", Value::Null),
        ("hs", Value::Array(Vec::new())),
        ("ws", Value::Array(Vec::new())),
    ] {
        let long = match key {
            "se" => "sectionTeammates",
            "hs" => "homeSkills",
            _ => "workspaceSkills",
        };
        options.insert(long.to_string(), input.get(key).cloned().unwrap_or(default));
    }
    options.insert("httpMcpServers".to_string(), Value::Bool(has_http));
    options.insert("mcpApps".to_string(), Value::Bool(has_mcp_apps));
    options.insert(
        "deferredMcpServers".to_string(),
        input.get("dm").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    options.insert(
        "mcpToolsByToolCall".to_string(),
        Value::Bool(mcp_tools_by_tool_call),
    );
    options.insert(
        "catalogAsMcpTools".to_string(),
        Value::Bool(flag(input, "cm")),
    );
    options.insert(
        "openCodeExecute".to_string(),
        Value::Bool(flag(input, "oc")),
    );
    options.insert(
        "instructionsFileName".to_string(),
        input.get("if").cloned().unwrap_or(Value::Null),
    );
    options.insert(
        "instructionsFile".to_string(),
        input.get("fx").cloned().unwrap_or(Value::Null),
    );
    if mcp_tools_by_tool_call {
        options.insert(
            "toolCatalog".to_string(),
            input.get("tl").cloned().unwrap_or(Value::Array(Vec::new())),
        );
    }
    Ok(json!({ "options": options }))
}

fn op_instructions_result(input: &Map<String, Value>) -> Result<Value, String> {
    let instructions = text_field(input, "i")?.to_string();
    let mut out = Map::new();
    out.insert(
        "developerInstructions".to_string(),
        Value::String(instructions),
    );
    if !flag(input, "tc") {
        return Ok(Value::Object(out));
    }
    if flag(input, "mi")
        && let Some(memory_context) = input.get("mc")
    {
        out.insert("memoryContext".to_string(), memory_context.clone());
    }
    out.insert(
        "sectionTeammates".to_string(),
        input.get("se").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "savedLogins".to_string(),
        input.get("pv").cloned().unwrap_or(Value::Null),
    );
    if flag(input, "it")
        && let Some(instructions_file) = input.get("fx")
    {
        out.insert("instructionsFile".to_string(), instructions_file.clone());
    }
    if flag(input, "ai") {
        let parts = input
            .get("ac")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut texts = Vec::with_capacity(parts.len());
        for part in parts {
            texts.push(part.as_str().ok_or_else(invalid)?.to_string());
        }
        out.insert("agentContext".to_string(), Value::String(texts.join("\n")));
    }
    if opt_str(input, "rs") == Some("natural") && opt_str(input, "p") == Some("claude") {
        out.insert("turnStyleReminder".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(out))
}

fn op_deferred_names(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = opt_str(input, "p").unwrap_or("");
    let chosen = match provider {
        "codex" => input.get("c"),
        "opencode" => input.get("o"),
        _ => {
            if flag(input, "mt") {
                input.get("f")
            } else {
                None
            }
        }
    };
    match chosen {
        Some(Value::Array(names)) => Ok(Value::Array(names.clone())),
        _ => Ok(Value::Array(Vec::new())),
    }
}

fn workspace_instruction_files(provider: &str) -> Vec<&'static str> {
    match provider {
        "codex" | "opencode" | "cline" | "kimi" | "mistral" | "muse" | "hermes" => {
            vec!["AGENTS.md"]
        }
        "claude" => vec!["CLAUDE.md"],
        "cursor" | "devin" | "copilot" | "pi" | "inception" | "deepseek" | "openrouter" => {
            vec!["AGENTS.md", "CLAUDE.md"]
        }
        "grok" | "antigravity" | "acp" => Vec::new(),
        _ => vec!["AGENTS.md"],
    }
}

fn op_instructions_file_policy(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text_field(input, "p")?;
    let access_enforced = flag(input, "a");
    let read: Vec<Value> = if provider == "claude" && access_enforced {
        Vec::new()
    } else {
        workspace_instruction_files(provider)
            .into_iter()
            .map(|name| Value::String(name.to_string()))
            .collect()
    };
    let cli_reads_project_files = provider == "claude" && !access_enforced;
    Ok(json!({
        "r": read,
        "c": cli_reads_project_files
    }))
}

fn op_instructions_file_record(input: &Map<String, Value>) -> Result<Value, String> {
    let file = input.get("f").cloned().unwrap_or(Value::Null);
    let sent = input.get("s").cloned().unwrap_or(Value::Null);
    let names = input
        .get("n")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut hidden = Vec::new();
    if flag(input, "c") {
        let read = optional_string_array(input, "r");
        let missing = optional_string_array(input, "m");
        let sent_name = sent
            .as_object()
            .and_then(|record| record.get("fileName"))
            .and_then(Value::as_str);
        for name in names {
            let Some(name_text) = name.as_str() else {
                continue;
            };
            let was_read = read.iter().any(|read_name| read_name == name_text);
            let sent_here = sent_name == Some(name_text);
            let missing_here = missing.iter().any(|missing_name| missing_name == name_text);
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

fn char_is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn char_is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn boundary_before(bytes: &[u8], pos: usize) -> bool {
    pos == 0 || !char_is_word(bytes[pos - 1])
}

fn boundary_after(bytes: &[u8], pos: usize) -> bool {
    pos >= bytes.len() || !char_is_word(bytes[pos])
}

fn starts_ci(bytes: &[u8], pos: usize, needle: &[u8]) -> bool {
    pos + needle.len() <= bytes.len() && bytes[pos..pos + needle.len()].eq_ignore_ascii_case(needle)
}

fn find_cs(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || needle.len() > bytes.len() {
        return out;
    }
    for start in 0..=bytes.len() - needle.len() {
        if &bytes[start..start + needle.len()] == needle {
            out.push(start);
        }
    }
    out
}

fn find_ci(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || needle.len() > bytes.len() {
        return out;
    }
    for start in 0..=bytes.len() - needle.len() {
        if starts_ci(bytes, start, needle) {
            out.push(start);
        }
    }
    out
}

fn bounded_literal(bytes: &[u8], needle: &[u8]) -> bool {
    find_cs(bytes, needle)
        .iter()
        .any(|start| boundary_before(bytes, *start) && boundary_after(bytes, start + needle.len()))
}

fn bun_processor(text: &str) -> bool {
    let bytes = text.as_bytes();
    let prefix = b"this cpu is missing ";
    for start in find_ci(bytes, prefix) {
        if !boundary_before(bytes, start) {
            continue;
        }
        let mut pos = start + prefix.len();
        let token_start = pos;
        while pos < bytes.len() && !char_is_space(bytes[pos]) {
            pos += 1;
        }
        if pos == token_start {
            continue;
        }
        if !starts_ci(bytes, pos, b" support") {
            continue;
        }
        pos += " support".len();
        if bytes.get(pos) == Some(&b',') {
            pos += 1;
        }
        if bytes.get(pos) != Some(&b' ') {
            continue;
        }
        pos += 1;
        let agent_word_len = if starts_ci(bytes, pos, b"which") {
            5
        } else if starts_ci(bytes, pos, b"that") {
            4
        } else {
            continue;
        };
        pos += agent_word_len;
        if !starts_ci(bytes, pos, b" bun requires") {
            continue;
        }
        let end = pos + " bun requires".len();
        if boundary_after(bytes, end) {
            return true;
        }
    }
    false
}

fn compiled_processor(text: &str) -> bool {
    let bytes = text.as_bytes();
    let prefix = b"compiled with ";
    let suffix = b" enabled, but this feature is not available";
    for start in find_ci(bytes, prefix) {
        if !boundary_before(bytes, start) {
            continue;
        }
        let mut pos = start + prefix.len();
        let token_start = pos;
        while pos < bytes.len() && !char_is_space(bytes[pos]) {
            pos += 1;
        }
        if pos == token_start {
            continue;
        }
        if starts_ci(bytes, pos, suffix) && boundary_after(bytes, pos + suffix.len()) {
            return true;
        }
    }
    false
}

fn kernel_reason(text: &str) -> Option<&'static str> {
    let bytes = text.as_bytes();
    if bounded_literal(bytes, b"page-size.cc")
        || bounded_literal(bytes, b"Compile-time page size does not match")
    {
        return Some("error.provider.largeMemoryPages");
    }
    if bounded_literal(bytes, b"AF_INET6") || bounded_literal(bytes, b"enforce_kernel_ipv6_support")
    {
        return Some("error.provider.ipv6Missing");
    }
    None
}

fn exact_contains(bytes: &[u8], needle: &[u8]) -> bool {
    find_cs(bytes, needle).into_iter().next().is_some()
}

fn grok_default_model_not_allowed(text: &str) -> bool {
    let bytes = text.as_bytes();
    let first = b"(your default) isn't allowed by allowed_models";
    if find_cs(bytes, first)
        .iter()
        .any(|start| boundary_after(bytes, start + first.len()))
    {
        return true;
    }
    bounded_literal(bytes, b"None of your models are allowed by allowed_models")
}

fn op_exit_detail(input: &Map<String, Value>) -> Result<Value, String> {
    let detailed = opt_str(input, "d").unwrap_or("");
    let original = opt_str(input, "o").unwrap_or("");
    let zero_limit = flag(input, "z");
    let detailed_bytes = detailed.as_bytes();
    let original_bytes = original.as_bytes();
    if bounded_literal(
        detailed_bytes,
        b"Database is not empty and has no session table",
    ) {
        return Ok(Value::String(
            "error.provider.opencodeDatabaseNewer".to_string(),
        ));
    }
    if bounded_literal(detailed_bytes, b"timed out waiting for state db backfill") {
        return Ok(Value::String("error.provider.codexStateBusy".to_string()));
    }
    if grok_default_model_not_allowed(detailed) {
        return Ok(Value::String(
            "error.provider.grokDefaultModelNotAllowed".to_string(),
        ));
    }
    if exact_contains(original_bytes, b"(signal SIGKILL)") && zero_limit {
        return Ok(Value::String(
            "error.provider.realtimeLimitZero".to_string(),
        ));
    }
    if bun_processor(detailed)
        || (exact_contains(original_bytes, b"(signal SIGILL)") && compiled_processor(detailed))
    {
        return Ok(Value::String("error.provider.cpuUnsupported".to_string()));
    }
    match kernel_reason(detailed) {
        Some(key) => Ok(Value::String(key.to_string())),
        None => Ok(Value::Null),
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let action = op
        .strip_prefix("providerRuntimeLogic.")
        .ok_or_else(invalid)?;
    let result = match action {
        "composeParams" => op_compose_params(input)?,
        "fingerprintFields" => op_fingerprint_fields(input)?,
        "handoffPlan" => op_handoff_plan(input)?,
        "sessionName" => op_session_name(input)?,
        "instructionsOptions" => op_instructions_options(input)?,
        "instructionsResult" => op_instructions_result(input)?,
        "deferredNames" => op_deferred_names(input)?,
        "instructionsFilePolicy" => op_instructions_file_policy(input)?,
        "instructionsFileRecord" => op_instructions_file_record(input)?,
        "exitDetail" => op_exit_detail(input)?,
        _ => return Err(invalid()),
    };
    value_result(result)
}
