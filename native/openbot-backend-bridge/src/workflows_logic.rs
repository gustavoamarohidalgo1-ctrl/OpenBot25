use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const ERROR_TEXT_KEYS: &[&str] = &[
    "error.backend.channelArchived",
    "error.backend.channelNotFound",
    "error.workflow.agentMissing",
    "error.workflow.agentStepEnded",
    "error.workflow.agentStepStopped",
    "error.workflow.approvalAlone",
    "error.workflow.assetType",
    "error.workflow.checkInvalid",
    "error.workflow.conditionUnclear",
    "error.workflow.githubChoseNothing",
    "error.workflow.githubNoEvent",
    "error.workflow.githubNotConnected",
    "error.workflow.githubUncertain",
    "error.workflow.handoffFailed",
    "error.workflow.interrupted",
    "error.workflow.mediaEmptyRequest",
    "error.workflow.mediaInputMissing",
    "error.workflow.modelUnavailable",
    "error.workflow.newerSteps",
    "error.workflow.noDecision",
    "error.workflow.nodeMissing",
    "error.workflow.nodeUnsupported",
    "error.workflow.notRetryable",
    "error.workflow.outputChannelFailed",
    "error.workflow.outputChannelMissing",
    "error.workflow.outputConnectionOff",
    "error.workflow.outputNotRunning",
    "error.workflow.outputPlaceMissing",
    "error.workflow.outputRefused",
    "error.workflow.outputUncertain",
    "error.workflow.pictureMissing",
    "error.workflow.runMissing",
    "error.workflow.stepMissing",
    "error.workflow.versionMissing",
];

const REASONING_EFFORTS: &[&str] = &[
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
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

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key) == Some(&Value::Bool(true))
}

fn string_array(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = array_field(input, key)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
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

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn slice_js(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for ch in text.chars() {
        let width = ch.len_utf16();
        if units + width > limit {
            break;
        }
        units += width;
        out.push(ch);
    }
    out
}

fn protocol_qualified_attempt(text: &str) -> Option<String> {
    let allowed = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-');
    for (index, _) in text.match_indices("__") {
        let prefix = &text[..index];
        let suffix = &text[index + 2..];
        if !prefix.is_empty()
            && !suffix.is_empty()
            && prefix.chars().all(allowed)
            && suffix.chars().all(allowed)
        {
            return Some(format!("{prefix}.{suffix}"));
        }
    }
    None
}

fn qualified_tool_name(text: &str) -> String {
    let trimmed = js_trim(text);
    if let Some(stripped) = trimmed.strip_prefix("mcp__")
        && let Some(qualified) = protocol_qualified_attempt(stripped)
    {
        return qualified;
    }
    protocol_qualified_attempt(trimmed).unwrap_or_else(|| trimmed.to_string())
}

fn is_discovery_tool(name: &str) -> bool {
    let qualified = qualified_tool_name(name);
    matches!(
        qualified.strip_prefix("openbot.tool_"),
        Some("search" | "describe" | "call")
    )
}

fn op_error_text_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "k")?;
    if key == "error.backend.attachLimit" {
        let limit = match input.get("l") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => "{limit}".to_string(),
        };
        return Ok(json!({ "s": true, "p": { "limit": limit } }));
    }
    if matches!(
        key,
        "error.workflow.answerInvalid"
            | "error.workflow.answerSetup"
            | "error.workflow.answerSourceEnded"
            | "error.workflow.runInputInvalid"
    ) {
        let fields = opt_text(input, "f").unwrap_or("{fields}").to_string();
        return Ok(json!({ "s": true, "p": { "fields": fields } }));
    }
    if ERROR_TEXT_KEYS.contains(&key) {
        return Ok(json!({ "s": true }));
    }
    Ok(json!({ "s": false }))
}

fn op_output_error_key(input: &Map<String, Value>) -> Result<Value, String> {
    let key = match opt_text(input, "r") {
        Some("not-running") => "error.workflow.outputNotRunning",
        Some("gone") => "error.workflow.outputConnectionOff",
        Some("refused") => "error.workflow.outputRefused",
        _ => "error.workflow.outputUncertain",
    };
    Ok(Value::String(key.to_string()))
}

fn op_catalog_from_namespaces(input: &Map<String, Value>) -> Result<Value, String> {
    let namespaces = array_field(input, "n")?;
    let mut entries = Vec::new();
    for namespace in namespaces {
        let record = object(namespace)?;
        let namespace_name = text_field(record, "name")?;
        let tools = array_field(record, "tools")?;
        for tool in tools {
            let tool_record = object(tool)?;
            let tool_name = text_field(tool_record, "name")?;
            let mut entry = Map::new();
            entry.insert(
                "namespace".to_string(),
                Value::String(namespace_name.to_string()),
            );
            entry.insert("tool".to_string(), Value::String(tool_name.to_string()));
            entry.insert(
                "name".to_string(),
                Value::String(format!("{namespace_name}.{tool_name}")),
            );
            if let Some(description) = tool_record.get("description") {
                entry.insert("description".to_string(), description.clone());
            }
            if let Some(schema) = tool_record.get("inputSchema") {
                entry.insert("inputSchema".to_string(), schema.clone());
            }
            entries.push(Value::Object(entry));
        }
    }
    Ok(Value::Array(entries))
}

fn op_direct_browser_namespaces(input: &Map<String, Value>) -> Result<Value, String> {
    let namespaces = array_field(input, "n")?;
    let names: HashSet<String> = string_array(input, "m")?.into_iter().collect();
    let description = "OpenBot's private, persistent browser. Run the other openbot_browser tools with openbot.tool_call.";
    let mut out = Vec::with_capacity(namespaces.len());
    for namespace in namespaces {
        let record = object(namespace)?;
        let tools = array_field(record, "tools")?;
        let filtered: Vec<Value> = tools
            .iter()
            .filter(|tool| {
                tool.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| names.contains(name))
            })
            .cloned()
            .collect();
        let mut next = record.clone();
        next.insert(
            "description".to_string(),
            Value::String(description.to_string()),
        );
        next.insert("tools".to_string(), Value::Array(filtered));
        out.push(Value::Object(next));
    }
    Ok(Value::Array(out))
}

fn op_apply_compact_tools(input: &Map<String, Value>) -> Result<Value, String> {
    let namespaces = array_field(input, "n")?;
    let compact = array_field(input, "c")?;
    let openbot_name = text_field(input, "o")?;
    let mut out = Vec::with_capacity(namespaces.len());
    for namespace in namespaces {
        let record = object(namespace)?;
        let name = text_field(record, "name")?;
        if name != openbot_name {
            out.push(namespace.clone());
            continue;
        }
        let tools = array_field(record, "tools")?;
        let mut replaced = Vec::with_capacity(tools.len());
        for tool in tools {
            let tool_name = tool.get("name").and_then(Value::as_str).unwrap_or("");
            let replacement = compact
                .iter()
                .find(|candidate| candidate.get("name").and_then(Value::as_str) == Some(tool_name));
            replaced.push(replacement.cloned().unwrap_or_else(|| tool.clone()));
        }
        let mut next = record.clone();
        next.insert("tools".to_string(), Value::Array(replaced));
        out.push(Value::Object(next));
    }
    Ok(Value::Array(out))
}

fn op_apply_catalog_tools(input: &Map<String, Value>) -> Result<Value, String> {
    let namespaces = array_field(input, "n")?;
    let catalog = array_field(input, "c")?;
    let pairs = array_field(input, "t")?;
    let openbot_name = text_field(input, "o")?;
    let own_search: HashSet<String> = string_array(input, "s")?.into_iter().collect();
    let mut tools_by_name: HashMap<String, Value> = HashMap::new();
    for pair in pairs {
        let items = pair.as_array().ok_or_else(invalid)?;
        if items.len() != 2 {
            return Err(invalid());
        }
        let name = items[0].as_str().ok_or_else(invalid)?.to_string();
        tools_by_name.insert(name, items[1].clone());
    }
    let mut out = Vec::with_capacity(namespaces.len());
    for namespace in namespaces {
        let record = object(namespace)?;
        let namespace_name = text_field(record, "name")?;
        let tools = array_field(record, "tools")?;
        let mut kept_names: Vec<String> = Vec::new();
        let mut listed: Vec<Value> = Vec::new();
        for tool in tools {
            let tool_name = tool
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            if namespace_name == openbot_name && own_search.contains(tool_name) {
                continue;
            }
            kept_names.push(tool_name.to_string());
            let key = format!("{namespace_name}.{tool_name}");
            let picked = tools_by_name
                .get(&key)
                .cloned()
                .unwrap_or_else(|| tool.clone());
            listed.push(picked);
        }
        for entry in catalog {
            let entry_record = object(entry)?;
            let entry_namespace = text_field(entry_record, "namespace")?;
            let entry_tool = text_field(entry_record, "tool")?;
            let entry_name = text_field(entry_record, "name")?;
            if entry_namespace == namespace_name
                && !kept_names.iter().any(|name| name == entry_tool)
            {
                if let Some(tool) = tools_by_name.get(entry_name) {
                    listed.push(tool.clone());
                }
            }
        }
        let mut next = record.clone();
        next.insert("tools".to_string(), Value::Array(listed));
        out.push(Value::Object(next));
    }
    Ok(Value::Array(out))
}

fn op_apply_channel_tools(input: &Map<String, Value>) -> Result<Value, String> {
    let namespaces = array_field(input, "n")?;
    let channel_names: HashSet<String> = string_array(input, "c")?.into_iter().collect();
    let pairs = array_field(input, "t")?;
    let openbot_name = text_field(input, "o")?;
    let mut channel_tools: Vec<(String, Value)> = Vec::new();
    for pair in pairs {
        let items = pair.as_array().ok_or_else(invalid)?;
        if items.len() != 2 {
            return Err(invalid());
        }
        let name = items[0].as_str().ok_or_else(invalid)?.to_string();
        if channel_names.contains(&name) {
            channel_tools.push((name, items[1].clone()));
        }
    }
    let mut out = Vec::with_capacity(namespaces.len());
    for namespace in namespaces {
        let record = object(namespace)?;
        let namespace_name = text_field(record, "name")?;
        if namespace_name != openbot_name {
            out.push(namespace.clone());
            continue;
        }
        let tools = array_field(record, "tools")?;
        let tool_names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str))
            .collect();
        let mut next_tools = tools.clone();
        for (qualified, tool) in &channel_tools {
            let tool_name = qualified.rsplit('.').next().unwrap_or(qualified.as_str());
            if !tool_names.iter().any(|candidate| *candidate == tool_name) {
                next_tools.push(tool.clone());
            }
        }
        let mut next = record.clone();
        next.insert("tools".to_string(), Value::Array(next_tools));
        out.push(Value::Object(next));
    }
    Ok(Value::Array(out))
}

fn op_mcp_catalog_tools(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = array_field(input, "c")?;
    let guidance_list = input
        .get("g")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let snapshot: HashSet<String> = string_array(input, "s")?.into_iter().collect();
    let mut pairs = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let record = object(entry)?;
        let mut schema = match record.get("inputSchema").and_then(Value::as_object) {
            Some(value) => value.clone(),
            None => Map::new(),
        };
        schema.insert("type".to_string(), Value::String("object".to_string()));
        let guidance_lines: Vec<String> = guidance_list
            .get(index)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|line| !snapshot.contains(*line))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let guidance = guidance_lines.join("\n");
        if !guidance.is_empty() {
            schema.insert("description".to_string(), Value::String(guidance));
        }
        let name = record.get("name").and_then(Value::as_str).unwrap_or("");
        let tool = record.get("tool").and_then(Value::as_str).unwrap_or("");
        let description = record
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        pairs.push(json!([
            name,
            {
                "type": "function",
                "name": tool,
                "description": description,
                "inputSchema": Value::Object(schema)
            }
        ]));
    }
    Ok(Value::Array(pairs))
}

fn op_browser_tools_primer(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = array_field(input, "e")?;
    let call_note = input.get("c").cloned().unwrap_or(Value::Null);
    let guidance = input
        .get("g")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let mut tools = Vec::with_capacity(entries.len());
    for entry in entries {
        let record = object(entry)?;
        let name = record.get("name").cloned().unwrap_or(Value::Null);
        let description = record.get("description").cloned().unwrap_or(Value::Null);
        let input_schema = record
            .get("inputSchema")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        tools.push(json!({
            "name": name,
            "description": description,
            "inputSchema": input_schema
        }));
    }
    Ok(json!({
        "call": call_note,
        "tools": tools,
        "guidance": guidance
    }))
}

fn op_search_response(input: &Map<String, Value>) -> Result<Value, String> {
    let catalog = array_field(input, "c")?;
    let decision = object_field(input, "d")?;
    let found = array_field(decision, "found")?;
    let ready_indices = array_field(decision, "ready")?;
    let mut ready: HashSet<usize> = HashSet::new();
    for index in ready_indices {
        let Some(value) = index.as_u64() else {
            continue;
        };
        let index = value as usize;
        if index < catalog.len() {
            ready.insert(index);
        }
    }
    let mut tools = Vec::new();
    let mut browser_hit = false;
    for item in found {
        let record = object(item)?;
        let index_value = record
            .get("index")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        let index = index_value as usize;
        let Some(entry) = catalog.get(index) else {
            continue;
        };
        let entry_record = object(entry)?;
        let name = entry_record.get("name").cloned().unwrap_or(Value::Null);
        let description = entry_record
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        if ready.contains(&index) {
            tools.push(json!({
                "name": name,
                "description": description,
                "inputSchema": entry_record.get("inputSchema").cloned().unwrap_or(Value::Null)
            }));
        } else {
            tools.push(json!({
                "name": name,
                "description": slice_js(description, 180)
            }));
        }
        if entry_record.get("namespace").and_then(Value::as_str) == opt_text(input, "b") {
            browser_hit = true;
        }
    }
    let mut response = Map::new();
    if !ready.is_empty() {
        response.insert(
            "call".to_string(),
            input.get("n").cloned().unwrap_or(Value::Null),
        );
    }
    response.insert("tools".to_string(), Value::Array(tools));
    let guidance = input
        .get("g")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !guidance.is_empty() {
        response.insert("guidance".to_string(), Value::Array(guidance));
    }
    if !flag(input, "w") && !browser_hit {
        response.insert(
            "note".to_string(),
            input.get("s").cloned().unwrap_or(Value::Null),
        );
    }
    Ok(Value::Object(response))
}

