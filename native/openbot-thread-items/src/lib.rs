use regex::Regex;
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

fn pattern(value: &'static OnceLock<Regex>, text: &str) -> &'static Regex {
    value.get_or_init(|| Regex::new(text).expect("codex flag pattern"))
}


fn archived_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)\bis archived\b")
}


fn missing_rollout_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"^invalid paginated history lineage for \S+: missing source rollout$")
}


fn thread_not_found_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)^thread not found:")
}


fn thread_not_found_anywhere_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)thread not found:")
}


fn no_rollout_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)\bno rollout found\b")
}


fn unconfigured_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"^This chat uses model provider .+, which is no longer configured\.")
}


fn context_overflow_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)\bran out of room in the model's context window\b")
}

const WARNING_PREFIXES: [&str; 9] = [
    "Skill descriptions were shortened to fit",
    "Exceeded skills context budget",
    "Combined user instructions use ",
    "Falling back from WebSockets to HTTPS transport.",
    "Under-development features enabled:",
    "Configured service tier ",
    "Codex could not update marketplace",
    "This session was recorded with model ",
    "`[features].multi_agent` is deprecated.",
];

fn string_field(record: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err("invalidRequest".to_string()),
    }
}

fn grok_session_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)\bunknown grok session\b")
}

fn session_then_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)\bsession\b.*\b(?:not found|does not exist|unknown)\b")
}

fn session_before_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)\b(?:not found|unknown)\b.*\bsession\b")
}

const SESSION_PROVIDERS: [&str; 11] = [
    "grok", "opencode", "antigravity", "cursor", "cline", "kimi", "devin", "copilot", "mistral", "hermes", "acp",
];

fn bool_field(record: &Map<String, Value>, field: &str) -> Result<bool, String> {
    match record.get(field) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("invalidRequest".to_string()),
    }
}

fn missing_provider_session(record: &Map<String, Value>) -> Result<Value, String> {
    let provider = string_field(record, "provider")?.ok_or_else(|| "invalidRequest".to_string())?;
    let message = string_field(record, "message")?.unwrap_or_default();
    let is_request = bool_field(record, "isRequest")?;
    let is_claude_missing = bool_field(record, "isClaudeMissing")?;
    let is_pi_missing = bool_field(record, "isPiMissing")?;
    let is_error = bool_field(record, "isError")?;
    let codex_missing = bool_field(record, "codexMissing")?;
    let missing = if is_request {
        false
    } else if provider == "claude" {
        is_claude_missing
    } else if is_pi_missing {
        true
    } else if provider == "codex" {
        codex_missing
    } else if !SESSION_PROVIDERS.contains(&provider.as_str()) || !is_error {
        false
    } else {
        grok_session_pattern().is_match(&message)
            || session_then_pattern().is_match(&message)
            || session_before_pattern().is_match(&message)
    };
    let mut out = Map::new();
    out.insert("missing".to_string(), Value::Bool(missing));
    Ok(Value::Object(out))
}

fn tool_item_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    pattern(&VALUE, r"(?i)(tool.*call|commandexecution|filechange|websearch|computeraction)")
}