fn op_describe_response(input: &Map<String, Value>) -> Result<Value, String> {
    let catalog = array_field(input, "c")?;
    let resolved = array_field(input, "r")?;
    let mut tools = Vec::new();
    for index in resolved {
        let Some(index) = index.as_u64().map(|value| value as usize) else {
            continue;
        };
        let Some(entry) = catalog.get(index) else {
            continue;
        };
        let record = object(entry)?;
        tools.push(json!({
            "name": record.get("name").cloned().unwrap_or(Value::Null),
            "description": record.get("description").cloned().unwrap_or(Value::Null),
            "inputSchema": record.get("inputSchema").cloned().unwrap_or(Value::Null)
        }));
    }
    let guidance = input
        .get("g")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let mut response = Map::new();
    response.insert(
        "call".to_string(),
        input.get("n").cloned().unwrap_or(Value::Null),
    );
    response.insert("tools".to_string(), Value::Array(tools));
    response.insert("guidance".to_string(), guidance);
    let missing = input
        .get("m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !missing.is_empty() {
        response.insert("notFound".to_string(), Value::Array(missing));
        if let Some(note) = input.get("x") {
            response.insert("note".to_string(), note.clone());
        }
    }
    Ok(Value::Object(response))
}

fn bridged_name_record(record: &Map<String, Value>) -> Option<String> {
    if record.contains_key("name") {
        return record
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    if record.contains_key("tool") {
        return record
            .get("tool")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    None
}

struct ParsedCall {
    success: bool,
    name: Option<String>,
    tool: Option<String>,
    arguments: Value,
    codes: Vec<&'static str>,
    argument_paths: bool,
}

fn parse_call_envelope(raw: &Value, inner: &Value, sent: &Value) -> ParsedCall {
    let Some(raw_record) = raw.as_object() else {
        return ParsedCall {
            success: false,
            name: None,
            tool: None,
            arguments: Value::Null,
            codes: vec!["invalid_type"],
            argument_paths: false,
        };
    };
    let resolved_args = if inner.is_null() {
        Value::Null
    } else {
        let repeated = inner.as_object().is_some_and(|inner_record| {
            let outer_name = bridged_name_record(raw_record);
            let inner_name = bridged_name_record(inner_record);
            match (outer_name.as_deref(), inner_name.as_deref()) {
                (Some(outer), Some(inner_name)) => {
                    qualified_tool_name(outer) == qualified_tool_name(inner_name)
                        && inner_record.len() == 2
                        && inner_record.contains_key("arguments")
                }
                _ => false,
            }
        });
        if repeated {
            sent.clone()
        } else {
            inner.clone()
        }
    };
    let mut merged = raw_record.clone();
    merged.insert("arguments".to_string(), resolved_args);
    let mut codes: Vec<&'static str> = Vec::new();
    if merged
        .keys()
        .any(|key| key != "name" && key != "tool" && key != "arguments")
    {
        codes.push("unrecognized_keys");
    }
    let mut name: Option<String> = None;
    if let Some(value) = merged.get("name") {
        match value.as_str() {
            Some(text) => {
                let trimmed = js_trim(text);
                if trimmed.is_empty() {
                    codes.push("too_small");
                } else if utf16_len(trimmed) > 160 {
                    codes.push("too_big");
                } else {
                    name = Some(trimmed.to_string());
                }
            }
            None => codes.push("invalid_type"),
        }
    }
    let mut tool: Option<String> = None;
    if let Some(value) = merged.get("tool") {
        match value.as_str() {
            Some(text) => tool = Some(text.to_string()),
            None => codes.push("invalid_type"),
        }
    }
    let arguments = merged.get("arguments").cloned().unwrap_or(Value::Null);
    let mut argument_paths = false;
    if !arguments.is_object() {
        codes.push("invalid_type");
        argument_paths = true;
    }
    if !merged.contains_key("name") && !merged.contains_key("tool") {
        codes.push("custom");
    }
    ParsedCall {
        success: codes.is_empty(),
        name,
        tool,
        arguments,
        codes,
        argument_paths,
    }
}

fn parse_envelope_input(input: &Map<String, Value>) -> ParsedCall {
    let null = Value::Null;
    let raw = input.get("r").unwrap_or(&null);
    let inner = input.get("i").unwrap_or(&null);
    let sent = input.get("s").unwrap_or(&null);
    parse_call_envelope(raw, inner, sent)
}

fn op_refused_call_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let parsed = parse_envelope_input(input);
    if !parsed.success {
        let key = if parsed.codes.contains(&"unrecognized_keys") {
            Some("envelopeKeys")
        } else if parsed.codes.contains(&"custom") {
            Some("missingName")
        } else if parsed.argument_paths {
            Some("arguments")
        } else {
            None
        };
        return Ok(json!({ "key": key, "matchName": Value::Null }));
    }
    let catalog = array_field(input, "c")?;
    let candidate = parsed
        .name
        .as_deref()
        .or(parsed.tool.as_deref())
        .unwrap_or("");
    let qualified = qualified_tool_name(candidate);
    let separator = qualified.rfind('.');
    let namespace = separator.map(|index| &qualified[..index]);
    let tool = match namespace {
        None => qualified.as_str(),
        Some(namespace) => {
            let exists = catalog
                .iter()
                .any(|entry| entry.get("namespace").and_then(Value::as_str) == Some(namespace));
            if exists {
                &qualified[separator.map(|index| index + 1).unwrap_or(0)..]
            } else {
                ""
            }
        }
    };
    let matches: Vec<&Value> = if tool.is_empty() {
        Vec::new()
    } else {
        catalog
            .iter()
            .filter(|entry| entry.get("tool").and_then(Value::as_str) == Some(tool))
            .take(2)
            .collect()
    };
    let match_name = matches
        .first()
        .and_then(|entry| entry.get("name"))
        .and_then(Value::as_str);
    if match_name.is_some() && matches.len() == 1 {
        Ok(json!({ "key": "suggest", "matchName": match_name }))
    } else {
        Ok(json!({ "key": "unknown", "matchName": Value::Null }))
    }
}

fn catalog_entry_by_name<'a>(catalog: &'a [Value], name: &str) -> Option<&'a Value> {
    let qualified = qualified_tool_name(name);
    catalog
        .iter()
        .find(|entry| entry.get("name").and_then(Value::as_str) == Some(qualified.as_str()))
}

fn op_resolve_deferred_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let parsed = parse_envelope_input(input);
    if !parsed.success {
        return Ok(Value::Null);
    }
    let catalog = array_field(input, "c")?;
    let candidate = parsed
        .name
        .as_deref()
        .or(parsed.tool.as_deref())
        .unwrap_or("");
    let Some(entry) = catalog_entry_by_name(catalog, candidate) else {
        return Ok(Value::Null);
    };
    let namespace = entry.get("namespace").and_then(Value::as_str).unwrap_or("");
    let tool = entry.get("tool").and_then(Value::as_str).unwrap_or("");
    let schema = entry
        .get("inputSchema")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    Ok(json!({
        "namespace": namespace,
        "tool": tool,
        "inputSchema": schema,
        "arguments": parsed.arguments
    }))
}

fn op_deferred_call_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let parsed = parse_envelope_input(input);
    if !parsed.success {
        return Ok(Value::Null);
    }
    let name = parsed
        .name
        .or_else(|| parsed.tool.as_deref().map(|text| js_trim(text).to_string()));
    let Some(name) = name.filter(|value| !value.is_empty()) else {
        return Ok(Value::Null);
    };
    Ok(json!({ "name": name, "arguments": parsed.arguments }))
}

fn op_catalog_match(input: &Map<String, Value>) -> Result<Value, String> {
    let catalog = array_field(input, "c")?;
    let name = text_field(input, "n")?;
    let Some(entry) = catalog_entry_by_name(catalog, name) else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "namespace": entry.get("namespace").cloned().unwrap_or(Value::Null),
        "tool": entry.get("tool").cloned().unwrap_or(Value::Null),
        "inputSchema": entry.get("inputSchema").cloned().unwrap_or(Value::Null)
    }))
}

fn op_claude_bridged_tool_name(input: &Map<String, Value>) -> Result<Value, String> {
    let name = text_field(input, "n")?;
    let catalog = array_field(input, "c")?;
    let bridged = input
        .get("a")
        .and_then(Value::as_object)
        .and_then(bridged_name_record);
    let entry = bridged
        .as_deref()
        .and_then(|value| catalog_entry_by_name(catalog, value));
    let resolved = if name != "mcp__openbot__tool_call" {
        name.to_string()
    } else {
        match (
            entry
                .and_then(|entry| entry.get("namespace"))
                .and_then(Value::as_str),
            entry
                .and_then(|entry| entry.get("tool"))
                .and_then(Value::as_str),
        ) {
            (Some(namespace), Some(tool)) => format!("mcp__{namespace}__{tool}"),
            _ => name.to_string(),
        }
    };
    Ok(Value::String(resolved))
}

fn parse_search_arguments(raw: &Value) -> Option<(Vec<String>, Vec<String>, Value)> {
    let record = raw.as_object()?;
    if record
        .keys()
        .any(|key| key != "queries" && key != "query" && key != "limit")
    {
        return None;
    }
    let mut queries: Vec<String> = Vec::new();
    if let Some(value) = record.get("queries") {
        let items = value.as_array()?;
        if items.is_empty() || items.len() > 10 {
            return None;
        }
        for item in items {
            let text = item.as_str()?;
            let trimmed = js_trim(text);
            if trimmed.is_empty() || utf16_len(trimmed) > 200 {
                return None;
            }
            queries.push(trimmed.to_string());
        }
    }
    if let Some(value) = record.get("query") {
        let text = value.as_str()?;
        let trimmed = js_trim(text);
        if trimmed.is_empty() || utf16_len(trimmed) > 200 {
            return None;
        }
        queries.push(trimmed.to_string());
    }
    if queries.is_empty() {
        return None;
    }
    let mut limit = Value::Null;
    if let Some(value) = record.get("limit") {
        let number = value.as_f64()?;
        if number.fract() != 0.0 || !(1.0..=10.0).contains(&number) {
            return None;
        }
        limit = Value::from(number as i64);
    }
    let lowered: Vec<String> = queries.iter().map(|query| query.to_lowercase()).collect();
    let mut terms: Vec<String> = Vec::new();
    for query in &lowered {
        for word in words(query) {
            if !terms.contains(&word) {
                terms.push(word);
            }
        }
    }
    Some((lowered, terms, limit))
}

fn op_parse_search_terms(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = input.get("a").cloned().unwrap_or(Value::Null);
    let Some((queries, terms, limit)) = parse_search_arguments(&raw) else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "queries": queries,
        "terms": terms,
        "limit": limit
    }))
}

fn op_describe_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let catalog = array_field(input, "c")?;
    let raw = input.get("a").cloned().unwrap_or(Value::Null);
    let Some(record) = raw.as_object() else {
        return Ok(json!({ "ok": false }));
    };
    if record.keys().any(|key| key != "names" && key != "name") {
        return Ok(json!({ "ok": false }));
    }
    let mut requested: Vec<String> = Vec::new();
    if let Some(value) = record.get("names") {
        let Some(items) = value.as_array() else {
            return Ok(json!({ "ok": false }));
        };
        if items.is_empty() || items.len() > 10 {
            return Ok(json!({ "ok": false }));
        }
        for item in items {
            let Some(text) = item.as_str() else {
                return Ok(json!({ "ok": false }));
            };
            let trimmed = js_trim(text);
            if trimmed.is_empty() || utf16_len(trimmed) > 160 {
                return Ok(json!({ "ok": false }));
            }
            if !requested.iter().any(|name| name == trimmed) {
                requested.push(trimmed.to_string());
            }
        }
    }
    if let Some(value) = record.get("name") {
        let Some(text) = value.as_str() else {
            return Ok(json!({ "ok": false }));
        };
        let trimmed = js_trim(text);
        if trimmed.is_empty() || utf16_len(trimmed) > 160 {
            return Ok(json!({ "ok": false }));
        }
        if !requested.iter().any(|name| name == trimmed) {
            requested.push(trimmed.to_string());
        }
    }
    if !record.contains_key("names") && !record.contains_key("name") {
        return Ok(json!({ "ok": false }));
    }
    let mut resolved: Vec<Value> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut missing: Vec<Value> = Vec::new();
    for name in requested {
        let qualified = qualified_tool_name(&name);
        let found = catalog.iter().position(|entry| {
            entry.get("name").and_then(Value::as_str) == Some(qualified.as_str())
        });
        match found {
            Some(index) => {
                if seen.insert(index) {
                    resolved.push(Value::from(index as u64));
                }
            }
            None => missing.push(Value::String(name)),
        }
    }
    Ok(json!({ "ok": true, "resolved": resolved, "missing": missing }))
}

fn op_search_plan(input: &Map<String, Value>) -> Result<Value, String> {
    struct Entry {
        name: String,
        namespace: String,
        tool: String,
        description: String,
    }
    let raw_catalog = array_field(input, "c")?;
    let mut entries: Vec<Entry> = Vec::with_capacity(raw_catalog.len());
    for item in raw_catalog {
        let record = object(item)?;
        entries.push(Entry {
            name: text_field(record, "name")?.to_string(),
            namespace: text_field(record, "namespace")?.to_string(),
            tool: text_field(record, "tool")?.to_string(),
            description: text_field(record, "description")?.to_string(),
        });
    }
    let raw_arguments = input.get("a").cloned().unwrap_or(Value::Null);
    let Some((queries, terms, limit_value)) = parse_search_arguments(&raw_arguments) else {
        return Ok(json!({ "ok": false }));
    };
    let term_set: HashSet<&str> = terms.iter().map(String::as_str).collect();
    let limit = limit_value.as_i64().unwrap_or(5).max(0) as usize;
    let openbot_namespace = opt_text(input, "o").unwrap_or("");
    let browser_namespace = opt_text(input, "b").unwrap_or("");
    let browser_script_name = opt_text(input, "s").unwrap_or("");
    struct Scored {
        index: usize,
        exact: bool,
        strong: bool,
        score: i64,
    }
    let mut matches: Vec<Scored> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let name_words: HashSet<String> = words(&entry.name).into_iter().collect();
        let description_words: HashSet<String> = words(&entry.description).into_iter().collect();
        let exact = queries
            .iter()
            .any(|query| query == &entry.name || query == &entry.tool);
        let strong = exact
            || words(&entry.tool)
                .iter()
                .all(|word| term_set.contains(word.as_str()));
        let score: i64 = terms
            .iter()
            .map(|term| {
                if name_words.contains(term) {
                    3
                } else if description_words.contains(term) {
                    1
                } else {
                    0
                }
            })
            .sum();
        if exact || score > 0 {
            matches.push(Scored {
                index,
                exact,
                strong,
                score,
            });
        }
    }
    matches.sort_by(|left, right| {
        right
            .exact
            .cmp(&left.exact)
            .then_with(|| right.score.cmp(&left.score))
            .then_with(|| left.index.cmp(&right.index))
    });
    let mut found: Vec<(usize, bool)> = matches
        .iter()
        .take(limit)
        .map(|scored| (scored.index, scored.strong))
        .collect();
    let mut ready: Vec<usize> = found
        .iter()
        .filter(|(_, strong)| *strong)
        .take(3)
        .map(|(index, _)| *index)
        .collect();
    let workflow_search = terms
        .iter()
        .any(|term| term == "workflow" || term == "workflows");
    let canvas_search = terms
        .iter()
        .any(|term| term == "canvas" || term == "canvases");
    if workflow_search {
        ready.retain(|index| {
            matches
                .iter()
                .any(|scored| scored.index == *index && scored.exact)
        });
    }
    if workflow_search || canvas_search {
        for (index, entry) in entries.iter().enumerate() {
            let is_workflow = entry.namespace == openbot_namespace
                && words(&entry.tool)
                    .iter()
                    .any(|word| word == "workflow" || word == "workflows");
            if is_workflow {
                if !found.iter().any(|(found_index, _)| *found_index == index) {
                    found.push((index, true));
                }
                if !ready.contains(&index) {
                    ready.push(index);
                }
            }
        }
    }
    if ready
        .iter()
        .any(|index| entries[*index].namespace == browser_namespace)
    {
        let script_index = entries
            .iter()
            .position(|entry| entry.name == browser_script_name)
            .ok_or_else(invalid)?;
        if !found
            .iter()
            .any(|(found_index, _)| *found_index == script_index)
        {
            found.push((script_index, true));
        }
        if !ready.contains(&script_index) {
            ready.push(script_index);
        }
    }
    let found_values: Vec<Value> = found
        .into_iter()
        .map(|(index, strong)| json!({ "index": index, "strong": strong }))
        .collect();
    Ok(json!({
        "ok": true,
        "found": found_values,
        "ready": ready,
        "isWorkflowSearch": workflow_search
    }))
}

fn github_graph_events() -> &'static [&'static str] {
    &[
        "issue.opened",
        "issue.closed",
        "issue.labeled",
        "pr.opened",
        "pr.updated",
        "pr.reviewRequested",
        "pr.reviewSubmitted",
        "pr.checksFailed",
        "pr.merged",
        "comment",
        "mention",
        "assigned",
    ]
}

fn is_github_repository_name(value: &str) -> bool {
    let Some((owner, repo)) = value.split_once('/') else {
        return false;
    };
    if owner.is_empty() || owner.len() > 39 || repo.is_empty() || repo.len() > 100 {
        return false;
    }
    let mut owner_chars = owner.chars();
    if !matches!(owner_chars.next(), Some(first) if first.is_ascii_alphanumeric()) {
        return false;
    }
    owner_chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        && repo
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn github_list_field(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => text
            .split('\n')
            .map(|line| js_trim(line).to_string())
            .filter(|line| !line.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn trigger_repositories(fields: &Map<String, Value>) -> Vec<String> {
    let first = match fields.get("repository") {
        Some(Value::String(text)) if is_github_repository_name(text) => text.clone(),
        _ => return Vec::new(),
    };
    let list = github_list_field(fields.get("repositories"));
    if list.first() != Some(&first) {
        return vec![first];
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut result = Vec::new();
    for name in list {
        let key = name.to_lowercase();
        if !is_github_repository_name(&name) || !seen.insert(key) {
            continue;
        }
        result.push(name);
    }
    result
}

fn node_trigger_repositories(node: &Value) -> Vec<String> {
    if node.get("kind").and_then(Value::as_str) != Some("trigger") {
        return Vec::new();
    }
    let Some(fields) = node.get("fields").and_then(Value::as_object) else {
        return Vec::new();
    };
    if fields.get("trigger").and_then(Value::as_str) != Some("github") {
        return Vec::new();
    }
    trigger_repositories(fields)
}

fn github_triggers_from_listed(input: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let workflows = array_field(input, "w")?;
    let mut out = Vec::new();
    for workflow in workflows {
        let Some(record) = workflow.as_object() else {
            continue;
        };
        let summary = record.get("summary").and_then(Value::as_object);
        let paused = summary
            .and_then(|summary| summary.get("paused"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let needs_newer = record
            .get("needsNewerApp")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if paused || needs_newer {
            continue;
        }
        let workflow_id = summary
            .and_then(|summary| summary.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(graph) = record.get("graph").and_then(Value::as_object) else {
            continue;
        };
        let Some(nodes) = graph.get("nodes").and_then(Value::as_array) else {
            continue;
        };
        for node in nodes {
            let Some(node_record) = node.as_object() else {
                continue;
            };
            let event = node_record
                .get("fields")
                .and_then(Value::as_object)
                .and_then(|fields| fields.get("event"))
                .and_then(Value::as_str);
            let Some(event) = event.filter(|event| github_graph_events().contains(event)) else {
                continue;
            };
            if node_trigger_repositories(node).is_empty() {
                continue;
            }
            out.push(json!({
                "workflowId": workflow_id,
                "node": node,
                "event": event
            }));
        }
    }
    Ok(out)
}

fn op_github_triggers(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Array(github_triggers_from_listed(input)?))
}

fn op_github_watched_repositories(input: &Map<String, Value>) -> Result<Value, String> {
    let triggers = github_triggers_from_listed(input)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<Value> = Vec::new();
    for trigger in triggers {
        let Some(node) = trigger.get("node") else {
            continue;
        };
        for repository in node_trigger_repositories(node) {
            if seen.insert(repository.clone()) {
                out.push(Value::String(repository));
            }
        }
    }
    Ok(Value::Array(out))
}

fn op_unknown_tool_names_split(input: &Map<String, Value>) -> Result<Value, String> {
    let names = string_array(input, "n")?;
    let mut other = Vec::new();
    let mut discovery = Vec::new();
    for name in names {
        if is_discovery_tool(&name) {
            discovery.push(Value::String(name));
        } else {
            other.push(Value::String(name));
        }
    }
    Ok(json!({ "other": other, "discovery": discovery }))
}

fn is_agent_model(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 160 {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_alphanumeric()) {
        return false;
    }
    bytes[1..].iter().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                *byte,
                b'.' | b'_' | b':' | b'/' | b'[' | b']' | b',' | b'=' | b'-'
            )
    })
}

fn is_escapable_model_id(value: &str) -> bool {
    value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'.' | b'_'
                    | b':'
                    | b'/'
                    | b'['
                    | b']'
                    | b','
                    | b'!'
                    | b'#'
                    | b'$'
                    | b'%'
                    | b'&'
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b';'
                    | b'<'
                    | b'>'
                    | b'?'
                    | b'@'
                    | b'^'
                    | b'{'
                    | b'|'
                    | b'}'
                    | b'~'
                    | b'='
                    | b'-'
            )
    })
}

fn is_escaped_model_character(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b';'
            | b'<'
            | b'>'
            | b'?'
            | b'@'
            | b'^'
            | b'{'
            | b'|'
            | b'}'
            | b'~'
            | b'='
    )
}

fn composed_custom_model_id(provider_id: &str, model_id: &str) -> String {
    let plain = format!("{provider_id}/{model_id}");
    if is_agent_model(&plain) || !is_escapable_model_id(model_id) {
        return plain;
    }
    let mut escaped = String::with_capacity(model_id.len());
    for byte in model_id.bytes() {
        if is_escaped_model_character(byte) {
            escaped.push('=');
            escaped.push_str(&format!("{byte:X}"));
        } else {
            escaped.push(byte as char);
        }
    }
    format!("{provider_id}/{escaped}")
}

fn base64_url(value: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bytes = value.as_bytes();
    let mut out = String::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let b0 = bytes[index];
        let b1 = bytes.get(index + 1).copied();
        let b2 = bytes.get(index + 2).copied();
        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        let first = ((b0 & 0x03) << 4) | (b1.unwrap_or(0) >> 4);
        out.push(ALPHABET[first as usize] as char);
        if let Some(b1) = b1 {
            let second = ((b1 & 0x0f) << 2) | (b2.unwrap_or(0) >> 6);
            out.push(ALPHABET[second as usize] as char);
            if let Some(b2) = b2 {
                out.push(ALPHABET[(b2 & 0x3f) as usize] as char);
            }
        }
        index += 3;
    }
    out
}

fn encoded_model_id(prefix: &str, value: &str) -> String {
    let plain = format!("{prefix}{value}");
    if is_agent_model(&plain) && !value.starts_with("b64:") {
        plain
    } else {
        format!("{prefix}b64:{}", base64_url(value))
    }
}

fn saved_custom_model_id(endpoint_id: &str, harness: Option<&str>, model_id: &str) -> String {
    if harness.unwrap_or("opencode") == "pi" {
        encoded_model_id(&format!("{endpoint_id}/"), model_id)
    } else {
        composed_custom_model_id(endpoint_id, model_id)
    }
}

fn op_saved_model_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let endpoint_id = text_field(input, "endpointId")?;
    let harness = opt_text(input, "harness");
    let model_ids = string_array(input, "modelIds")?;
    let out: Vec<Value> = model_ids
        .into_iter()
        .map(|model_id| Value::String(saved_custom_model_id(endpoint_id, harness, &model_id)))
        .collect();
    Ok(Value::Array(out))
}

fn endpoint_of_model(model: &str) -> Option<&str> {
    match model.find('/') {
        Some(separator) if separator > 0 => Some(&model[..separator]),
        _ => None,
    }
}

fn saves_model(saved: &[String], id: &str, efforts: &[String]) -> bool {
    if saved.iter().any(|candidate| candidate == id) {
        return true;
    }
    match id.rfind('/') {
        Some(separator) if separator > 0 => {
            efforts.iter().any(|effort| effort == &id[separator + 1..])
                && saved.iter().any(|candidate| candidate == &id[..separator])
        }
        _ => false,
    }
}

fn effort_in_model_id(model_id: &str, efforts: &[String]) -> Option<String> {
    let lowered = model_id.to_lowercase();
    lowered
        .split(['-', '_'])
        .rev()
        .find(|part| efforts.iter().any(|effort| effort == part))
        .map(str::to_string)
}

fn push_model_key(keys: &mut HashSet<String>, provider: &str, model: &str) {
    keys.insert(format!("{provider}\u{0}{model}"));
}

fn op_available_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let options = array_field(input, "o")?;
    let endpoints_list = array_field(input, "e")?;
    let (pending_opencode, pending_pi) = if let Some(pending_list) = input.get("k") {
        let pending_list = pending_list.as_array().ok_or_else(invalid)?;
        if pending_list.len() != 2 {
            return Err(invalid());
        }
        let parse = |value: &Value| -> Result<HashSet<String>, String> {
            value
                .as_array()
                .ok_or_else(invalid)?
                .iter()
                .map(|item| item.as_str().ok_or_else(invalid).map(str::to_string))
                .collect::<Result<_, _>>()
        };
        (parse(&pending_list[0])?, parse(&pending_list[1])?)
    } else {
        let instance = input.get("i").cloned().ok_or_else(invalid)?;
        let pending_keys = |harness: &str| -> Result<HashSet<String>, String> {
            let result = crate::custom_endpoints_state::run(json!({
                "op": "customEndpointsState.pendingKeys",
                "instance": instance.clone(),
                "harness": harness,
            }))?;
            let items = result
                .get("value")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            items
                .iter()
                .map(|item| item.as_str().ok_or_else(invalid).map(str::to_string))
                .collect::<Result<_, _>>()
        };
        (pending_keys("opencode")?, pending_keys("pi")?)
    };
    let efforts: Vec<String> = REASONING_EFFORTS
        .iter()
        .map(|effort| effort.to_string())
        .collect();
    let mut endpoints: HashMap<String, (String, Vec<String>)> = HashMap::new();
    for entry in endpoints_list {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() != 2 {
            return Err(invalid());
        }
        let id = pair[0].as_str().ok_or_else(invalid)?.to_string();
        let record = pair[1].as_object().ok_or_else(invalid)?;
        let harness = opt_text(record, "harness")
            .unwrap_or("opencode")
            .to_string();
        let model_ids: Vec<String> = record
            .get("modelIds")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?
            .iter()
            .map(|item| item.as_str().ok_or_else(invalid).map(str::to_string))
            .collect::<Result<_, _>>()?;
        let saved: Vec<String> = model_ids
            .into_iter()
            .map(|model_id| saved_custom_model_id(&id, Some(&harness), &model_id))
            .collect();
        endpoints.insert(id, (harness, saved));
    }
    let has_pending = !pending_opencode.is_empty() || !pending_pi.is_empty();
    if endpoints.is_empty() && !has_pending {
        return Ok(json!({ "unchanged": true }));
    }
    let mut in_use: HashSet<String> = HashSet::new();
    if let Some(preference) = input.get("p").and_then(Value::as_object) {
        if let Some(model) = preference.get("model").and_then(Value::as_str) {
            let provider = preference
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("");
            push_model_key(&mut in_use, provider, model);
        }
    }
    if let Some(agents) = input.get("a").and_then(Value::as_array) {
        for agent in agents {
            let pair = agent.as_array().ok_or_else(invalid)?;
            if pair.len() != 2 {
                return Err(invalid());
            }
            let provider = pair[0].as_str().ok_or_else(invalid)?;
            let record = pair[1].as_object().ok_or_else(invalid)?;
            let model = text_field(record, "model")?;
            push_model_key(&mut in_use, provider, model);
            for key in ["usageLimitReturn", "pendingRuntime"] {
                if let Some(reference) = record.get(key).and_then(Value::as_object) {
                    let ref_provider = reference
                        .get("provider")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let ref_model = reference.get("model").and_then(Value::as_str).unwrap_or("");
                    push_model_key(&mut in_use, ref_provider, ref_model);
                }
            }
            if let Some(order) = record
                .get("backupModels")
                .and_then(Value::as_object)
                .and_then(|backup| backup.get("order"))
                .and_then(Value::as_array)
            {
                for reference in order {
                    if let Some(reference) = reference.as_object() {
                        let ref_provider = reference
                            .get("provider")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let ref_model =
                            reference.get("model").and_then(Value::as_str).unwrap_or("");
                        push_model_key(&mut in_use, ref_provider, ref_model);
                    }
                }
            }
        }
    }
    let mut models = Vec::new();
    for option in options {
        let record = option.as_object().ok_or_else(invalid)?;
        let id = text_field(record, "id")?;
        let provider = text_field(record, "provider")?;
        let mut added = false;
        if let Some(endpoint_id) = endpoint_of_model(id)
            && matches!(provider, "opencode" | "pi")
            && let Some((harness, saved_models)) = endpoints.get(endpoint_id)
            && harness.as_str() == provider
            && !saves_model(saved_models, id, &efforts)
        {
            let mut key = String::new();
            key.push_str(provider);
            key.push('\u{0}');
            key.push_str(id);
            if !in_use.contains(&key) {
                added = true;
            }
        }
        let pending_revision = match provider {
            "opencode" => {
                endpoint_of_model(id).is_some_and(|endpoint| pending_opencode.contains(endpoint))
            }
            "pi" => endpoint_of_model(id).is_some_and(|endpoint| pending_pi.contains(endpoint)),
            _ => false,
        };
        if !added && !pending_revision {
            models.push(option.clone());
        }
    }
    Ok(json!({ "unchanged": false, "m": models }))
}