fn tool_basics(record: &Map<String, Value>) -> Result<Value, String> {
    let item_type = string_field(record, "type")?.ok_or_else(|| "invalidRequest".to_string())?;
    let status = string_field(record, "status")?;
    let exit_code = match record.get("exitCode") {
        Some(Value::Number(value)) => value.as_f64(),
        Some(Value::Null) | None => None,
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let account_id = string_field(record, "accountId")?;
    let default_account = string_field(record, "defaultAccountId")?.ok_or_else(|| "invalidRequest".to_string())?;
    let failed = status.as_deref() == Some("failed")
        || status.as_deref() == Some("declined")
        || exit_code.is_some_and(|value| value != 0.0);
    let account = match &account_id {
        Some(id) if !id.is_empty() && id != &default_account => Value::String(id.clone()),
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert("failed".to_string(), Value::Bool(failed));
    out.insert("isTool".to_string(), Value::Bool(tool_item_pattern().is_match(&item_type)));
    out.insert("account".to_string(), account);
    Ok(Value::Object(out))
}

fn kind_pairs(parent: &Value, name: &str) -> Result<Vec<(String, String)>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for entry in raw {
        let pair = entry.as_array().ok_or_else(|| "invalidRequest".to_string())?;
        match (pair.first(), pair.get(1), pair.len()) {
            (Some(Value::String(key)), Some(Value::String(kind)), 2) => out.push((key.clone(), kind.clone())),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn lookup_kind(pairs: &[(String, String)], key: &str) -> Option<String> {
    pairs.iter().find(|(entry_key, _)| entry_key == key).map(|(_, kind)| kind.clone())
}

fn usage_out(kind: &str, server: Option<String>, tool: Option<String>, failed: bool) -> Value {
    let mut entry = Map::new();
    entry.insert("kind".to_string(), Value::String(kind.to_string()));
    if let Some(server) = server {
        entry.insert("server".to_string(), Value::String(server));
    }
    if let Some(tool) = tool {
        entry.insert("tool".to_string(), Value::String(tool));
    }
    entry.insert("failed".to_string(), Value::Bool(failed));
    let mut out = Map::new();
    out.insert("found".to_string(), Value::Bool(true));
    out.insert("usage".to_string(), Value::Object(entry));
    Value::Object(out)
}

type CatalogEntry = (String, String, String);

fn parse_catalog(record: &Map<String, Value>) -> Result<Vec<CatalogEntry>, String> {
    let catalog_raw = match record.get("catalog") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut catalog: Vec<CatalogEntry> = Vec::with_capacity(catalog_raw.len());
    for entry in catalog_raw {
        let row = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        catalog.push((
            string_field(row, "name")?.ok_or_else(|| "invalidRequest".to_string())?,
            string_field(row, "namespace")?.ok_or_else(|| "invalidRequest".to_string())?,
            string_field(row, "tool")?.ok_or_else(|| "invalidRequest".to_string())?,
        ));
    }
    Ok(catalog)
}

fn find_catalog(catalog: &[CatalogEntry], wanted: &str) -> Option<(String, String)> {
    catalog.iter().find(|(name, _, _)| name == wanted).map(|(_, ns, tool)| (ns.clone(), tool.clone()))
}

fn acp_catalog_entry(
    record: &Map<String, Value>,
    catalog: &[CatalogEntry],
    item_type: &str,
) -> Result<Option<(String, String)>, String> {
    if item_type != "toolCall" || string_field(record, "toolKind")?.is_none() {
        return Ok(None);
    }
    let acp_named = string_field(record, "acpNamed")?;
    let acp_server = string_field(record, "acpServer")?;
    let acp_tool = string_field(record, "acpTool")?;
    let acp_called = string_field(record, "acpCalled")?;
    Ok(match &acp_named {
        None => None,
        Some(named) if named == "openbot_tool_call" => {
            acp_called.as_ref().and_then(|called| find_catalog(catalog, called))
        }
        Some(named) => {
            let both = acp_server.as_ref().is_some_and(|v| !v.is_empty()) && acp_tool.as_ref().is_some_and(|v| !v.is_empty());
            if both {
                catalog
                    .iter()
                    .find(|(_, ns, tool)| Some(ns) == acp_server.as_ref() && Some(tool) == acp_tool.as_ref())
                    .map(|(_, ns, tool)| (ns.clone(), tool.clone()))
            } else {
                catalog
                    .iter()
                    .find(|(_, ns, tool)| format!("{ns}_{tool}") == *named)
                    .map(|(_, ns, tool)| (ns.clone(), tool.clone()))
            }
        }
    })
}

fn bridged_catalog_entry(
    record: &Map<String, Value>,
    catalog: &[CatalogEntry],
    item_type: &str,
) -> Result<Option<(String, String)>, String> {
    let bridged_name = string_field(record, "bridgedName")?;
    if bridged_name.as_ref().is_some_and(|name| !name.is_empty()) {
        return Ok(find_catalog(catalog, &bridged_name.unwrap_or_default()));
    }
    acp_catalog_entry(record, catalog, item_type)
}

fn tool_names(record: &Map<String, Value>) -> Result<Value, String> {
    let text = |name: &str| string_field(record, name);
    let item_type = text("type")?.unwrap_or_default();
    let name = text("name")?.unwrap_or_default();
    if name.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return Err("invalidRequest".to_string());
    }
    let catalog = parse_catalog(record)?;
    let bridged_name = text("bridgedName")?;

    let open_bot: Option<String> = if bridged_name.as_ref().is_some_and(|value| !value.is_empty()) {
        let wanted = bridged_name.clone().unwrap_or_default();
        wanted.strip_prefix("openbot.").map(|rest| rest.to_string())
    } else if let Some((ns, tool)) = acp_catalog_entry(record, &catalog, &item_type)? {
        if ns == "openbot" { Some(tool) } else { None }
    } else if item_type == "toolCall" {
        static OPENBOT_NAME: OnceLock<Regex> = OnceLock::new();
        let pattern = OPENBOT_NAME.get_or_init(|| Regex::new(r"^mcp__openbot__(.+)$").expect("openbot name pattern"));
        pattern.captures(&name).and_then(|groups| groups.get(1)).map(|m| m.as_str().to_string())
    } else if item_type == "mcpToolCall" && text("server")?.as_deref() != Some("openbot") {
        None
    } else if item_type == "dynamicToolCall" || item_type == "mcpToolCall" {
        text("tool")?
    } else {
        None
    };

    let bridged_entry = bridged_catalog_entry(record, &catalog, &item_type)?;
    let browser: Option<String> = if let Some((ns, tool)) = bridged_entry {
        if ns == "openbot_browser" { Some(tool) } else { None }
    } else if item_type == "toolCall" {
        static BROWSER_NAME: OnceLock<Regex> = OnceLock::new();
        let pattern =
            BROWSER_NAME.get_or_init(|| Regex::new(r"^mcp__openbot_browser__(.+)$").expect("browser name pattern"));
        pattern.captures(&name).and_then(|groups| groups.get(1)).map(|m| m.as_str().to_string())
    } else if item_type != "dynamicToolCall" || text("namespace")?.as_deref() != Some("openbot_browser") {
        None
    } else {
        text("tool")?
    };

    let mut out = Map::new();
    out.insert("openBot".to_string(), open_bot.map(Value::String).unwrap_or(Value::Null));
    out.insert("browser".to_string(), browser.map(Value::String).unwrap_or(Value::Null));
    Ok(Value::Object(out))
}

fn tool_usage_fn(record: &Map<String, Value>) -> Result<Value, String> {
    let text = |name: &str| string_field(record, name);
    let item_type = text("type")?.unwrap_or_default();
    let status = text("status")?;
    let failed = matches!(status.as_deref(), Some("failed") | Some("declined"));
    let catalog = parse_catalog(record)?;
    let root = Value::Object(record.clone());
    let codex_kinds = kind_pairs(&root, "codexKinds")?;
    let claude_kinds = kind_pairs(&root, "claudeKinds")?;
    let acp_kinds = kind_pairs(&root, "acpKinds")?;

    let bridged_entry = bridged_catalog_entry(record, &catalog, &item_type)?;
    if let Some((ns, tool)) = bridged_entry {
        return Ok(usage_out("mcp", Some(ns), Some(tool), failed));
    }
    if let Some(kind) = lookup_kind(&codex_kinds, &item_type) {
        return Ok(usage_out(&kind, None, None, failed));
    }
    let server = text("server")?;
    let tool = text("tool")?;
    if item_type == "mcpToolCall" {
        return Ok(usage_out(
            "mcp",
            server.filter(|v| !v.is_empty()),
            tool.filter(|v| !v.is_empty()),
            failed,
        ));
    }
    if item_type == "dynamicToolCall" {
        let namespace = text("namespace")?;
        return match namespace.filter(|v| !v.is_empty()) {
            Some(ns) => Ok(usage_out("mcp", Some(ns), tool.filter(|v| !v.is_empty()), failed)),
            None => Ok(usage_out("other", None, None, failed)),
        };
    }
    if item_type != "toolCall" {
        let mut out = Map::new();
        out.insert("found".to_string(), Value::Bool(false));
        return Ok(Value::Object(out));
    }
    if let Some(acp_kind) = text("toolKind")? {
        let kind = lookup_kind(&acp_kinds, &acp_kind).unwrap_or_else(|| "other".to_string());
        return Ok(usage_out(&kind, None, None, failed));
    }
    let name = text("name")?.unwrap_or_default();
    if let Some(kind) = lookup_kind(&claude_kinds, &name) {
        return Ok(usage_out(&kind, None, None, failed));
    }
    static MCP_NAME: OnceLock<Regex> = OnceLock::new();
    let pattern = MCP_NAME.get_or_init(|| Regex::new(r"^mcp__(.+?)__(.+)$").expect("mcp name pattern"));
    let captures = pattern.captures(&name);
    match captures {
        Some(groups) => {
            let first = groups.get(1).map(|m| m.as_str().to_string());
            let second = groups.get(2).map(|m| m.as_str().to_string());
            match (first, second) {
                (Some(_server_name), Some(tool_name)) if tool_name.contains("__") => {
                    Ok(usage_out("mcp", None, None, failed))
                }
                (Some(server_name), Some(tool_name)) => Ok(usage_out("mcp", Some(server_name), Some(tool_name), failed)),
                _ => Ok(usage_out("other", None, None, failed)),
            }
        }
        None => Ok(usage_out("other", None, None, failed)),
    }
}

fn recipient_ids(value: Option<&Value>, id_limit: usize, recipient_limit: usize) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| !id.is_empty() && id.encode_utf16().count() <= id_limit)
        .take(recipient_limit)
        .map(Value::from)
        .collect()
}

fn trace_detail(record: &Map<String, Value>) -> Result<Value, String> {
    let command = string_field(record, "command")?;
    let send_message = bool_field(record, "sendMessage")?;
    let parse_failed = bool_field(record, "parseFailed")?;
    let id_limit = match record.get("idLimit") {
        Some(Value::Number(value)) => value.as_u64().ok_or_else(|| "invalidRequest".to_string())? as usize,
        _ => return Err("invalidRequest".to_string()),
    };
    let recipient_limit = match record.get("recipientLimit") {
        Some(Value::Number(value)) => value.as_u64().ok_or_else(|| "invalidRequest".to_string())? as usize,
        _ => return Err("invalidRequest".to_string()),
    };
    let recipients = if send_message && !parse_failed {
        recipient_ids(record.get("recipients"), id_limit, recipient_limit)
    } else {
        Vec::new()
    };
    let mut out = Map::new();
    out.insert("command".to_string(), command.map(Value::String).unwrap_or(Value::Null));
    out.insert(
        "recipients".to_string(),
        if recipients.is_empty() {
            Value::Null
        } else {
            Value::Array(recipients)
        },
    );
    Ok(Value::Object(out))
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn contains_ci(text: &str, needle: &str) -> bool {
    text.to_lowercase().contains(&needle.to_lowercase())
}

fn word_ci(text: &str, needle: &str) -> bool {
    let lowered = text.to_lowercase();
    let needle_lower = needle.to_lowercase();
    let mut from = 0usize;
    while let Some(found) = lowered[from..].find(&needle_lower) {
        let start = from + found;
        let end = start + needle_lower.len();
        let before_ok = lowered[..start].chars().last().is_none_or(|ch| !is_word_char(ch));
        let after_ok = lowered[end..].chars().next().is_none_or(|ch| !is_word_char(ch));
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

fn word_pair_ci(text: &str, first: &str, second: &str) -> bool {
    let lowered = text.to_lowercase();
    let first_lower = first.to_lowercase();
    let second_lower = second.to_lowercase();
    let mut from = 0usize;
    while let Some(found) = lowered[from..].find(&first_lower) {
        let start = from + found;
        let before_ok = lowered[..start].chars().last().is_none_or(|ch| !is_word_char(ch));
        let after_first = start + first_lower.len();
        if before_ok
            && let Some(second_at) = lowered[after_first..].find(&second_lower)
        {
            let second_start = after_first + second_at;
            let second_end = second_start + second_lower.len();
            let after_ok = lowered[second_end..].chars().next().is_none_or(|ch| !is_word_char(ch));
            if after_ok {
                return true;
            }
        }
        from = start + 1;
    }
    false
}

fn digits_after_ci(text: &str, prefix: &str) -> Vec<usize> {
    let lowered = text.to_lowercase();
    let prefix_lower = prefix.to_lowercase();
    let mut ends = Vec::new();
    let mut from = 0usize;
    while let Some(found) = lowered[from..].find(&prefix_lower) {
        let digits_start = from + found + prefix_lower.len();
        let mut cursor = digits_start;
        while lowered[cursor..].chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
            cursor += 1;
        }
        if cursor > digits_start {
            ends.push(cursor);
        }
        from = digits_start.max(from + found + 1);
    }
    ends
}

fn bare_bad_request(message: &str) -> bool {
    let trimmed = message.trim();
    let rest = match trimmed.find("400 Bad Request:") {
        Some(at) => {
            if trimmed[..at].contains('{') {
                return false;
            }
            let after = &trimmed[at + "400 Bad Request:".len()..];
            after.trim_start()
        }
        None => trimmed,
    };
    let Some(rest) = rest.strip_prefix('{') else {
        return false;
    };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix("\"detail\"") else {
        return false;
    };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix(':') else {
        return false;
    };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix("\"Bad Request\"") else {
        return false;
    };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix('}') else {
        return false;
    };
    let trimmed_rest = rest.trim();
    trimmed_rest.is_empty()
        || trimmed_rest.starts_with(", url:")
}

fn refused_fields_all(request: &Map<String, Value>) -> Result<Value, String> {
    let provider = request.get("provider").and_then(Value::as_str).unwrap_or("");
    let signals = message_classifiers(request)?
        .as_object()
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let flag = |key: &str| signals.get(key) == Some(&Value::Bool(true));
    let diagnostics = request
        .get("diagnostics")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let dflag = |key: &str| diagnostics.get(key) == Some(&Value::Bool(true));
    let mut fields = Map::new();
    fields.insert("provider".to_string(), Value::String(provider.to_string()));
    fields.insert(
        "imageLimitRepeated".to_string(),
        Value::Bool(request.get("imageLimitRepeated") == Some(&Value::Bool(true))),
    );
    fields.insert("foreign".to_string(), Value::Bool(flag("foreignReasoning")));
    fields.insert("blankHistory".to_string(), Value::Bool(flag("blankHistory")));
    fields.insert("codexUnstored".to_string(), Value::Bool(flag("unstoredItem")));
    fields.insert("codexBare".to_string(), Value::Bool(flag("bareBadRequest")));
    fields.insert("codexAudio".to_string(), Value::Bool(flag("refusedAudio")));
    fields.insert("imageTooSmall".to_string(), Value::Bool(dflag("imageTooSmall")));
    fields.insert("imageTooLarge".to_string(), Value::Bool(dflag("imageTooLarge")));
    fields.insert("imageCount".to_string(), Value::Bool(dflag("imageCount")));
    fields.insert(
        "imageUnreadable".to_string(),
        Value::Bool(dflag("imageUnreadable") || flag("unsendableMedia")),
    );
    fields.insert("bodyLimit".to_string(), Value::Bool(dflag("bodyLimit")));
    fields.insert("opencodeUnreadable".to_string(), Value::Bool(dflag("opencodeUnreadable")));
    fields.insert("turnLimit".to_string(), Value::Bool(flag("sessionTurnLimit")));
    fields.insert("rejectedOpenCode".to_string(), Value::Bool(flag("rejectedOpenCode")));
    fields.insert(
        "refusedOpenCodeInput".to_string(),
        Value::Bool(flag("refusedOpenCodeInput")),
    );
    fields.insert("rejectedAntigravity".to_string(), Value::Bool(dflag("rejectedAntigravity")));
    fields.insert(
        "antigravityHistory".to_string(),
        Value::Bool(flag("clearedAntigravity") || dflag("antigravityHistory") || flag("unsignedThinking")),
    );
    fields.insert("stuckAcp".to_string(), Value::Bool(flag("stuckAcp")));
    fields.insert("failedCompaction".to_string(), Value::Bool(flag("failedCompaction")));
    fields.insert("museMcp".to_string(), Value::Bool(flag("museFault")));
    fields.insert(
        "missingClaude".to_string(),
        Value::Bool(provider == "claude" && dflag("missingClaude")),
    );
    fields.insert("missingOpenCode".to_string(), Value::Bool(flag("missingOpenCodeSession")));
    fields.insert("claudeOverflow".to_string(), Value::Bool(dflag("claudeOverflow")));
    fields.insert("piOverflow".to_string(), Value::Bool(dflag("piOverflow")));
    Ok(Value::Object(fields))
}

fn message_classifiers(request: &Map<String, Value>) -> Result<Value, String> {
    let provider = request.get("provider").and_then(Value::as_str).unwrap_or("");
    let message = request.get("message").and_then(Value::as_str).unwrap_or("");
    let lowered = message.to_lowercase();
    let foreign = word_pair_ci(message, "encrypted_content", "not issued to this caller")
        || message.contains("invalid_encrypted_content")
        || word_pair_ci(message, "encrypted content", "could not be verified")
        || word_pair_ci(message, "encrypted content", "could not be decrypted")
        || word_pair_ci(message, "encrypted_content", "could not be verified")
        || word_pair_ci(message, "encrypted_content", "could not be decrypted")
        || contains_ci(message, "could not decrypt the provided encrypted_content");
    let blank_history = contains_ci(message, "text content blocks must contain non-whitespace text")
        || contains_ci(message, "text content blocks must be non-empty");
    let unstored = provider == "codex"
        && (contains_ci(message, "Items are not persisted when store is set to false")
            || contains_ci(message, "Items are not persisted when `store` is set to false"));
    let refused_audio = provider == "codex"
        && (word_pair_ci(message, "Audio input is not", "available")
            || word_pair_ci(message, "Audio input is not", "supported"));
    let rejected_opencode = provider == "opencode"
        && (word_ci(message, "the request contains invalid parameters")
            || word_ci(message, "Internal error: Invalid request parameters")
            || contains_ci(message, "Upstream request failed: [invalid_request] the request is invalid")
            || digits_after_ci(message, "messages.").iter().any(|end| {
                lowered[*end..].starts_with(".output_config")
            })
            || digits_after_ci(message, "messages.").iter().any(|end| {
                let rest = &lowered[*end..];
                rest.starts_with(".tool.content.str") || rest.starts_with(".user.content.str")
            })
            || contains_ci(message, "Upstream request failed: [invalid_request_error] Input should be a valid string")
            || contains_ci(message, "Upstream request failed: invalid_request_error Input should be a valid string"));
    let refused_opencode_input = provider == "opencode"
        && {
            let trimmed_end = message.trim_end();
            contains_ci(trimmed_end, "Internal error: Invalid input")
                && lowered.ends_with("internal error: invalid input")
        };
    let cleared_antigravity = provider == "antigravity"
        && (word_ci(message, "no renderable messages")
            || word_ci(message, "all steps in trajectory are cleared"));
    let unsigned_thinking = provider == "antigravity"
        && digits_after_ci(message, "messages.").iter().any(|end| {
            let Some(rest) = lowered[*end..].strip_prefix(".content.") else {
                return false;
            };
            let digits: usize = rest.chars().take_while(|ch| ch.is_ascii_digit()).count();
            if digits == 0 {
                return false;
            }
            let tail = &rest[digits..];
            tail.starts_with(".thinking.signature: field required")
                || tail.starts_with(": invalid `signature` in `thinking` block")
                || (tail.starts_with(": ")
                    && tail.contains("thinking")
                    && tail.contains("cannot be modified"))
        });
    let stuck_acp = (provider == "mistral" || provider == "acp")
        && contains_ci(message, "A turn is already running");
    let failed_compaction = provider == "opencode"
        && (contains_ci(message, "Compaction summary did not match the required template")
            || contains_ci(message, "Compaction produced no summary")
            || contains_ci(message, "Compaction summary reached the output token limit"));
    let unsendable_media = provider == "opencode"
        && (contains_ci(message, "Media strings must be base64")
            || contains_ci(message, "Local file references must be read with Media.file")
            || contains_ci(message, "Image could not be decoded"));
    let muse_fault = provider == "muse" && word_ci(message, "MCP startup audit failed");
    let missing_opencode_session = provider == "opencode"
        && contains_ci(message, "Invalid params: session not found: ")
        && message
            .to_lowercase()
            .split("invalid params: session not found: ")
            .nth(1)
            .is_some_and(|rest| !rest.is_empty());
    let session_turn_limit = contains_ci(message, "session_turn_limit_exceeded")
        || {
            let lowered_text = lowered.clone();
            let mut from = 0usize;
            let mut found = false;
            while let Some(at) = lowered_text[from..].find("has reached ") {
                let digits_start = from + at + "has reached ".len();
                let mut cursor = digits_start;
                while lowered_text[cursor..].chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
                    cursor += 1;
                }
                if cursor > digits_start && lowered_text[cursor..].starts_with(" model turns") {
                    found = true;
                    break;
                }
                from = digits_start.max(from + at + 1);
            }
            found
        };
    let unread_body = contains_ci(message, "failed to read request body") && contains_ci(message, "400");
    let mut result = Map::new();
    result.insert("foreignReasoning".to_string(), Value::Bool(foreign));
    result.insert("blankHistory".to_string(), Value::Bool(blank_history));
    result.insert("unstoredItem".to_string(), Value::Bool(unstored));
    result.insert("bareBadRequest".to_string(), Value::Bool(provider == "codex" && bare_bad_request(message)));
    result.insert("refusedAudio".to_string(), Value::Bool(refused_audio));
    result.insert("rejectedOpenCode".to_string(), Value::Bool(rejected_opencode));
    result.insert("refusedOpenCodeInput".to_string(), Value::Bool(refused_opencode_input));
    result.insert("clearedAntigravity".to_string(), Value::Bool(cleared_antigravity));
    result.insert("unsignedThinking".to_string(), Value::Bool(unsigned_thinking));
    result.insert("stuckAcp".to_string(), Value::Bool(stuck_acp));
    result.insert("failedCompaction".to_string(), Value::Bool(failed_compaction));
    result.insert("unsendableMedia".to_string(), Value::Bool(unsendable_media));
    result.insert("museFault".to_string(), Value::Bool(muse_fault));
    result.insert("missingOpenCodeSession".to_string(), Value::Bool(missing_opencode_session));
    result.insert("sessionTurnLimit".to_string(), Value::Bool(session_turn_limit));
    result.insert("unreadBody".to_string(), Value::Bool(unread_body));
    Ok(Value::Object(result))
}

fn progress_result(code: &str, skill: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("code".to_string(), Value::String(code.to_string()));
    result.insert(
        "skill".to_string(),
        skill.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn opt_string_field(record: &Map<String, Value>, name: &str) -> Result<Option<String>, String> {
    match record.get(name) {
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err("invalidRequest".to_string()),
    }
}

fn tool_progress(record: &Map<String, Value>) -> Result<Value, String> {
    let is_tool_item = bool_field(record, "isToolItem")?;
    if !is_tool_item {
        return progress_result("none", None);
    }
    let completed = bool_field(record, "completed")?;
    let status = opt_string_field(record, "status")?;
    if completed && status.as_deref() == Some("failed") {
        return progress_result("failed", None);
    }
    let descriptor = string_field(record, "descriptor")?.unwrap_or_default();
    let server_computer = bool_field(record, "serverComputerUse")?;
    let computer_name = string_field(record, "computerUseName")?.unwrap_or_default();
    if server_computer || descriptor.contains(&computer_name) {
        return progress_result(if completed { "computerDeciding" } else { "computerActing" }, None);
    }
    let open_bot = opt_string_field(record, "openBot")?;
    match open_bot.as_deref() {
        Some("search_memories") | Some("list_memories") => {
            return progress_result(if completed { "none" } else { "memoriesSearching" }, None);
        }
        Some("history_search") | Some("history_read") => {
            return progress_result(if completed { "none" } else { "chatsSearching" }, None);
        }
        Some("remember") | Some("forget_memory") | Some("set_memory_inclusion") => {
            return progress_result(if completed { "resultProgress" } else { "memoriesUpdating" }, None);
        }
        Some("dashboard") => {
            return progress_result(if completed { "resultProgress" } else { "dashboardUpdating" }, None);
        }
        Some("set_backdrop") => {
            return progress_result(if completed { "resultProgress" } else { "backdropSetting" }, None);
        }
        Some("read_local_skill") => {
            return progress_result(if completed { "resultProgress" } else { "skillReading" }, None);
        }
        Some("send_feedback") => {
            return progress_result(if completed { "resultProgress" } else { "feedbackSending" }, None);
        }
        Some("withdraw_feedback") => {
            return progress_result(if completed { "resultProgress" } else { "feedbackWithdrawing" }, None);
        }
        _ => {}
    }
    let skill = opt_string_field(record, "skill")?;
    if let Some(skill_name) = skill
        && !skill_name.is_empty()
    {
        return progress_result(if completed { "resultProgress" } else { "skillUsing" }, Some(skill_name));
    }
    if descriptor.contains("capture_screen") {
        return progress_result(
            if completed { "screenCaptureReviewing" } else { "screenCaptureProgress" },
            None,
        );
    }
    let browser = opt_string_field(record, "browser")?;
    if browser.is_some() {
        return progress_result(if completed { "browserReviewing" } else { "browserProgress" }, None);
    }
    let description = opt_string_field(record, "description")?;
    if let Some(text) = description
        && !text.is_empty()
    {
        return progress_result("description", None);
    }
    let label = opt_string_field(record, "label")?;
    if let Some(text) = label
        && !text.is_empty()
    {
        return progress_result("label", None);
    }
    let any_of = |words: &[&str]| words.iter().any(|word| descriptor.contains(word));
    if any_of(&["search", "browser", "fetch", "navigate", "open_url", "web"]) {
        return progress_result(if completed { "sourcesReviewing" } else { "sourcesSearching" }, None);
    }
    if any_of(&["read", "find", "list", "get", "inspect", "snapshot"]) {
        return progress_result(
            if completed { "informationReviewing" } else { "informationGathering" },
            None,
        );
    }
    if any_of(&["test", "check", "lint", "build", "verify"]) {
        return progress_result(if completed { "workReviewing" } else { "workChecking" }, None);
    }
    if any_of(&["write", "edit", "patch", "create", "update", "delete", "move", "filechange"]) {
        return progress_result(if completed { "changesReviewing" } else { "changesMaking" }, None);
    }
    if any_of(&["agent", "delegate", "message", "send"]) {
        return progress_result(
            if completed { "agentResponseReviewing" } else { "agentCoordinating" },
            None,
        );
    }
    if !completed && bool_field(record, "isShell")? {
        return progress_result("commandRunningUnnamed", None);
    }
    progress_result(if completed { "resultProgress" } else { "toolStepWorking" }, None)
}

fn refused_session(record: &Map<String, Value>) -> Result<Value, String> {
    let flag = |name: &str| bool_field(record, name).unwrap_or(false);
    let provider = opt_string_field(record, "provider")?.unwrap_or_default();
    let repeated = flag("imageLimitRepeated");
    let code = if flag("foreign") {
        "foreignReasoning"
    } else if flag("blankHistory") {
        "blankHistoryText"
    } else if flag("codexUnstored") {
        "codexHistoryItemMissing"
    } else if flag("codexBare") {
        "codexRequestRefused"
    } else if flag("codexAudio") {
        "codexAudioRefused"
    } else if flag("imageTooSmall") {
        "imageTooSmall"
    } else if flag("imageTooLarge") {
        "imageTooLarge"
    } else if flag("imageCount") {
        if repeated { "imageCountRepeated" } else { "imageCount" }
    } else if flag("imageUnreadable") {
        "imageUnreadable"
    } else if flag("bodyLimit") {
        "requestTooLarge"
    } else if provider == "opencode" && flag("opencodeUnreadable") {
        "opencodeUnreadableContent"
    } else if flag("turnLimit") {
        "sessionTurnLimit"
    } else if flag("rejectedOpenCode") {
        "opencodeSessionRejected"
    } else if flag("refusedOpenCodeInput") {
        "opencodeInputRefused"
    } else if flag("rejectedAntigravity") {
        "antigravitySessionRejected"
    } else if flag("antigravityHistory") {
        "antigravityHistoryUnreadable"
    } else if flag("stuckAcp") {
        "acpTurnStuck"
    } else if flag("failedCompaction") {
        "openCodeCompaction"
    } else if flag("museMcp") {
        "museMcpStartupFault"
    } else if flag("missingClaude") {
        "claudeSessionMissing"
    } else if flag("missingOpenCode") {
        "opencodeSessionMissing"
    } else if flag("claudeOverflow") {
        "claudeContextFull"
    } else if flag("piOverflow") {
        "requestTooLarge"
    } else {
        ""
    };
    let mut result = Map::new();
    result.insert("code".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn browser_progress(record: &Map<String, Value>) -> Result<Value, String> {
    let tool = string_field(record, "tool")?.unwrap_or_default();
    let code = match tool.as_str() {
        "open" | "navigate" => "opening",
        "snapshot" | "screenshot" | "status" | "list_tabs" | "wait_for" => "reading",
        "click" => "clicking",
        "type" | "fill_fields" | "press" => "typing",
        "request_near_payment" => "paying",
        _ => "acting",
    };
    value_result(Value::String(code.to_string()))
}

fn dynamic_tool_call(record: &Map<String, Value>) -> Result<Value, String> {
    let Some(value) = record.get("value").and_then(Value::as_object) else {
        return value_result(Value::Bool(false));
    };
    let string_ok = |key: &str| value.get(key).is_some_and(Value::is_string);
    let namespace_ok = matches!(value.get("namespace"), Some(Value::String(_)) | Some(Value::Null));
    let result = string_ok("threadId")
        && string_ok("turnId")
        && string_ok("callId")
        && namespace_ok
        && string_ok("tool")
        && value.contains_key("arguments");
    value_result(Value::Bool(result))
}

fn reported_error(record: &Map<String, Value>) -> Result<Value, String> {
    let part = string_field(record, "part")?.unwrap_or_default();
    let limit = record
        .get("limit")
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let error_text = string_field(record, "errorText")?;
    let length = part.encode_utf16().count() as f64;
    let result = if length <= limit || !part.starts_with('{') {
        part
    } else {
        match error_text {
            Some(text) if !text.is_empty() => text,
            _ => part,
        }
    };
    value_result(Value::String(result))
}

fn result_parts_inner(value: &Value, keys: &[String], depth: usize) -> Vec<String> {
    if depth > 4 {
        return Vec::new();
    }
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Vec::new()
            } else {
                vec![trimmed.to_string()]
            }
        }
        Value::Array(items) => items.iter().flat_map(|item| result_parts_inner(item, keys, depth + 1)).collect(),
        Value::Object(record) => {
            for key in keys {
                if let Some(inner) = record.get(key) {
                    let parts = result_parts_inner(inner, keys, depth + 1);
                    if !parts.is_empty() {
                        return parts;
                    }
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn result_parts_op(record: &Map<String, Value>) -> Result<Value, String> {
    let value = record.get("value").cloned().unwrap_or(Value::Null);
    let keys: Vec<String> = record
        .get("keys")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let parts = result_parts_inner(&value, &keys, 0);
    value_result(Value::String(Value::Array(parts.into_iter().map(Value::String).collect()).to_string()))
}

fn to_thread_item_op(record: &Map<String, Value>) -> Result<Value, String> {
    let Some(value_record) = record.get("value").and_then(Value::as_object) else {
        return value_result(Value::String(String::new()));
    };
    let item_type = value_record.get("type").and_then(Value::as_str).unwrap_or("");
    if item_type == "reasoning" {
        let mut item = serde_json::json!({
            "type": "agentMessage",
            "phase": "commentary",
            "text": record.get("reasoningText").and_then(Value::as_str).unwrap_or(""),
        });
        if let Some(id) = value_record.get("id").and_then(Value::as_str)
            && let Some(map) = item.as_object_mut()
        {
            map.insert("id".to_string(), Value::String(id.to_string()));
        }
        return value_result(Value::String(item.to_string()));
    }
    if item_type.is_empty() {
        return value_result(Value::String(String::new()));
    }
    value_result(Value::String(Value::Object(value_record.clone()).to_string()))
}

fn tool_evidence_op(record: &Map<String, Value>) -> Result<Value, String> {
    use sha2::Digest;
    let payload = string_field(record, "json")?.unwrap_or_default();
    let digest = sha2::Sha256::digest(payload.as_bytes());
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut encoded = String::new();
    for chunk in digest.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (first << 16) | (second << 8) | third;
        encoded.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        encoded.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            encoded.push(ALPHABET[(triple >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            encoded.push(ALPHABET[triple as usize & 63] as char);
        }
    }
    value_result(Value::String(encoded))
}

fn tool_item_shape_op(record: &Map<String, Value>) -> Result<Value, String> {
    let mut shape = serde_json::Map::new();
    for key in ["type", "status", "server", "tool", "namespace", "toolKind", "name", "bridgedName", "acpNamed", "acpServer", "acpTool", "acpCalled"] {
        shape.insert(key.to_string(), record.get(key).cloned().unwrap_or(Value::Null));
    }
    shape.insert("catalog".to_string(), record.get("catalog").cloned().unwrap_or(Value::Null));
    shape.insert("codexKinds".to_string(), record.get("codexKinds").cloned().unwrap_or(Value::Null));
    shape.insert("claudeKinds".to_string(), record.get("claudeKinds").cloned().unwrap_or(Value::Null));
    shape.insert("acpKinds".to_string(), record.get("acpKinds").cloned().unwrap_or(Value::Null));
    record.get("type");
    value_result(Value::String(Value::Object(shape).to_string()))
}

fn ti_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn ti_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn ti_op_codex_unconfigured(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let data_type = record.get("dataType").and_then(Value::as_str).unwrap_or("");
    let message = ti_text(&record, "message");
    let matched = data_type == "modelProviderNotConfigured"
        || (message.starts_with("This chat uses model provider ")
            && message.contains(", which is no longer configured."));
    ti_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn ti_op_antigravity_match(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = ti_text(&record, "provider") == "antigravity"
        && record.get("matches") == Some(&Value::Bool(true));
    ti_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn ti_op_is_claude_context_overflow(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = ti_text(&record, "provider") == "claude"
        && (ti_text(&record, "message").starts_with("Prompt is too long")
            || ti_text(&record, "classify") == "context_too_long");
    ti_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn ti_op_is_pi_context_overflow(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = (ti_text(&record, "provider") == "pi" || record.get("isKeyOnly") == Some(&Value::Bool(true)))
        && (ti_text(&record, "classify") == "context_too_long"
            || record.get("unreadBody") == Some(&Value::Bool(true)));
    ti_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn ti_op_may_not_fit_window(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(64_000);
    let matched = match record.get("contextWindow") {
        Some(Value::Number(number)) => number.as_i64().is_some_and(|window| window < limit),
        _ => record.get("localServer") == Some(&Value::Bool(true)),
    };
    ti_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn ti_op_opencode_compaction_failure(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let key = if record.get("mayNotFit") == Some(&Value::Bool(true)) {
        "smallText"
    } else {
        "failedText"
    };
    ti_string_result(ti_text(&record, key))
}

fn ti_op_acp_bridged_tool(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let catalog = record.get("catalog").and_then(Value::as_array).cloned().unwrap_or_default();
    let find_entry = |predicate: &dyn Fn(&Map<String, Value>) -> bool| -> Option<Value> {
        catalog
            .iter()
            .filter_map(Value::as_object)
            .find(|entry| predicate(entry))
            .cloned()
            .map(Value::Object)
    };
    let server = record.get("server").and_then(Value::as_str).unwrap_or("");
    let tool = record.get("tool").and_then(Value::as_str).unwrap_or("");
    let title_name = record.get("titleName").and_then(Value::as_str).unwrap_or("");
    let named = if !server.is_empty() && !tool.is_empty() {
        format!("{}_{}", server, tool)
    } else {
        title_name.to_string()
    };
    if named.is_empty() {
        return ti_string_result("null".to_string());
    }
    if named == "openbot_tool_call" {
        let qualified = record.get("qualifiedCalled").and_then(Value::as_str).unwrap_or("");
        if qualified.is_empty() {
            return ti_string_result("null".to_string());
        }
        return match find_entry(&|entry| ti_text(entry, "name") == qualified) {
            Some(entry) => ti_string_result(entry.to_string()),
            None => ti_string_result("null".to_string()),
        };
    }
    let found = if !server.is_empty() && !tool.is_empty() {
        find_entry(&|entry| ti_text(entry, "namespace") == server && ti_text(entry, "tool") == tool)
    } else {
        find_entry(&|entry| format!("{}_{}", ti_text(entry, "namespace"), ti_text(entry, "tool")) == named)
    };
    match found {
        Some(entry) => ti_string_result(entry.to_string()),
        None => ti_string_result("null".to_string()),
    }
}

fn ti_op_bridged_tool(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let catalog = record.get("catalog").and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(name) = record.get("bridgedName").and_then(Value::as_str) {
        let found = catalog.iter().find(|entry| {
            entry.as_object().and_then(|record| record.get("name")).and_then(Value::as_str) == Some(name)
        });
        return match found {
            Some(entry) => ti_string_result(entry.to_string()),
            None => ti_string_result("null".to_string()),
        };
    }
    match record.get("acpJson").and_then(Value::as_str) {
        Some(text) if text != "null" => ti_string_result(text.to_string()),
        _ => ti_string_result("null".to_string()),
    }
}

fn ti_op_message_recipients(request: &Value) -> Result<Value, String> {
    let identifier_limit = request.get("identifierLimit").and_then(Value::as_i64).unwrap_or(128);
    let recipients_limit = request.get("recipientsLimit").and_then(Value::as_i64).unwrap_or(0);
    let values = recipient_ids(
        request.get("value"),
        identifier_limit.max(0) as usize,
        recipients_limit.max(0) as usize,
    );
    ti_string_result(Value::Array(values).to_string())
}

fn ti_op_is_shell_command(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = record.get("usageKind").and_then(Value::as_str) == Some("command")
        || matches!(record.get("dynamicTool").and_then(Value::as_str), Some("bash") | Some("powershell"));
    ti_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn js_cut(text: &str, limit: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find_map(|(index, ch)| {
        units += ch.len_utf16();
        (units > limit).then_some(index)
    });
    &text[..end.unwrap_or(text.len())]
}

fn js_cut_start(text: &str, limit: usize) -> &str {
    let mut units = 0;
    let start = text.char_indices().rev().find_map(|(index, ch)| {
        units += ch.len_utf16();
        (units > limit).then_some(index + ch.len_utf8())
    });
    &text[start.unwrap_or(0)..]
}

fn ti_op_bounded_result_text(request: &Value) -> Result<Value, String> {
    let window = request.get("redactedWindow").and_then(Value::as_str).unwrap_or("");
    let text = js_trim(window);
    let limit = request.get("limit").and_then(Value::as_u64).unwrap_or(0) as usize;
    if text.is_empty() {
        return Ok(serde_json::json!({ "value": null }));
    }
    if text.encode_utf16().count() <= limit {
        return ti_string_result(text.to_string());
    }
    let keep = limit.saturating_sub(1);
    ti_string_result(if request.get("tail") == Some(&Value::Bool(true)) {
        format!("\u{2026}{}", js_cut_start(text, keep))
    } else {
        format!("{}\u{2026}", js_cut(text, keep))
    })
}

fn ti_op_tool_call_name(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if let Some(bridged) = record.get("bridged").and_then(Value::as_str) {
        return ti_string_result(bridged.to_string());
    }
    let server = record.get("usageServer").and_then(Value::as_str).unwrap_or("");
    let tool = record.get("usageTool").and_then(Value::as_str).unwrap_or("");
    if !server.is_empty() && !tool.is_empty() {
        return ti_string_result(format!("{}.{}", server, tool));
    }
    match record
        .get("tool")
        .and_then(Value::as_str)
        .or_else(|| record.get("name").and_then(Value::as_str))
    {
        Some(text) => ti_string_result(text.to_string()),
        None => ti_string_result("null".to_string()),
    }
}

fn ti_op_tool_activity(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("isToolItem") != Some(&Value::Bool(true)) {
        return ti_string_result("null".to_string());
    }
    if record.get("completed") == Some(&Value::Bool(true)) {
        return ti_string_result("reviewing".to_string());
    }
    if record.get("browserTool") == Some(&Value::Bool(true)) {
        return ti_string_result("browsing".to_string());
    }
    let open_bot = record.get("openBotTool").and_then(Value::as_str).unwrap_or("");
    if open_bot == "send_message" {
        return ti_string_result("delegating".to_string());
    }
    if open_bot == "web_search" {
        return ti_string_result("searching".to_string());
    }
    let reading: Vec<String> = match record.get("readingTools") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    if reading.contains(&open_bot.to_string()) {
        return ti_string_result("reading".to_string());
    }
    let kind = record.get("usageKind").and_then(Value::as_str).unwrap_or("other");
    let activities = record.get("activities").and_then(Value::as_object).cloned().unwrap_or_default();
    match activities.get(kind).and_then(Value::as_str) {
        Some(activity) => ti_string_result(activity.to_string()),
        None => ti_string_result("null".to_string()),
    }
}


fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn qualified_attempt(text: &str) -> Option<String> {
    let allowed = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-');
    for (index, _) in text.match_indices("__") {
        let prefix = &text[..index];
        let suffix = &text[index + 2..];
        if !prefix.is_empty()
            && !suffix.is_empty()
            && prefix.chars().all(allowed)
            && suffix.chars().all(allowed)
        {
            return Some(format!("{}.{}", prefix, suffix));
        }
    }
    None
}

fn qualified_tool_name(text: &str) -> String {
    let trimmed = js_trim(text);
    if let Some(stripped) = trimmed.strip_prefix("mcp__")
        && let Some(qualified) = qualified_attempt(stripped)
    {
        return qualified;
    }
    qualified_attempt(trimmed).unwrap_or_else(|| trimmed.to_string())
}

fn ti_op_acp_bridged_from_item(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let item = record.get("item").and_then(Value::as_object).cloned().unwrap_or_default();
    let text_of = |entry: &Map<String, Value>, key: &str| {
        entry.get(key).and_then(Value::as_str).map(str::to_string)
    };
    if text_of(&item, "type").as_deref() != Some("toolCall") || text_of(&item, "toolKind").is_none() {
        return ti_string_result("null".to_string());
    }
    let args = item.get("arguments").and_then(Value::as_object).cloned().unwrap_or_default();
    let server = text_of(&args, "ServerName").unwrap_or_default();
    let tool = text_of(&args, "ToolName").unwrap_or_default();
    static ACP_TITLE: OnceLock<Regex> = OnceLock::new();
    let title_pattern = ACP_TITLE.get_or_init(|| Regex::new(r"^Run mcp_(.+?)\??$").expect("acp title pattern"));
    let title_name = title_pattern
        .captures(&text_of(&item, "name").unwrap_or_default())
        .and_then(|groups| groups.get(1))
        .map(|group| group.as_str().to_string())
        .unwrap_or_default();
    let named = if !server.is_empty() && !tool.is_empty() {
        format!("{}_{}", server, tool)
    } else {
        title_name.clone()
    };
    if named.is_empty() {
        return ti_string_result("null".to_string());
    }
    let called = if named == "openbot_tool_call" {
        let input: Map<String, Value> = if !server.is_empty() && !tool.is_empty() {
            args.get("Arguments").and_then(Value::as_object).cloned().unwrap_or_default()
        } else {
            args.clone()
        };
        text_of(&input, "name")
            .or_else(|| text_of(&input, "tool"))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let qualified = if called.is_empty() {
        String::new()
    } else {
        qualified_tool_name(&called)
    };
    let mut inner = Map::new();
    inner.insert("server".to_string(), Value::String(server));
    inner.insert("tool".to_string(), Value::String(tool));
    inner.insert("titleName".to_string(), Value::String(title_name));
    inner.insert("qualifiedCalled".to_string(), Value::String(qualified));
    inner.insert("catalog".to_string(), record.get("catalog").cloned().unwrap_or(Value::Null));
    ti_op_acp_bridged_tool(&Value::Object(inner))
}

pub fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("isCodexUnconfiguredThreadProvider") {
        return ti_op_codex_unconfigured(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("antigravityMatch") {
        return ti_op_antigravity_match(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("isClaudeContextOverflow") {
        return ti_op_is_claude_context_overflow(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("isPiContextOverflow") {
        return ti_op_is_pi_context_overflow(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("mayNotFitWindow") {
        return ti_op_may_not_fit_window(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("openCodeCompactionFailure") {
        return ti_op_opencode_compaction_failure(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("acpBridgedToolFromItem") {
        return ti_op_acp_bridged_from_item(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("acpBridgedTool") {
        return ti_op_acp_bridged_tool(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("bridgedTool") {
        return ti_op_bridged_tool(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("messageRecipients") {
        return ti_op_message_recipients(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("isShellCommand") {
        return ti_op_is_shell_command(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("boundedResultText") {
        return ti_op_bounded_result_text(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("toolCallName") {
        return ti_op_tool_call_name(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("toolActivity") {
        return ti_op_tool_activity(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("messageClassifiers") {
        return message_classifiers(record);
    }
    if record.get("op").and_then(Value::as_str) == Some("refusedFieldsAll") {
        return refused_fields_all(record);
    }
    if record.get("op").and_then(Value::as_str) == Some("missingProviderSession") {
        return missing_provider_session(record);
    }
    if record.get("op").and_then(Value::as_str) == Some("toolBasics") {
        return tool_basics(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("toolUsage") {
        return tool_usage_fn(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("toolNames") {
        return tool_names(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("traceDetail") {
        return trace_detail(record);
    }
    if record.get("op").and_then(Value::as_str) == Some("toolProgress") {
        return tool_progress(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("refusedSession") {
        return refused_session(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("browserProgress") {
        return browser_progress(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("dynamicToolCall") {
        return dynamic_tool_call(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("reportedError") {
        return reported_error(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("resultParts") {
        return result_parts_op(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("toThreadItem") {
        return to_thread_item_op(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("toolEvidence") {
        return tool_evidence_op(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("toolItemShape") {
        return tool_item_shape_op(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) != Some("codexFlags") {
        return Err("invalidRequest".to_string());
    }
    let is_app = match record.get("isAppServer") {
        Some(Value::Bool(value)) => *value,
        _ => return Err("invalidRequest".to_string()),
    };
    let code = match record.get("code") {
        Some(Value::Number(value)) => value.as_i64(),
        Some(Value::Null) | None => None,
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let message = string_field(record, "message")?.unwrap_or_default();
    let data_type = string_field(record, "dataType")?;
    let provider = string_field(record, "provider")?;
    let error_info = string_field(record, "errorInfo")?;

    let warning = WARNING_PREFIXES.iter().any(|prefix| message.starts_with(prefix));
    let live_search = message.starts_with(
        "Configured value for `web_search_mode` is disallowed by requirements; falling back to required value Live.",
    );
    let missing_source = missing_rollout_pattern().is_match(&message);
    let unconfigured = data_type.as_deref() == Some("modelProviderNotConfigured")
        || unconfigured_pattern().is_match(&message);
    let archived = is_app && archived_pattern().is_match(&message);
    let missing_rollout = is_app
        && (missing_source || (code == Some(-32600) && message.starts_with("thread not loaded:")));
    let rollout_pending = is_app
        && if code == Some(-32600) {
            message.contains(" is not materialized yet")
        } else {
            code == Some(-32601)
                && (message == "list_turns is not supported yet"
                    || message == "paginated_threads is not supported yet")
        };
    let turn_not_running = is_app
        && (thread_not_found_pattern().is_match(&message) || message == "no active turn to interrupt");
    let missing_thread = is_app
        && (thread_not_found_anywhere_pattern().is_match(&message)
            || no_rollout_pattern().is_match(&message)
            || missing_source
            || unconfigured);
    let compaction_refusal = is_app
        && code == Some(-32603)
        && message.starts_with("failed to submit turn input: ActiveTurnNotSteerable { turn_kind: Compact");
    let thread_in_use = is_app && code == Some(-32600) && message.contains("already has an active writer");
    let context_overflow = provider.as_deref() == Some("codex")
        && (error_info.as_deref() == Some("contextWindowExceeded")
            || context_overflow_pattern().is_match(&message));

    let mut flags = Map::new();
    flags.insert("warning".to_string(), Value::Bool(warning));
    flags.insert("liveSearchFallback".to_string(), Value::Bool(live_search));
    flags.insert("archived".to_string(), Value::Bool(archived));
    flags.insert("missingRollout".to_string(), Value::Bool(missing_rollout));
    flags.insert("rolloutPending".to_string(), Value::Bool(rollout_pending));
    flags.insert("turnNotRunning".to_string(), Value::Bool(turn_not_running));
    flags.insert("missingThread".to_string(), Value::Bool(missing_thread));
    flags.insert("unconfigured".to_string(), Value::Bool(unconfigured));
    flags.insert("compactionRefusal".to_string(), Value::Bool(compaction_refusal));
    flags.insert("threadInUse".to_string(), Value::Bool(thread_in_use));
    flags.insert("contextOverflow".to_string(), Value::Bool(context_overflow));
    Ok(Value::Object(flags))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_items_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_items_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