fn is_custom_agent_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 40 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    if !bytes
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
    {
        return false;
    }
    !matches!(
        id,
        "codex" | "claude" | "grok" | "opencode" | "antigravity" | "acp" | "custom"
    )
}

fn custom_agent_id_of_model(model: &str) -> Option<&str> {
    let slash = model.find('/')?;
    if slash == 0 {
        return None;
    }
    let id = &model[..slash];
    if is_custom_agent_id(id) {
        Some(id)
    } else {
        None
    }
}

fn same_custom_agent(first: &str, second: &str) -> bool {
    let first_id = custom_agent_id_of_model(first);
    first_id.is_some() && first_id == custom_agent_id_of_model(second)
}

fn is_default_custom_agent_model(model: &str) -> bool {
    let rest = match model.find('/') {
        Some(separator) => &model[separator + 1..],
        None => model,
    };
    rest == "default"
}

fn mapped_model_id(
    model: &str,
    provider: &str,
    harness: &str,
    saved_model_ids: Option<&Vec<Value>>,
) -> String {
    let Some(endpoint_id) = endpoint_of_model(model) else {
        return model.to_string();
    };
    let Some(saved) = saved_model_ids else {
        return model.to_string();
    };
    if !matches!(provider, "opencode" | "pi") {
        return model.to_string();
    }
    let model_ids: Vec<String> = saved
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let raw_id = model_ids
        .iter()
        .find(|id| saved_custom_model_id(endpoint_id, Some(provider), id) == model);
    let Some(raw_id) = raw_id else {
        return model.to_string();
    };
    saved_custom_model_id(endpoint_id, Some(harness), raw_id)
}

fn op_mapped_model_id(input: &Map<String, Value>) -> Result<Value, String> {
    let model = text_field(input, "m")?;
    let provider = text_field(input, "p")?;
    let harness = text_field(input, "h")?;
    let saved_model_ids = input.get("s").and_then(Value::as_array);
    Ok(Value::String(mapped_model_id(
        model,
        provider,
        harness,
        saved_model_ids,
    )))
}

fn op_valid_pending_move(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text_field(input, "p")?;
    let model = text_field(input, "m")?;
    let move_harness = text_field(input, "h")?;
    let move_endpoint = text_field(input, "e")?;
    let endpoint_harness = opt_text(input, "x");
    let valid = provider != move_harness
        && endpoint_of_model(model) == Some(move_endpoint)
        && endpoint_harness == Some(move_harness);
    Ok(Value::Bool(valid))
}

fn op_removed_model_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let endpoint_id = text_field(input, "e")?;
    let removed = string_array(input, "r")?;
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for harness in ["opencode", "pi"] {
        for model_id in &removed {
            let saved = saved_custom_model_id(endpoint_id, Some(harness), model_id);
            if seen.insert(saved.clone()) {
                out.push(Value::String(saved));
            }
        }
    }
    Ok(Value::Array(out))
}

fn model_version(name: &str) -> Option<Vec<f64>> {
    let bytes = name.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() {
        if !bytes[start].is_ascii_digit() {
            start += 1;
            continue;
        }
        let prev_blocked =
            start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.');
        if prev_blocked {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        while end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
            end += 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
        }
        let blocked = if end < bytes.len() {
            let next = bytes[end];
            if next.is_ascii_digit() || next == b'.' {
                true
            } else if matches!(next.to_ascii_lowercase(), b'b' | b'k' | b'm' | b't') {
                end + 1 >= bytes.len()
                    || !(bytes[end + 1].is_ascii_alphanumeric() || bytes[end + 1] == b'_')
            } else {
                false
            }
        } else {
            false
        };
        if blocked {
            start += 1;
            continue;
        }
        let token = &name[start..end];
        let mut parts: Vec<f64> = Vec::new();
        for piece in token.split('.') {
            match piece.parse::<f64>() {
                Ok(value) => parts.push(value),
                Err(_) => return None,
            }
        }
        return Some(parts);
    }
    None
}

fn compare_versions(left_name: &str, right_name: &str) -> f64 {
    let left = model_version(left_name);
    let right = model_version(right_name);
    match (left, right) {
        (None, None) => 0.0,
        (None, Some(_)) => 1.0,
        (Some(_), None) => -1.0,
        (Some(a), Some(b)) => {
            let span = a.len().max(b.len());
            for index in 0..span {
                let av = a.get(index).copied().unwrap_or(0.0);
                let bv = b.get(index).copied().unwrap_or(0.0);
                let difference = bv - av;
                if difference != 0.0 {
                    return difference;
                }
            }
            0.0
        }
    }
}

fn variant_parts() -> [&'static str; 9] {
    [
        "minimal", "low", "medium", "high", "xhigh", "max", "thinking", "latest", "preview",
    ]
}

fn split_model_parts(base: &str) -> Vec<String> {
    base.split(['-', '_', '/'])
        .map(|part| part.to_string())
        .collect()
}

fn is_version_like(part: &str) -> bool {
    let bytes = part.as_bytes();
    let mut index = 0usize;
    if index < bytes.len() && bytes[index] == b'v' {
        index += 1;
    }
    if index >= bytes.len() || !bytes[index].is_ascii_digit() {
        return false;
    }
    index += 1;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() && bytes[index] != b'.' {
            return false;
        }
        index += 1;
    }
    true
}

fn model_family(id: &str) -> Option<String> {
    let lowered = id
        .trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
        .to_lowercase();
    let (base, window) = if lowered.ends_with(']') {
        match lowered.rfind('[') {
            Some(open) => {
                let suffix = &lowered[open..];
                let inner = &suffix[1..suffix.len() - 1];
                if !inner.contains(']') {
                    (&lowered[..open], suffix)
                } else {
                    (lowered.as_str(), "")
                }
            }
            None => (lowered.as_str(), ""),
        }
    } else {
        (lowered.as_str(), "")
    };
    let variants = variant_parts();
    let parts: Vec<String> = split_model_parts(base)
        .into_iter()
        .filter(|part| {
            part.bytes().any(|byte| byte.is_ascii_lowercase())
                && !variants.contains(&part.as_str())
                && !is_version_like(part)
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(format!("{}{window}", parts.join("-")))
    }
}

fn model_variant(id: &str) -> String {
    let variants = variant_parts();
    let mut parts: Vec<String> = split_model_parts(&id.to_lowercase())
        .into_iter()
        .filter(|part| variants.contains(&part.as_str()))
        .collect();
    parts.sort();
    parts.join("-")
}

struct FamilyEntry {
    index: usize,
    id: String,
    version_name: String,
}

fn newest_of_family_index(models: &[Value], model_id: &str) -> Option<usize> {
    let family = model_family(model_id)?;
    let variant = model_variant(model_id);
    let mut candidates: Vec<FamilyEntry> = Vec::new();
    for (index, item) in models.iter().enumerate() {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        if model_family(id).as_deref() == Some(family.as_str()) {
            let after_slash = match name.rfind('/') {
                Some(position) => name[position + 1..].to_string(),
                None => name.to_string(),
            };
            candidates.push(FamilyEntry {
                index,
                id: id.to_string(),
                version_name: after_slash,
            });
        }
    }
    candidates.sort_by(|left, right| {
        let compared = compare_versions(&left.version_name, &right.version_name);
        let ordering = compared
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal);
        if ordering != std::cmp::Ordering::Equal {
            return ordering;
        }
        let left_diff = (model_variant(&left.id) != variant) as i64;
        let right_diff = (model_variant(&right.id) != variant) as i64;
        left_diff.cmp(&right_diff)
    });
    candidates.first().map(|entry| entry.index)
}

fn effort_variant(models: &[Value], model_id: &str) -> Option<(usize, String)> {
    for (index, model) in models.iter().enumerate() {
        let Some(record) = model.as_object() else {
            continue;
        };
        if record.get("reasoningEffortConfigurable") == Some(&Value::Bool(false)) {
            continue;
        }
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            continue;
        };
        let prefix = format!("{id}-");
        let Some(suffix) = model_id.strip_prefix(&prefix) else {
            continue;
        };
        let found = record
            .get("supportedReasoningEfforts")
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .find(|candidate| *candidate == suffix)
            });
        if let Some(effort) = found {
            return Some((index, effort.to_string()));
        }
    }
    None
}

fn op_off_list_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text_field(input, "p")?;
    let agent = array_field(input, "a")?;
    if agent.len() < 2 {
        return Err(invalid());
    }
    let agent_model = agent[0].as_str().ok_or_else(invalid)?;
    let agent_effort = agent[1].as_str().ok_or_else(invalid)?;
    let provider_account = agent
        .get(2)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let listed = array_field(input, "l")?;
    let default_model = input.get("d").filter(|value| value.is_object());
    let efforts: Vec<String> = REASONING_EFFORTS
        .iter()
        .map(|effort| effort.to_string())
        .collect();
    let variant = if provider == "acp" {
        None
    } else {
        effort_variant(listed, agent_model)
    };
    let family_index = if provider == "acp" || variant.is_some() {
        None
    } else {
        newest_of_family_index(listed, agent_model)
    };
    let variant_model = variant.as_ref().and_then(|(index, _)| listed.get(*index));
    let family_model = family_index.and_then(|index| listed.get(index));
    let matched: Option<&Value> = if variant.is_some() {
        variant_model
    } else if family_model.is_some() {
        family_model
    } else if provider == "acp" {
        listed.iter().find(|option| {
            let Some(id) = option.get("id").and_then(Value::as_str) else {
                return false;
            };
            same_custom_agent(id, agent_model) && !is_default_custom_agent_model(id)
        })
    } else {
        None
    };
    let needs_backup = matched.is_none() && provider != "acp";
    let target = matched.or_else(|| {
        if provider == "acp" {
            None
        } else {
            default_model
        }
    });
    let family_effort: Option<String> = if let Some(family) = family_model {
        if family.get("reasoningEffortConfigurable") == Some(&Value::Bool(false)) {
            None
        } else {
            let model_effort = effort_in_model_id(agent_model, &efforts);
            let agent_effort = Some(agent_effort.to_string());
            let supported: Vec<&str> = family
                .get("supportedReasoningEfforts")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            [model_effort, agent_effort]
                .into_iter()
                .flatten()
                .find(|effort| supported.contains(&effort.as_str()))
        }
    } else {
        None
    };
    let variant_effort = variant.as_ref().map(|(_, effort)| effort.clone());
    let target_output = match target {
        Some(model) => {
            let id = model
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let default_effort = model
                .get("defaultReasoningEffort")
                .and_then(Value::as_str)
                .map(str::to_string);
            let effort = variant_effort
                .or(family_effort)
                .or(default_effort)
                .unwrap_or_default();
            json!({ "id": id, "reasoningEffort": effort })
        }
        None => Value::Null,
    };
    let mut removed = Map::new();
    removed.insert("provider".to_string(), Value::String(provider.to_string()));
    removed.insert("model".to_string(), Value::String(agent_model.to_string()));
    if let Some(account) = provider_account {
        removed.insert(
            "providerAccountId".to_string(),
            Value::String(account.to_string()),
        );
    }
    Ok(json!({
        "variant": variant.is_some(),
        "needsBackup": needs_backup,
        "target": target_output,
        "removed": Value::Object(removed)
    }))
}

fn flow_op(op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert(
        "op".to_string(),
        Value::String(format!("workflowsFlow.{op}")),
    );
    let result = crate::workflows_flow::run(Value::Object(fields))?;
    result.get("value").cloned().ok_or_else(invalid)
}

fn node_field_text(node: &Map<String, Value>, name: &str) -> String {
    node.get("fields")
        .and_then(Value::as_object)
        .and_then(|fields| opt_text(fields, name))
        .unwrap_or("")
        .to_string()
}

fn object_value(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn field_clone(input: &Map<String, Value>, key: &str) -> Result<Value, String> {
    input.get(key).cloned().ok_or_else(invalid)
}

fn op_flow_agent_run_context(input: &Map<String, Value>) -> Result<Value, String> {
    let step = object_field(input, "s")?;
    let run = object_value(input.get("r"));
    let mut fields = Map::new();
    fields.insert("stepId".to_string(), field_clone(step, "id")?);
    fields.insert(
        "runId".to_string(),
        step.get("runId").cloned().unwrap_or(Value::Null),
    );
    fields.insert("workflowId".to_string(), field_clone(step, "workflowId")?);
    fields.insert(
        "title".to_string(),
        input.get("t").cloned().unwrap_or(Value::Null),
    );
    fields.insert("runPresent".to_string(), Value::Bool(run.is_some()));
    fields.insert(
        "runScheduledFor".to_string(),
        run.and_then(|value| value.get("scheduledFor"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert(
        "runStartedAt".to_string(),
        run.and_then(|value| value.get("startedAt"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert("stepCreatedAt".to_string(), field_clone(step, "createdAt")?);
    flow_op("agentRunContext", fields)
}

fn op_flow_trigger_output_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let node = object_field(input, "n")?;
    let run = object_value(input.get("r"));
    let mut fields = Map::new();
    fields.insert(
        "payload".to_string(),
        run.and_then(|value| value.get("payload"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert("runPresent".to_string(), Value::Bool(run.is_some()));
    fields.insert(
        "triggerField".to_string(),
        Value::String(node_field_text(node, "trigger")),
    );
    let result = flow_op("triggerOutputPlan", fields)?;
    Ok(match result.get("kind").and_then(Value::as_str) {
        Some("payload") => json!({
            "k": "p",
            "t": result.get("text").cloned().unwrap_or_else(|| Value::String(String::new())),
        }),
        Some("schedule") => json!({ "k": "s" }),
        _ => json!({ "k": "e" }),
    })
}

fn op_flow_queue_shown(input: &Map<String, Value>) -> Result<Value, String> {
    let step = object_field(input, "s")?;
    let mut fields = Map::new();
    fields.insert("instance".to_string(), field_clone(input, "i")?);
    fields.insert("stepId".to_string(), field_clone(step, "id")?);
    fields.insert("kind".to_string(), field_clone(step, "kind")?);
    fields.insert("status".to_string(), field_clone(step, "status")?);
    let has_delivery = step
        .get("deliveryId")
        .map(|value| !value.is_null())
        .unwrap_or(true);
    fields.insert("hasDelivery".to_string(), Value::Bool(has_delivery));
    fields.insert(
        "deliveryStatus".to_string(),
        input.get("d").cloned().unwrap_or(Value::Null),
    );
    flow_op("queueShown", fields)
}

fn op_flow_queue_settle(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("instance".to_string(), field_clone(input, "i")?);
    fields.insert("stepId".to_string(), field_clone(input, "s")?);
    flow_op("queueSettle", fields)
}

fn op_flow_queue_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("instance".to_string(), field_clone(input, "i")?);
    fields.insert("stepId".to_string(), field_clone(input, "s")?);
    fields.insert("status".to_string(), field_clone(input, "t")?);
    flow_op("queueDelivery", fields)
}

fn op_flow_queue_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("instance".to_string(), field_clone(input, "i")?);
    flow_op("queueIds", fields)
}

fn op_flow_paid_add(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("instance".to_string(), field_clone(input, "i")?);
    fields.insert("stepId".to_string(), field_clone(input, "s")?);
    flow_op("paidAdd", fields)
}

fn op_flow_paid_delete(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("instance".to_string(), field_clone(input, "i")?);
    fields.insert("stepId".to_string(), field_clone(input, "s")?);
    flow_op("paidDelete", fields)
}

fn op_flow_paid_has(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("instance".to_string(), field_clone(input, "i")?);
    fields.insert("stepId".to_string(), field_clone(input, "s")?);
    flow_op("paidHas", fields)
}

fn op_flow_github_send_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let record = object_value(input.get("r"));
    let mut fields = Map::new();
    fields.insert("recordPresent".to_string(), Value::Bool(record.is_some()));
    fields.insert(
        "recordStatus".to_string(),
        record
            .and_then(|value| value.get("status"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert(
        "recordStepId".to_string(),
        record
            .and_then(|value| value.get("stepId"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert("stepId".to_string(), field_clone(input, "s")?);
    fields.insert(
        "repeatable".to_string(),
        Value::Bool(input.get("p") == Some(&Value::Bool(true))),
    );
    flow_op("githubSendDecision", fields)
}

fn op_flow_github_offline_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let triggers = array_field(input, "t")?;
    let mut mapped = Vec::with_capacity(triggers.len());
    for trigger in triggers {
        let record = object(trigger)?;
        let node = record
            .get("node")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        mapped.push(json!({
            "workflowId": field_clone(record, "workflowId")?,
            "nodeId": field_clone(node, "id")?,
            "event": field_clone(record, "event")?,
        }));
    }
    let mut fields = Map::new();
    fields.insert("triggers".to_string(), Value::Array(mapped));
    flow_op("githubOfflinePlan", fields)
}

fn op_flow_github_action_key(input: &Map<String, Value>) -> Result<Value, String> {
    let step = object_field(input, "s")?;
    let steps = array_field(input, "r")?;
    let mut run_steps = Vec::with_capacity(steps.len());
    for entry in steps {
        let record = object(entry)?;
        run_steps.push(json!({
            "id": record.get("id").cloned().unwrap_or(Value::Null),
            "nodeId": record.get("nodeId").cloned().unwrap_or(Value::Null),
            "status": record.get("status").cloned().unwrap_or(Value::Null),
        }));
    }
    let mut fields = Map::new();
    fields.insert("stepId".to_string(), field_clone(step, "id")?);
    fields.insert(
        "runId".to_string(),
        step.get("runId").cloned().unwrap_or(Value::Null),
    );
    fields.insert("nodeId".to_string(), field_clone(step, "nodeId")?);
    fields.insert("runSteps".to_string(), Value::Array(run_steps));
    flow_op("githubActionKey", fields)
}

fn op_flow_step_create_meta(input: &Map<String, Value>) -> Result<Value, String> {
    let failed = object_value(input.get("f"));
    let node = object_field(input, "n")?;
    let mut fields = Map::new();
    fields.insert("failedPresent".to_string(), Value::Bool(failed.is_some()));
    fields.insert(
        "failedRunId".to_string(),
        failed
            .and_then(|value| value.get("runId"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert(
        "failedKind".to_string(),
        failed
            .and_then(|value| value.get("kind"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert("nodeKind".to_string(), field_clone(node, "kind")?);
    flow_op("stepCreateMeta", fields)
}

fn op_flow_begin_start_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let from = object_value(input.get("f"));
    let detail = object_field(input, "d")?;
    let mut fields = Map::new();
    fields.insert("fromPresent".to_string(), Value::Bool(from.is_some()));
    fields.insert(
        "fromKind".to_string(),
        from.and_then(|value| value.get("kind"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert(
        "fromId".to_string(),
        from.and_then(|value| value.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert(
        "needsNewerApp".to_string(),
        Value::Bool(
            detail
                .get("needsNewerApp")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
    );
    flow_op("beginStartPlan", fields)
}

fn op_flow_begin_scope_check(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert(
        "unsupported".to_string(),
        Value::Bool(input.get("u") == Some(&Value::Bool(true))),
    );
    flow_op("beginScopeCheck", fields)
}

fn op_flow_reused_step_plans(input: &Map<String, Value>) -> Result<Value, String> {
    let workflow_id = field_clone(input, "w")?;
    let run_id = field_clone(input, "r")?;
    let node_ids = array_field(input, "n")?;
    let pairs = array_field(input, "p")?;
    let mut previous = HashMap::new();
    for pair in pairs {
        let entry = pair.as_array().ok_or_else(invalid)?;
        if entry.len() != 2 {
            return Err(invalid());
        }
        let key = entry[0].as_str().ok_or_else(invalid)?.to_string();
        previous.insert(key, entry[1].clone());
    }
    let mut reused = Vec::with_capacity(node_ids.len());
    for node_id in node_ids {
        let key = node_id.as_str().ok_or_else(invalid)?;
        reused.push(json!({
            "nodeId": node_id,
            "earlier": previous.get(key).cloned().unwrap_or(Value::Null),
        }));
    }
    let mut fields = Map::new();
    fields.insert("workflowId".to_string(), workflow_id);
    fields.insert("runId".to_string(), run_id);
    fields.insert("reused".to_string(), Value::Array(reused));
    flow_op("reusedStepPlans", fields)
}

fn op_flow_execute_output_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let node = object_field(input, "n")?;
    let mut fields = Map::new();
    fields.insert("kind".to_string(), Value::String("output".to_string()));
    fields.insert(
        "target".to_string(),
        Value::String(node_field_text(node, "target")),
    );
    fields.insert("checkPresent".to_string(), Value::Bool(false));
    fields.insert("checkValid".to_string(), Value::Bool(false));
    fields.insert("checkPasses".to_string(), Value::Bool(false));
    let result = flow_op("executePlan", fields)?;
    Ok(result.get("action").cloned().unwrap_or(Value::Null))
}

fn op_flow_resume_output_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let output = object_value(input.get("o"));
    let mut fields = Map::new();
    fields.insert("outputPresent".to_string(), Value::Bool(output.is_some()));
    fields.insert(
        "status".to_string(),
        output
            .and_then(|value| value.get("status"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert(
        "reason".to_string(),
        output
            .and_then(|value| value.get("reason"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    fields.insert("input".to_string(), field_clone(input, "i")?);
    flow_op("resumeOutputPlan", fields)
}

fn op_flow_resumes_paid_media(input: &Map<String, Value>) -> Result<Value, String> {
    let step = object_field(input, "s")?;
    let node = object_value(input.get("n"));
    let model = node
        .and_then(|value| value.get("fields"))
        .and_then(Value::as_object)
        .and_then(|fields| fields.get("model"))
        .and_then(Value::as_str);
    let mut fields = Map::new();
    fields.insert("kind".to_string(), field_clone(step, "kind")?);
    fields.insert("status".to_string(), field_clone(step, "status")?);
    fields.insert("nodePresent".to_string(), Value::Bool(node.is_some()));
    fields.insert(
        "model".to_string(),
        model.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    flow_op("resumesPaidMedia", fields)
}

fn op_flow_send_chat_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    if let Some(error) = input.get("e").and_then(Value::as_str) {
        fields.insert("hasError".to_string(), Value::Bool(true));
        fields.insert("error".to_string(), Value::String(error.to_string()));
        fields.insert("action".to_string(), Value::String(String::new()));
        fields.insert("emoji".to_string(), Value::String(String::new()));
        fields.insert("text".to_string(), Value::String(String::new()));
        fields.insert("connectionOn".to_string(), Value::Bool(false));
    } else {
        let send = object_field(input, "s")?;
        let action = text_field(send, "action")?;
        let react = action == "react";
        fields.insert("hasError".to_string(), Value::Bool(false));
        fields.insert("error".to_string(), Value::String(String::new()));
        fields.insert("action".to_string(), Value::String(action.to_string()));
        fields.insert(
            "emoji".to_string(),
            if react {
                send.get("emoji")
                    .cloned()
                    .unwrap_or_else(|| Value::String(String::new()))
            } else {
                Value::String(String::new())
            },
        );
        fields.insert(
            "text".to_string(),
            if react {
                Value::String(String::new())
            } else {
                send.get("text")
                    .cloned()
                    .unwrap_or_else(|| Value::String(String::new()))
            },
        );
        fields.insert(
            "connectionOn".to_string(),
            Value::Bool(input.get("c") == Some(&Value::Bool(true))),
        );
    }
    flow_op("sendChatPlan", fields)
}

fn op_flow_step_execute_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let step = object_field(input, "s")?;
    let has_delivery = step
        .get("deliveryId")
        .map(|value| !value.is_null())
        .unwrap_or(true);
    let mut fields = Map::new();
    fields.insert("status".to_string(), field_clone(step, "status")?);
    fields.insert("hasDeliveryId".to_string(), Value::Bool(has_delivery));
    fields.insert(
        "working".to_string(),
        Value::Bool(input.get("w") == Some(&Value::Bool(true))),
    );
    flow_op("stepExecutePlan", fields)
}

fn op_flow_agent_task_text(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("task".to_string(), field_clone(input, "t")?);
    match input.get("a").and_then(Value::as_str) {
        Some(answer_ask) => {
            fields.insert("hasFields".to_string(), Value::Bool(true));
            fields.insert(
                "answerAsk".to_string(),
                Value::String(answer_ask.to_string()),
            );
        }
        None => {
            fields.insert("hasFields".to_string(), Value::Bool(false));
            fields.insert("answerAsk".to_string(), Value::String(String::new()));
        }
    }
    flow_op("agentTaskText", fields)
}

fn op_flow_post_result_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let result = object_field(input, "r")?;
    let posted = result.contains_key("posted");
    let mut fields = Map::new();
    fields.insert("posted".to_string(), Value::Bool(posted));
    fields.insert(
        "failure".to_string(),
        if posted {
            Value::Null
        } else {
            result.get("failure").cloned().unwrap_or(Value::Null)
        },
    );
    flow_op("postResultPlan", fields)
}

fn op_flow_channel_note_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let node = object_field(input, "n")?;
    let mut fields = Map::new();
    fields.insert(
        "channelId".to_string(),
        Value::String(node_field_text(node, "channelId")),
    );
    fields.insert("input".to_string(), field_clone(input, "i")?);
    fields.insert(
        "hasChannelPost".to_string(),
        Value::Bool(input.get("h") == Some(&Value::Bool(true))),
    );
    flow_op("channelNotePlan", fields)
}

fn op_flow_channel_post_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("posted".to_string(), field_clone(input, "p")?);
    flow_op("channelPostOutcome", fields)
}

fn op_flow_start_step_input_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let plan = object_field(input, "p")?;
    let mut fields = Map::new();
    let inputs_null = plan.get("inputs").map(Value::is_null).unwrap_or(false);
    fields.insert("inputsNull".to_string(), Value::Bool(inputs_null));
    fields.insert(
        "failedPresent".to_string(),
        Value::Bool(object_value(input.get("f")).is_some()),
    );
    flow_op("startStepInputPlan", fields)
}

fn op_flow_run_end_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("status".to_string(), field_clone(input, "s")?);
    fields.insert("source".to_string(), field_clone(input, "o")?);
    fields.insert(
        "hasGithubItem".to_string(),
        Value::Bool(input.get("g") == Some(&Value::Bool(true))),
    );
    flow_op("runEndPlan", fields)
}

fn op_flow_latest_steps(input: &Map<String, Value>) -> Result<Value, String> {
    let steps = array_field(input, "s")?.clone();
    let mut fields = Map::new();
    fields.insert("steps".to_string(), Value::Array(steps.clone()));
    fields.insert(
        "statusFilter".to_string(),
        input.get("f").cloned().unwrap_or(Value::Null),
    );
    let pairs = flow_op("latestSteps", fields)?;
    let mut by_id: HashMap<String, Value> = HashMap::new();
    for step in &steps {
        if let Some(record) = step.as_object()
            && let Some(id) = record.get("id").and_then(Value::as_str)
        {
            by_id.insert(id.to_string(), step.clone());
        }
    }
    let mut out = Vec::new();
    if let Some(rows) = pairs.as_array() {
        for row in rows {
            let Some(entry) = row.as_array() else {
                continue;
            };
            if entry.len() != 2 {
                continue;
            }
            let Some(node_id) = entry[0].as_str() else {
                continue;
            };
            let Some(step_id) = entry[1].as_str() else {
                continue;
            };
            if let Some(step) = by_id.get(step_id) {
                out.push(json!([node_id, step]));
            }
        }
    }
    Ok(Value::Array(out))
}

fn op_flow_stop_now_skip(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert(
        "paid".to_string(),
        Value::Bool(input.get("p") == Some(&Value::Bool(true))),
    );
    fields.insert(
        "working".to_string(),
        Value::Bool(input.get("w") == Some(&Value::Bool(true))),
    );
    fields.insert(
        "resumesPaid".to_string(),
        Value::Bool(input.get("r") == Some(&Value::Bool(true))),
    );
    flow_op("stopNowSkip", fields)
}

fn op_flow_answer_gap_key(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert(
        "setup".to_string(),
        Value::Bool(input.get("s") == Some(&Value::Bool(true))),
    );
    flow_op("answerGapKey", fields)
}

fn op_flow_media_paths_supported(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("paths".to_string(), field_clone(input, "p")?);
    flow_op("mediaPathsSupported", fields)
}

fn op_flow_github_chain_too_long(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("count".to_string(), field_clone(input, "c")?);
    flow_op("githubChainTooLong", fields)
}

fn collect_guidance(guidance: &[Value], indices: &[usize]) -> Vec<Value> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for index in indices {
        let Some(items) = guidance.get(*index).and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            let Some(text) = item.as_str() else {
                continue;
            };
            if seen.insert(text.to_string()) {
                out.push(Value::String(text.to_string()));
            }
        }
    }
    out
}

fn indices_from_array(values: Option<&Value>) -> Vec<usize> {
    values
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_u64)
                .map(|value| value as usize)
                .collect()
        })
        .unwrap_or_default()
}

fn op_discover_tools(input: &Map<String, Value>) -> Result<Value, String> {
    let catalog = array_field(input, "c")?.clone();
    let guidance = input
        .get("g")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tool = text_field(input, "t")?;
    if tool == "tool_search" {
        let mut plan_input = Map::new();
        plan_input.insert("c".to_string(), Value::Array(catalog.clone()));
        plan_input.insert(
            "a".to_string(),
            input.get("a").cloned().unwrap_or(Value::Null),
        );
        for key in ["o", "b", "s"] {
            if let Some(value) = input.get(key) {
                plan_input.insert(key.to_string(), value.clone());
            }
        }
        let decision = op_search_plan(&plan_input)?;
        if decision.get("ok").and_then(Value::as_bool) != Some(true) {
            return Ok(json!({ "ok": false }));
        }
        let ready = indices_from_array(decision.get("ready"));
        let guidance_values = collect_guidance(&guidance, &ready);
        let is_workflow_search = decision
            .get("isWorkflowSearch")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut response_input = Map::new();
        response_input.insert("c".to_string(), Value::Array(catalog));
        response_input.insert("d".to_string(), decision);
        response_input.insert("w".to_string(), Value::Bool(is_workflow_search));
        response_input.insert(
            "b".to_string(),
            input.get("b").cloned().unwrap_or(Value::Null),
        );
        response_input.insert("g".to_string(), Value::Array(guidance_values));
        response_input.insert(
            "n".to_string(),
            input.get("n").cloned().unwrap_or(Value::Null),
        );
        response_input.insert(
            "s".to_string(),
            input.get("d").cloned().unwrap_or(Value::Null),
        );
        let response = op_search_response(&response_input)?;
        return Ok(json!({ "ok": true, "r": response }));
    }
    let mut plan_input = Map::new();
    plan_input.insert(
        "a".to_string(),
        input.get("a").cloned().unwrap_or(Value::Null),
    );
    plan_input.insert("c".to_string(), Value::Array(catalog.clone()));
    let plan = op_describe_plan(&plan_input)?;
    if plan.get("ok").and_then(Value::as_bool) != Some(true) {
        return Ok(json!({ "ok": false }));
    }
    let resolved = indices_from_array(plan.get("resolved"));
    let missing = plan
        .get("missing")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    if resolved.is_empty() {
        return Ok(json!({ "ok": true, "m": missing }));
    }
    let guidance_values = collect_guidance(&guidance, &resolved);
    let mut response_input = Map::new();
    response_input.insert("c".to_string(), Value::Array(catalog));
    response_input.insert(
        "r".to_string(),
        Value::Array(
            resolved
                .iter()
                .map(|index| Value::from(*index as u64))
                .collect(),
        ),
    );
    response_input.insert("g".to_string(), Value::Array(guidance_values));
    response_input.insert("m".to_string(), missing.clone());
    response_input.insert(
        "n".to_string(),
        input.get("n").cloned().unwrap_or(Value::Null),
    );
    let response = op_describe_response(&response_input)?;
    Ok(json!({ "ok": true, "r": response, "m": missing }))
}

fn op_gives_browser_schemas(input: &Map<String, Value>) -> Result<Value, String> {
    let tools = array_field(input, "t")?;
    let prefix = format!("{}.", text_field(input, "p")?);
    let found = tools.iter().any(|tool| {
        let Some(record) = tool.as_object() else {
            return false;
        };
        record.contains_key("inputSchema")
            && record
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| name.starts_with(&prefix))
    });
    Ok(Value::Bool(found))
}

fn op_deferred_call_context(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = input.get("a").and_then(Value::as_object);
    let named = raw.and_then(|record| {
        if record.contains_key("name") {
            record.get("name")
        } else {
            record.get("tool")
        }
    });
    let bridged = raw.and_then(|record| {
        let field = if record.contains_key("name") {
            record.get("name")
        } else if record.contains_key("tool") {
            record.get("tool")
        } else {
            None
        };
        field.and_then(Value::as_str)
    });
    let is_discovery = named.and_then(Value::as_str).is_some_and(|name| {
        let qualified = qualified_tool_name(name);
        matches!(
            qualified.strip_prefix("openbot.tool_"),
            Some("search" | "describe")
        )
    });
    let catalog = array_field(input, "c")?;
    let named_in_catalog = bridged.is_some_and(|name| {
        let qualified = qualified_tool_name(name);
        catalog
            .iter()
            .any(|entry| entry.get("name").and_then(Value::as_str) == Some(qualified.as_str()))
    });
    Ok(json!({ "d": is_discovery, "n": named_in_catalog }))
}

fn op_flow_send_output_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let node = object_field(input, "n")?;
    let mut fields = Map::new();
    fields.insert(
        "connectionId".to_string(),
        Value::String(node_field_text(node, "connectionId")),
    );
    fields.insert(
        "placeId".to_string(),
        Value::String(node_field_text(node, "placeId")),
    );
    fields.insert("input".to_string(), field_clone(input, "i")?);
    fields.insert(
        "connectionOn".to_string(),
        Value::Bool(input.get("o") == Some(&Value::Bool(true))),
    );
    flow_op("sendOutputPlan", fields)
}

fn op_flow_github_first_matching_fact(input: &Map<String, Value>) -> Result<Value, String> {
    let candidates = array_field(input, "c")?;
    let mut mapped = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let record = object(candidate)?;
        mapped.push(json!({
            "present": record.get("p").cloned().unwrap_or(Value::Bool(false)),
            "matches": record.get("m").cloned().unwrap_or(Value::Bool(false)),
            "filterRefuses": record.get("f").cloned().unwrap_or(Value::Bool(false)),
        }));
    }
    let mut fields = Map::new();
    fields.insert("candidates".to_string(), Value::Array(mapped));
    flow_op("githubFirstMatchingFact", fields)
}

fn custom_state_op(op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert(
        "op".to_string(),
        Value::String(format!("customEndpointsState.{op}")),
    );
    let result = crate::custom_endpoints_state::run(Value::Object(fields))?;
    result.get("value").cloned().ok_or_else(invalid)
}

fn op_custom_record_pending_moves(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let endpoint_id = text_field(input, "e")?;
    let from = text_field(input, "f")?;
    let to = text_field(input, "t")?;
    let agents = array_field(input, "a")?;
    let mut agent_ids = Vec::new();
    for agent in agents {
        let record = object(agent)?;
        let provider = opt_text(record, "provider").unwrap_or("");
        let model = opt_text(record, "model").unwrap_or("");
        if provider == from && endpoint_of_model(model) == Some(endpoint_id) {
            if let Some(id) = record.get("id").and_then(Value::as_str) {
                agent_ids.push(Value::String(id.to_string()));
            }
        }
    }
    if !agent_ids.is_empty() {
        custom_state_op(
            "recordPendingMoves",
            json!({
                "instance": instance,
                "endpointId": endpoint_id,
                "harness": to,
                "agentIds": agent_ids,
            })
            .as_object()
            .cloned()
            .ok_or_else(invalid)?,
        )?;
    }
    Ok(Value::Null)
}

fn op_custom_begin_change(input: &Map<String, Value>) -> Result<Value, String> {
    custom_state_op(
        "beginChange",
        json!({
            "instance": field_clone(input, "i")?,
            "endpointId": field_clone(input, "e")?,
            "harness": field_clone(input, "h")?,
            "currentHarness": input.get("c").cloned().unwrap_or(Value::Null),
        })
        .as_object()
        .cloned()
        .ok_or_else(invalid)?,
    )
}

fn op_custom_rollback_change(input: &Map<String, Value>) -> Result<Value, String> {
    custom_state_op(
        "rollbackChange",
        json!({
            "instance": field_clone(input, "i")?,
            "endpointId": field_clone(input, "e")?,
            "previous": field_clone(input, "p")?,
        })
        .as_object()
        .cloned()
        .ok_or_else(invalid)?,
    )?;
    Ok(Value::Null)
}

fn op_custom_commit_change(input: &Map<String, Value>) -> Result<Value, String> {
    custom_state_op(
        "commitChange",
        json!({
            "instance": field_clone(input, "i")?,
            "revision": field_clone(input, "r")?,
        })
        .as_object()
        .cloned()
        .ok_or_else(invalid)?,
    )?;
    Ok(Value::Null)
}

fn op_custom_clear_released(input: &Map<String, Value>) -> Result<Value, String> {
    custom_state_op(
        "clearReleased",
        json!({
            "instance": field_clone(input, "i")?,
            "harness": field_clone(input, "h")?,
            "revision": field_clone(input, "r")?,
        })
        .as_object()
        .cloned()
        .ok_or_else(invalid)?,
    )
}

fn agent_field<'a>(agent: &'a Map<String, Value>, key: &str) -> &'a str {
    agent.get(key).and_then(Value::as_str).unwrap_or("")
}

fn pending_move_valid(
    instance: &Value,
    agent: &Map<String, Value>,
    harnesses: &Map<String, Value>,
) -> Result<Option<Value>, String> {
    let agent_id = agent_field(agent, "id");
    let mut fields = Map::new();
    fields.insert("instance".to_string(), instance.clone());
    fields.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    let move_value = custom_state_op("peekPendingMove", fields.clone())?;
    let Some(move_record) = move_value.as_object() else {
        return Ok(None);
    };
    let move_harness = move_record
        .get("harness")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let move_endpoint = move_record
        .get("endpointId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let provider = agent_field(agent, "provider");
    let model = agent_field(agent, "model");
    let endpoint_harness = harnesses.get(move_endpoint).and_then(Value::as_str);
    let valid = provider != move_harness
        && endpoint_of_model(model) == Some(move_endpoint)
        && endpoint_harness == Some(move_harness);
    if valid {
        Ok(Some(move_value))
    } else {
        custom_state_op("deletePendingMove", fields)?;
        Ok(None)
    }
}

fn listed_models_for(
    agent: &Map<String, Value>,
    models: &[Value],
    accounts: &Map<String, Value>,
) -> Option<Vec<Value>> {
    let account_id = agent_field(agent, "providerAccountId");
    match accounts.get(account_id) {
        Some(Value::Bool(false)) | None => Some(models.to_vec()),
        Some(Value::Null) => None,
        Some(Value::Array(list)) => {
            if list.is_empty() {
                return None;
            }
            let mut out = models.to_vec();
            for candidate in list {
                let candidate_id = candidate.get("id").and_then(Value::as_str);
                let present = models
                    .iter()
                    .any(|option| option.get("id").and_then(Value::as_str) == candidate_id);
                if !present {
                    out.push(candidate.clone());
                }
            }
            Some(out)
        }
        Some(_) => Some(models.to_vec()),
    }
}

fn limit_set(input: &Map<String, Value>) -> Result<Option<HashSet<String>>, String> {
    match input.get("l") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            let mut set = HashSet::new();
            for item in items {
                set.insert(item.as_str().ok_or_else(invalid)?.to_string());
            }
            Ok(Some(set))
        }
        Some(_) => Err(invalid()),
    }
}

fn off_list_candidates(
    instance: &Value,
    provider: &str,
    agents: &[Value],
    models: &[Value],
    limit: &Option<HashSet<String>>,
    harnesses: &Map<String, Value>,
    accounts: &Map<String, Value>,
) -> Result<Vec<(Value, Vec<Value>)>, String> {
    let mut out = Vec::new();
    for agent_value in agents {
        let agent = object(agent_value)?;
        if agent_field(agent, "provider") != provider {
            continue;
        }
        if let Some(limit) = limit {
            if !limit.contains(agent_field(agent, "id")) {
                continue;
            }
        }
        let Some(listed) = listed_models_for(agent, models, accounts) else {
            continue;
        };
        let model = agent_field(agent, "model");
        if listed
            .iter()
            .any(|option| option.get("id").and_then(Value::as_str) == Some(model))
        {
            continue;
        }
        if pending_move_valid(instance, agent, harnesses)?.is_some() {
            continue;
        }
        out.push((agent_value.clone(), listed));
    }
    Ok(out)
}

fn harness_map(input: &Map<String, Value>) -> Map<String, Value> {
    input
        .get("x")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn account_map(input: &Map<String, Value>) -> Map<String, Value> {
    input
        .get("c")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn op_custom_pending_endpoint_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let agents = array_field(input, "a")?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for agent_value in agents {
        let agent = object(agent_value)?;
        let move_value = custom_state_op(
            "peekPendingMove",
            json!({
                "instance": instance.clone(),
                "agentId": agent_field(agent, "id"),
            })
            .as_object()
            .cloned()
            .ok_or_else(invalid)?,
        )?;
        if let Some(record) = move_value.as_object() {
            if let Some(endpoint) = record.get("endpointId").and_then(Value::as_str) {
                if seen.insert(endpoint.to_string()) {
                    out.push(Value::String(endpoint.to_string()));
                }
            }
        }
    }
    Ok(Value::Array(out))
}

fn op_custom_off_list_batch(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let provider = text_field(input, "p")?;
    let agents = array_field(input, "a")?;
    let models = array_field(input, "m")?;
    if models.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    let limit = limit_set(input)?;
    let harnesses = harness_map(input);
    let accounts = account_map(input);
    let candidates = off_list_candidates(
        &instance, provider, agents, models, &limit, &harnesses, &accounts,
    )?;
    let default_id = opt_text(input, "d").unwrap_or("");
    let default_model = models
        .iter()
        .find(|option| option.get("id").and_then(Value::as_str) == Some(default_id))
        .or_else(|| models.first())
        .cloned();
    let Some(default_model) = default_model else {
        return Ok(Value::Array(Vec::new()));
    };
    let mut out = Vec::new();
    for (agent_value, listed) in candidates {
        let agent = object(&agent_value)?;
        let mut plan_input = Map::new();
        plan_input.insert("p".to_string(), Value::String(provider.to_string()));
        plan_input.insert(
            "a".to_string(),
            json!([
                agent_field(agent, "model"),
                agent_field(agent, "reasoningEffort"),
                agent
                    .get("providerAccountId")
                    .cloned()
                    .unwrap_or(Value::Null)
            ]),
        );
        plan_input.insert("l".to_string(), Value::Array(listed));
        plan_input.insert("d".to_string(), default_model.clone());
        let plan = op_off_list_plan(&plan_input)?;
        let target = plan
            .get("target")
            .and_then(Value::as_object)
            .map(|record| {
                json!({
                    "i": record.get("id").cloned().unwrap_or(Value::Null),
                    "e": record.get("reasoningEffort").cloned().unwrap_or(Value::Null),
                })
            })
            .unwrap_or(Value::Null);
        let compact = json!({
            "v": plan.get("variant").cloned().unwrap_or(Value::Bool(false)),
            "b": plan.get("needsBackup").cloned().unwrap_or(Value::Bool(false)),
            "t": target,
            "r": plan.get("removed").cloned().unwrap_or(Value::Null),
        });
        out.push(json!({ "a": agent_value, "p": compact }));
    }
    Ok(Value::Array(out))
}

fn op_custom_has_off_list(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let provider = text_field(input, "p")?;
    let agents = array_field(input, "a")?;
    let models = array_field(input, "m")?;
    if models.is_empty() {
        return Ok(Value::Bool(false));
    }
    let limit = None;
    let harnesses = harness_map(input);
    let accounts = account_map(input);
    let candidates = off_list_candidates(
        &instance, provider, agents, models, &limit, &harnesses, &accounts,
    )?;
    Ok(Value::Bool(!candidates.is_empty()))
}

fn op_custom_unlisted_twice_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let provider = text_field(input, "p")?;
    let agents = array_field(input, "a")?;
    let models = array_field(input, "m")?;
    if models.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    let limit = None;
    let harnesses = harness_map(input);
    let accounts = account_map(input);
    let candidates = off_list_candidates(
        &instance, provider, agents, models, &limit, &harnesses, &accounts,
    )?;
    let mut off_list: HashMap<String, String> = HashMap::new();
    for (agent_value, _) in candidates {
        let agent = object(&agent_value)?;
        off_list.insert(
            agent_field(agent, "id").to_string(),
            agent_field(agent, "model").to_string(),
        );
    }
    let mut entries = Vec::new();
    for agent_value in agents {
        let agent = object(agent_value)?;
        if agent_field(agent, "provider") != provider {
            continue;
        }
        let id = agent_field(agent, "id");
        let unlisted = off_list
            .get(id)
            .map(|model| Value::String(model.clone()))
            .unwrap_or(Value::Null);
        entries.push(json!({ "agentId": id, "unlistedModel": unlisted }));
    }
    custom_state_op(
        "unlistedTwice",
        json!({ "instance": instance, "entries": entries })
            .as_object()
            .cloned()
            .ok_or_else(invalid)?,
    )
}

fn op_custom_release_models_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let endpoint_id = text_field(input, "e")?;
    let removed = string_array(input, "r")?;
    let agents = array_field(input, "a")?;
    let available = array_field(input, "m")?;
    let mut removed_input = Map::new();
    removed_input.insert("e".to_string(), Value::String(endpoint_id.to_string()));
    removed_input.insert(
        "r".to_string(),
        Value::Array(removed.into_iter().map(Value::String).collect()),
    );
    let removed_value = op_removed_model_ids(&removed_input)?;
    let removed_ids: HashSet<String> = removed_value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let remaining: Vec<Value> = available
        .iter()
        .filter(|option| {
            option
                .get("id")
                .and_then(Value::as_str)
                .map_or(true, |id| !removed_ids.contains(id))
        })
        .cloned()
        .collect();
    let prefix = format!("{endpoint_id}/");
    let mut groups = Vec::new();
    for harness in ["opencode", "pi"] {
        let agents_for: Vec<Value> = agents
            .iter()
            .filter(|agent_value| {
                let Some(agent) = agent_value.as_object() else {
                    return false;
                };
                agent_field(agent, "provider") == harness
                    && removed_ids.contains(agent_field(agent, "model"))
            })
            .cloned()
            .collect();
        if agents_for.is_empty() {
            continue;
        }
        let target = remaining
            .iter()
            .find(|option| {
                option.get("provider").and_then(Value::as_str) == Some(harness)
                    && option
                        .get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.starts_with(&prefix))
            })
            .cloned()
            .unwrap_or(Value::Null);
        groups.push(json!({ "h": harness, "a": agents_for, "t": target }));
    }
    Ok(json!({ "r": remaining, "g": groups }))
}

fn op_custom_release_endpoint_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let endpoint_id = text_field(input, "e")?;
    let agents = array_field(input, "a")?;
    let harnesses = harness_map(input);
    let mut groups = Vec::new();
    for harness in ["opencode", "pi"] {
        let mut list = Vec::new();
        for agent_value in agents {
            let agent = object(agent_value)?;
            if agent_field(agent, "provider") != harness {
                continue;
            }
            let model = agent_field(agent, "model");
            let serves = custom_state_op(
                "serves",
                json!({
                    "instance": instance.clone(),
                    "modelId": model,
                    "provider": harness,
                })
                .as_object()
                .cloned()
                .ok_or_else(invalid)?,
            )?;
            let included = if serves != Value::Bool(true) {
                true
            } else {
                match pending_move_valid(&instance, agent, &harnesses)? {
                    Some(move_value) => {
                        move_value.get("endpointId").and_then(Value::as_str) == Some(endpoint_id)
                    }
                    None => false,
                }
            };
            if included {
                list.push(agent_value.clone());
            }
        }
        if !list.is_empty() {
            groups.push(json!([harness, list]));
        }
    }
    Ok(Value::Array(groups))
}

fn op_custom_harness_move_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let harness = text_field(input, "h")?;
    let agents = array_field(input, "a")?;
    let models = array_field(input, "m")?;
    let saved_entries = array_field(input, "s")?;
    let harnesses = harness_map(input);
    let mut out = Vec::new();
    for agent_value in agents {
        let agent = object(agent_value)?;
        let Some(move_value) = pending_move_valid(&instance, agent, &harnesses)? else {
            continue;
        };
        if move_value.get("harness").and_then(Value::as_str) != Some(harness) {
            continue;
        }
        let model = agent_field(agent, "model");
        let provider = agent_field(agent, "provider");
        let saved_ids = endpoint_of_model(model).and_then(|endpoint_id| {
            saved_entries.iter().find_map(|entry| {
                let pair = entry.as_array()?;
                if pair.len() != 2 {
                    return None;
                }
                if pair[0].as_str() != Some(endpoint_id) {
                    return None;
                }
                pair[1].get("modelIds").and_then(Value::as_array)
            })
        });
        let target_id = mapped_model_id(model, provider, harness, saved_ids);
        let Some(target) = models
            .iter()
            .find(|option| option.get("id").and_then(Value::as_str) == Some(target_id.as_str()))
        else {
            continue;
        };
        out.push(json!([agent_value, target]));
    }
    Ok(Value::Array(out))
}

fn op_custom_abandon_moves_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let harness = text_field(input, "h")?;
    let agents = array_field(input, "a")?;
    let harnesses = harness_map(input);
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for agent_value in agents {
        let agent = object(agent_value)?;
        let Some(move_value) = pending_move_valid(&instance, agent, &harnesses)? else {
            continue;
        };
        if move_value.get("harness").and_then(Value::as_str) != Some(harness) {
            continue;
        }
        custom_state_op(
            "deletePendingMove",
            json!({
                "instance": instance.clone(),
                "agentId": agent_field(agent, "id"),
            })
            .as_object()
            .cloned()
            .ok_or_else(invalid)?,
        )?;
        let provider = agent_field(agent, "provider").to_string();
        let id = Value::String(agent_field(agent, "id").to_string());
        if let Some((_, list)) = groups
            .iter_mut()
            .find(|(item, _)| item.as_str() == provider)
        {
            list.push(id);
        } else {
            groups.push((provider, vec![id]));
        }
    }
    Ok(Value::Array(
        groups
            .into_iter()
            .map(|(provider, ids)| json!([provider, ids]))
            .collect(),
    ))
}

fn op_custom_waiting_harness(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = field_clone(input, "i")?;
    let harness = text_field(input, "h")?;
    let agents = array_field(input, "a")?;
    let harnesses = harness_map(input);
    let mut found = false;
    for agent_value in agents {
        let agent = object(agent_value)?;
        let Some(move_value) = pending_move_valid(&instance, agent, &harnesses)? else {
            continue;
        };
        if move_value.get("harness").and_then(Value::as_str) == Some(harness) {
            found = true;
        }
    }
    Ok(Value::Bool(found))
}

const TEXT_W: &[&str] = &[
    "simple",
    "running",
    "refused",
    "done",
    "Native operation is unavailable.",
    "uncertain",
    "string",
    "error",
    "error.workflow.githubNotConnected",
    "error.workflow.outputUncertain",
    "problems",
    "discord",
    "missing",
    "failed",
    "github",
    "settle",
    "error.workflow.githubUncertain",
    "error.workflow.agentMissing",
    "sendChatPlan",
    "latestSteps",
    "queueSettle",
    "unwatched",
    "telegram",
    "message",
    "started",
    "stopped",
    "webhook",
    "refuse",
    "agent",
    "model",
    "react",
    "slack",
    "none",
    "The GitHub triggers could not be read for the GitHub route.",
    "A workflow image could not be cropped to its size.",
    "A Telegram message did not start a workflow run.",
    "A workflow output could not post into a channel.",
    "A Discord mention did not start a workflow run.",
    "A workflow GitHub output stopped with a defect.",
    "A workflow webhook request did not start a run.",
    "A workflow could not send a step to its agent.",
    "A Slack mention did not start a workflow run.",
    "A workflow output post stopped with a defect.",
    "A GitHub event did not start a workflow run.",
    "The scheduled workflow occurrence changed.",
    "A workflow step's delivery did not stop.",
    "error.workflow.outputChannelFailed",
    "A workflow output was not posted.",
    "error.workflow.mediaInputMissing",
    "error.workflow.nodeUnsupported",
    "error.workflow.agentStepEnded",
    "error.workflow.modelImageType",
    "Workflows.githubRepositories",
    "Workflows.settleFromDelivery",
    "error.workflow.handoffFailed",
    "error.workflow.sourceNotDone",
    "Workflows.resumeOutputStep",
    "error.workflow.interrupted",
    "error.workflow.nodeMissing",
    "error.workflow.stepMissing",
    "Workflows.githubLastEvent",
    "Workflows.modelStepImages",
    "Workflows.receiveTelegram",
    "Workflows.sendChannelNote",
    "error.backend.attachLimit",
    "error.workflow.newerSteps",
    "githubWatchedRepositories",
    "A workflow sweep failed.",
    "Workflows.inputFilePaths",
    "Workflows.listWithGraphs",
    "Workflows.receiveDiscord",
    "Workflows.receiveWebhook",
    "Workflows.restoreVersion",
    "Workflows.startScheduled",
    "Workflows.githubHistory",
    "Workflows.githubOffline",
    "Workflows.receiveGitHub",
    "Workflows.retryInNewRun",
    "Workflows.sendAgentStep",
    "githubFirstMatchingFact",
    "Workflows.askAnswerFix",
    "Workflows.receiveSlack",
    "Workflows.startWaiting",
    "Workflows.stepSettings",
    "Workflows.versionGraph",
    "error.workflow.missing",
    "Workflows.answerGapOf",
    "Workflows.beginGitHub",
    "Workflows.keepPicture",
    "Workflows.createCopy",
    "Workflows.giveAnswer",
    "Workflows.stopRunNow",
    "Workflows.workflowOf",
    "Workflows.retryStep",
    "Workflows.saveGraph",
    "Workflows.setPaused",
    "Workflows.startStep",
    "Workflows.stepInput",
    "Workflows.sweepOnce",
    "mediaPathsSupported",
    "Workflows.startRun",
    "Workflows.stopStep",
    "Workflows.versions",
    "channelPostOutcome",
    "githubChainTooLong",
    "githubSendDecision",
    "startStepInputPlan",
    "Workflows.advance",
    "Workflows.execute",
    "Workflows.runStep",
    "Workflows.stopNow",
    "Workflows.stopRun",
    "executeOutputPlan",
    "githubOfflinePlan",
    "triggerOutputPlan",
    "Workflows.create",
    "Workflows.decide",
    "Workflows.notice",
    "Workflows.remove",
    "Workflows.rename",
    "resumeOutputPlan",
    "resumesPaidMedia",
    "Workflows.begin",
    "Workflows.sweep",
    "agentRunContext",
    "beginScopeCheck",
    "channelNotePlan",
    "createWorkflows",
    "githubActionKey",
    "reusedStepPlans",
    "sendChannelNote",
    "stepExecutePlan",
    "Workflows.list",
    "Workflows.runs",
    "beginStartPlan",
    "githubTriggers",
    "listWithGraphs",
    "outputErrorKey",
    "postResultPlan",
    "restoreVersion",
    "sendOutputPlan",
    "startScheduled",
    "stepCreateMeta",
    "Workflows.get",
    "Workflows.run",
    "agentTaskText",
    "errorTextPlan",
    "markUncertain",
    "queueDelivery",
    "answerGapKey",
    "connectionId",
    "githubChange",
    "sendTelegram",
    "startWaiting",
    "stepSettings",
    "versionGraph",
    "createState",
    "ghLastBegin",
    "interrupted",
    "keepPicture",
    "sendDiscord",
    "stopNowSkip",
    "createCopy",
    "generation",
    "ghLastFind",
    "paidDelete",
    "queueShown",
    "runEndPlan",
    "sendGitHub",
    "stopRunNow",
    "turnAnswer",
    "workflowOf",
    "channelId",
    "dropState",
    "flowStart",
    "saveGraph",
    "sendSlack",
    "setPaused",
    "startPost",
    "sweepOnce",
    "delivery",
    "flowStep",
    "function",
    "queueIds",
    "startRun",
    "stopStep",
    "versions",
    "actions",
    "execute",
    "ghEvent",
    "ignored",
    "mention",
    "paidAdd",
    "paidHas",
    "placeId",
    "restart",
    "runStep",
    "several",
    "skipped",
    "stopRun",
    "create",
    "decide",
    "manual",
    "object",
    "output",
    "person",
    "remove",
    "rename",
    "replay",
    "target",
    "image",
    "media",
    "quiet",
    "retry",
    "saved",
    "setup",
];
const TEXT_T: &[&str] = &[
    "Native operation is unavailable.",
    "error.agent.toolRequestInvalid",
    "antigravity",
    "kimi",
    "The tools of your MCP servers are not in this catalog. When one is not in your tool list, read its schema in <appDataDir>/mcp/<server>/<tool>.json and run it with openbot.tool_call: {\"name\":\"<server>.<tool>\",\"arguments\":{...}}. When a key in arguments has a space, colon or parenthesis, send arguments as a JSON string.",
    "The tools of your MCP servers are not in this catalog. Find them with the separate tool named exactly tool_search. When you have exec instead, read ALL_TOOLS in an exec cell, where MCP tool names start with mcp__, and call the tool on tools.",
    "The tools of your MCP servers are not in this catalog. They are in execute: when one is not listed there, find it with search(...) inside execute and call the path that it returns.",
    "The tools of the MCP servers in <mcp_servers> are not in this catalog. Load them with the separate tool named exactly tool_search, then call them directly by their mcp__ names.",
    "OpenBot tools. Search, then call other built-in and browser tools.",
    "error.agent.toolCallArgumentsNotObject",
    "error.agent.toolCallUnknownToolSuggest",
    "error.agent.toolDescribeDiscoveryNames",
    "error.agent.toolDescribeUnknownNames",
    "error.agent.toolCallDiscoveryTool",
    "error.agent.toolCallEnvelopeKeys",
    "error.agent.toolCallMissingName",
    "error.agent.toolCallUnknownTool",
    "error.agent.toolCallNullValue",
    "directBrowserNamespaces",
    "catalogFromNamespaces",
    "claudeBridgedToolName",
    "ownWebSearchProviders",
    "unknownToolNamesSplit",
    "isDiscoveryQualified",
    "visibleDynamicChoice",
    "deferredCallContext",
    "givesBrowserSchemas",
    "resolveDeferredPlan",
    "browserToolsPrimer",
    "directBrowserNames",
    "toolDiscoveryState",
    "applyCatalogTools",
    "applyChannelTools",
    "applyCompactTools",
    "visibleToolChoice",
    "catalogNamesJoin",
    "deferredCallPlan",
    "mcpCatalogTools",
    "refusedCallPlan",
    "discoveryNotes",
    "mayNameMcpTool",
    "workflowsLogic",
    "callArguments",
    "discoverTools",
    "namesInSearch",
    "tool_describe",
    "directNames",
    "tool_search",
    "discovery",
    "tool_call",
    "snapshot",
    "wait_for",
    "boolean",
    "openbot",
    "suggest",
    "number",
    "object",
    "string",
    "array",
    "words",
    "json",
    "catalogMatch",
];
const TEXT_C: &[&str] = &[
    "agent_model_fallback_failed",
    "CustomEndpoints.moveAgentsOffUnlistedModels",
    "CustomEndpoints.moveOffRemovedModels",
    "error.provider.customAgentRemoveBusy",
    "CustomEndpoints.moveAgentsToHarness",
    "CustomEndpoints.removeCustomAgent",
    "error.provider.endpointRemoveBusy",
    "Native operation is unavailable.",
    "CustomEndpoints.saveCustomAgent",
    "CustomEndpoints.releaseModels",
    "customEndpointsState.create",
    "CustomEndpoints.moveAgents",
    "customEndpointsState.drop",
    "CustomEndpoints.remove",
    "CustomEndpoints.update",
    "CustomEndpoints.save",
    "customEndpointsState",
    "releaseEndpointPlan",
    "pendingEndpointIds",
    "recordPendingMoves",
    "committedRevision",
    "deletePendingMove",
    "releaseModelsPlan",
    "unlistedTwicePlan",
    "abandonMovesPlan",
    "harnessMovePlan",
    "rollbackChange",
    "waitingHarness",
    "workflowsLogic",
    "availablePlan",
    "clearReleased",
    "commitChange",
    "offListBatch",
    "servesClient",
    "beginChange",
    "pendingKeys",
    "hasOffList",
    "number",
    "serves",
    "waits",
    "json",
];
fn op_texts(input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "k")?;
    let table: &[&str] = match key {
        "w" => TEXT_W,
        "t" => TEXT_T,
        "c" => TEXT_C,
        _ => return Err(invalid()),
    };
    let values: Vec<Value> = table
        .iter()
        .map(|text| Value::String((*text).to_string()))
        .collect();
    Ok(Value::Array(values))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = request.as_object().ok_or_else(invalid)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "workflowsLogic.errorTextPlan" => op_error_text_plan(input)?,
        "workflowsLogic.outputErrorKey" => op_output_error_key(input)?,
        "workflowsLogic.catalogFromNamespaces" => op_catalog_from_namespaces(input)?,
        "workflowsLogic.directBrowserNamespaces" => op_direct_browser_namespaces(input)?,
        "workflowsLogic.applyCompactTools" => op_apply_compact_tools(input)?,
        "workflowsLogic.applyCatalogTools" => op_apply_catalog_tools(input)?,
        "workflowsLogic.applyChannelTools" => op_apply_channel_tools(input)?,
        "workflowsLogic.mcpCatalogTools" => op_mcp_catalog_tools(input)?,
        "workflowsLogic.browserToolsPrimer" => op_browser_tools_primer(input)?,
        "workflowsLogic.searchResponse" => op_search_response(input)?,
        "workflowsLogic.searchPlan" => op_search_plan(input)?,
        "workflowsLogic.describePlan" => op_describe_plan(input)?,
        "workflowsLogic.describeResponse" => op_describe_response(input)?,
        "workflowsLogic.refusedCallPlan" => op_refused_call_plan(input)?,
        "workflowsLogic.resolveDeferredPlan" => op_resolve_deferred_plan(input)?,
        "workflowsLogic.deferredCallPlan" => op_deferred_call_plan(input)?,
        "workflowsLogic.catalogMatch" => op_catalog_match(input)?,
        "workflowsLogic.claudeBridgedToolName" => op_claude_bridged_tool_name(input)?,
        "workflowsLogic.parseSearchTerms" => op_parse_search_terms(input)?,
        "workflowsLogic.githubTriggers" => op_github_triggers(input)?,
        "workflowsLogic.githubWatchedRepositories" => op_github_watched_repositories(input)?,
        "workflowsLogic.unknownToolNamesSplit" => op_unknown_tool_names_split(input)?,
        "workflowsLogic.savedModelIds" => op_saved_model_ids(input)?,
        "workflowsLogic.availablePlan" => op_available_plan(input)?,
        "workflowsLogic.mappedModelId" => op_mapped_model_id(input)?,
        "workflowsLogic.validPendingMove" => op_valid_pending_move(input)?,
        "workflowsLogic.removedModelIds" => op_removed_model_ids(input)?,
        "workflowsLogic.offListPlan" => op_off_list_plan(input)?,
        "workflowsLogic.agentRunContext" => op_flow_agent_run_context(input)?,
        "workflowsLogic.triggerOutputPlan" => op_flow_trigger_output_plan(input)?,
        "workflowsLogic.queueShown" => op_flow_queue_shown(input)?,
        "workflowsLogic.queueSettle" => op_flow_queue_settle(input)?,
        "workflowsLogic.queueDelivery" => op_flow_queue_delivery(input)?,
        "workflowsLogic.queueIds" => op_flow_queue_ids(input)?,
        "workflowsLogic.paidAdd" => op_flow_paid_add(input)?,
        "workflowsLogic.paidDelete" => op_flow_paid_delete(input)?,
        "workflowsLogic.paidHas" => op_flow_paid_has(input)?,
        "workflowsLogic.githubSendDecision" => op_flow_github_send_decision(input)?,
        "workflowsLogic.githubOfflinePlan" => op_flow_github_offline_plan(input)?,
        "workflowsLogic.githubActionKey" => op_flow_github_action_key(input)?,
        "workflowsLogic.stepCreateMeta" => op_flow_step_create_meta(input)?,
        "workflowsLogic.beginStartPlan" => op_flow_begin_start_plan(input)?,
        "workflowsLogic.beginScopeCheck" => op_flow_begin_scope_check(input)?,
        "workflowsLogic.reusedStepPlans" => op_flow_reused_step_plans(input)?,
        "workflowsLogic.executeOutputPlan" => op_flow_execute_output_plan(input)?,
        "workflowsLogic.resumeOutputPlan" => op_flow_resume_output_plan(input)?,
        "workflowsLogic.resumesPaidMedia" => op_flow_resumes_paid_media(input)?,
        "workflowsLogic.sendChatPlan" => op_flow_send_chat_plan(input)?,
        "workflowsLogic.stepExecutePlan" => op_flow_step_execute_plan(input)?,
        "workflowsLogic.agentTaskText" => op_flow_agent_task_text(input)?,
        "workflowsLogic.postResultPlan" => op_flow_post_result_plan(input)?,
        "workflowsLogic.channelNotePlan" => op_flow_channel_note_plan(input)?,
        "workflowsLogic.channelPostOutcome" => op_flow_channel_post_outcome(input)?,
        "workflowsLogic.startStepInputPlan" => op_flow_start_step_input_plan(input)?,
        "workflowsLogic.runEndPlan" => op_flow_run_end_plan(input)?,
        "workflowsLogic.latestSteps" => op_flow_latest_steps(input)?,
        "workflowsLogic.stopNowSkip" => op_flow_stop_now_skip(input)?,
        "workflowsLogic.answerGapKey" => op_flow_answer_gap_key(input)?,
        "workflowsLogic.mediaPathsSupported" => op_flow_media_paths_supported(input)?,
        "workflowsLogic.githubChainTooLong" => op_flow_github_chain_too_long(input)?,
        "workflowsLogic.discoverTools" => op_discover_tools(input)?,
        "workflowsLogic.givesBrowserSchemas" => op_gives_browser_schemas(input)?,
        "workflowsLogic.deferredCallContext" => op_deferred_call_context(input)?,
        "workflowsLogic.sendOutputPlan" => op_flow_send_output_plan(input)?,
        "workflowsLogic.githubFirstMatchingFact" => op_flow_github_first_matching_fact(input)?,
        "workflowsLogic.recordPendingMoves" => op_custom_record_pending_moves(input)?,
        "workflowsLogic.beginChange" => op_custom_begin_change(input)?,
        "workflowsLogic.rollbackChange" => op_custom_rollback_change(input)?,
        "workflowsLogic.commitChange" => op_custom_commit_change(input)?,
        "workflowsLogic.clearReleased" => op_custom_clear_released(input)?,
        "workflowsLogic.pendingEndpointIds" => op_custom_pending_endpoint_ids(input)?,
        "workflowsLogic.offListBatch" => op_custom_off_list_batch(input)?,
        "workflowsLogic.hasOffList" => op_custom_has_off_list(input)?,
        "workflowsLogic.unlistedTwicePlan" => op_custom_unlisted_twice_plan(input)?,
        "workflowsLogic.releaseModelsPlan" => op_custom_release_models_plan(input)?,
        "workflowsLogic.releaseEndpointPlan" => op_custom_release_endpoint_plan(input)?,
        "workflowsLogic.harnessMovePlan" => op_custom_harness_move_plan(input)?,
        "workflowsLogic.abandonMovesPlan" => op_custom_abandon_moves_plan(input)?,
        "workflowsLogic.waitingHarness" => op_custom_waiting_harness(input)?,
        "workflowsLogic.texts" => op_texts(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
