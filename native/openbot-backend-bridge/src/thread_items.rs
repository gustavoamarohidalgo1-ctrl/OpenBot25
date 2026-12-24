use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::OnceLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn thread_run(request: Value) -> Result<Value, String> {
    openbot_thread_items::run(request)
}

fn codex_flags(shape: &Value) -> Result<Value, String> {
    let mut request = object(shape)?.clone();
    request.insert("op".to_string(), Value::String("codexFlags".to_string()));
    thread_run(Value::Object(request))
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool) == Some(true)
}

fn thread_bool(value: &Value) -> Result<bool, String> {
    let flag = value.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
    Ok(flag == "true")
}

fn antigravity_pattern(kind: &str) -> Option<&'static Regex> {
    static INVALID: OnceLock<Regex> = OnceLock::new();
    static HISTORY: OnceLock<Regex> = OnceLock::new();
    match kind {
        "invalid" => Some(INVALID.get_or_init(|| {
            Regex::new(r"\bRequest contains an invalid argument\b").expect("antigravity invalid pattern")
        })),
        "history" => Some(HISTORY.get_or_init(|| {
            Regex::new(r"\bcontains invalid UTF-8\b|\bdoes not match to a display_name\b").expect("antigravity history pattern")
        })),
        _ => None,
    }
}

fn antigravity_match(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text_field(input, "provider")?;
    let message = text_field(input, "message")?;
    let kind = text_field(input, "kind")?;
    let matched = provider == "antigravity"
        && antigravity_pattern(kind).is_some_and(|pattern| pattern.is_match(message));
    let native = thread_run(json!({
        "op": "antigravityMatch",
        "provider": provider,
        "matches": matched,
    }))?;
    Ok(native)
}

fn unread_body(message: &str) -> Result<bool, String> {
    let result = thread_run(json!({
        "op": "messageClassifiers",
        "provider": "codex",
        "message": message,
    }))?;
    Ok(flag(&result, "unreadBody"))
}

fn refused_fields(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text_field(input, "provider")?;
    let message = text_field(input, "message")?;
    let classify = input.get("classify").and_then(Value::as_str).unwrap_or("");
    let classification = openbot_provider_diagnostics::run(json!({
        "op": "classify2",
        "message": message,
    }))?;
    let d = |key: &str| flag(&classification, key);
    let claude = thread_run(json!({
        "op": "isClaudeContextOverflow",
        "provider": provider,
        "message": message,
        "classify": classify,
    }))?;
    let pi = thread_run(json!({
        "op": "isPiContextOverflow",
        "provider": provider,
        "isKeyOnly": input.get("isKeyOnly").and_then(Value::as_bool).unwrap_or(false),
        "classify": classify,
        "unreadBody": unread_body(message)?,
    }))?;
    let rejected = antigravity_match(&json!({
        "provider": provider,
        "message": message,
        "kind": "invalid",
    }).as_object().cloned().unwrap_or_default())?;
    let history = antigravity_match(&json!({
        "provider": provider,
        "message": message,
        "kind": "history",
    }).as_object().cloned().unwrap_or_default())?;
    let result = thread_run(json!({
        "op": "refusedFieldsAll",
        "provider": provider,
        "message": message,
        "imageLimitRepeated": input.get("imageLimitRepeated").cloned().unwrap_or(Value::Bool(false)),
        "diagnostics": {
            "imageTooSmall": d("imageTooSmall"),
            "imageTooLarge": d("imageTooLarge"),
            "imageCount": d("imageCount"),
            "imageUnreadable": d("imageUnreadable"),
            "bodyLimit": d("requestBodyLimit"),
            "opencodeUnreadable": d("unreadableContent"),
            "rejectedAntigravity": thread_bool(&rejected)?,
            "antigravityHistory": thread_bool(&history)?,
            "missingClaude": input.get("missingClaude").and_then(Value::as_bool).unwrap_or(false),
            "claudeOverflow": thread_bool(&claude)?,
            "piOverflow": thread_bool(&pi)?,
        },
    }))?;
    Ok(result)
}

fn refused_kind(fields: &Value) -> Result<Value, String> {
    let result = openbot_refused_kind::run(json!({
        "op": "refusedKindAll",
        "input": fields,
    }))?;
    result.get("value").and_then(|value| value.get("code")).cloned().ok_or_else(invalid)
}

fn context(input: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    input.get("context").and_then(Value::as_object).ok_or_else(invalid)
}

fn get_text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn get_object<'a>(value: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    value.get(key).and_then(Value::as_object)
}

fn get_array(value: &Value, key: &str) -> Vec<Value> {
    value.get(key).and_then(Value::as_array).cloned().unwrap_or_default()
}

fn protocol_name(op: &str, value: &Value) -> Result<Option<String>, String> {
    let result = openbot_protocol::run(json!({
        "op": op,
        "value": value,
    }))?;
    Ok(result.get("name").and_then(Value::as_str).map(str::to_string))
}

fn qualified_name(name: &str) -> Result<String, String> {
    let result = openbot_protocol::run(json!({
        "op": "qualifiedToolName",
        "value": name,
    }))?;
    result.get("name").and_then(Value::as_str).map(str::to_string).ok_or_else(invalid)
}

fn tool_fields(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let args = get_object(item, "arguments");
    let acp_server = args.and_then(|record| record.get("ServerName")).and_then(Value::as_str).map(str::to_string);
    let acp_tool = args.and_then(|record| record.get("ToolName")).and_then(Value::as_str).map(str::to_string);
    let name = get_text(item, "name").unwrap_or_default();
    static ACP_TITLE: OnceLock<Regex> = OnceLock::new();
    let acp_title = ACP_TITLE
        .get_or_init(|| Regex::new(r"^Run mcp_(.+?)\??$").expect("acp title pattern"))
        .captures(&name)
        .and_then(|groups| groups.get(1))
        .map(|group| group.as_str().to_string());
    let acp_named = if let (Some(server), Some(tool)) = (&acp_server, &acp_tool) {
        Some(format!("{server}_{tool}"))
    } else {
        acp_title
    };
    let acp_called = if acp_named.as_deref() == Some("openbot_tool_call") {
        let input = if acp_server.is_some() && acp_tool.is_some() {
            args.and_then(|record| record.get("Arguments")).and_then(Value::as_object)
        } else {
            args
        };
        let called = input
            .and_then(|record| record.get("name").or_else(|| record.get("tool")))
            .and_then(Value::as_str);
        match called {
            Some(called) if !called.is_empty() => Some(qualified_name(called)?),
            _ => None,
        }
    } else {
        None
    };
    let bridged = protocol_name("bridgedToolName", item)?;
    let mut fields = Map::new();
    for key in ["type", "status", "server", "tool", "namespace", "toolKind", "name"] {
        fields.insert(key.to_string(), item.get(key).cloned().unwrap_or(Value::Null));
    }
    fields.insert("bridgedName".to_string(), bridged.map_or(Value::Null, Value::String));
    fields.insert("acpNamed".to_string(), acp_named.map_or(Value::Null, Value::String));
    fields.insert("acpServer".to_string(), acp_server.map_or(Value::Null, Value::String));
    fields.insert("acpTool".to_string(), acp_tool.map_or(Value::Null, Value::String));
    fields.insert("acpCalled".to_string(), acp_called.map_or(Value::Null, Value::String));
    for key in ["catalog", "codexKinds", "claudeKinds", "acpKinds"] {
        fields.insert(key.to_string(), ctx.get(key).cloned().unwrap_or(Value::Null));
    }
    Ok(Value::Object(fields))
}

fn tool_shape(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let mut request = object(&tool_fields(item, ctx)?)?.clone();
    request.insert("op".to_string(), Value::String("toolItemShape".to_string()));
    let result = thread_run(Value::Object(request))?;
    let text = result.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
    serde_json::from_str(text).map_err(|_| invalid())
}

fn shape_request(op: &str, item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let mut request = object(&tool_shape(item, ctx)?)?.clone();
    request.insert("op".to_string(), Value::String(op.to_string()));
    Ok(Value::Object(request))
}

fn tool_usage(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let shape = tool_shape(item, ctx)?;
    if shape
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|name| name.contains(['\r', '\n', '\u{2028}', '\u{2029}']))
    {
        return Ok(Value::Null);
    }
    let mut request = object(&shape)?.clone();
    request.insert("op".to_string(), Value::String("toolUsage".to_string()));
    let result = thread_run(Value::Object(request))?;
    if flag(&result, "found") {
        Ok(result.get("usage").cloned().unwrap_or(Value::Null))
    } else {
        Ok(Value::Null)
    }
}

fn tool_names(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    shape_request("toolNames", item, ctx)
        .and_then(thread_run)
}

fn parse_text_value(result: &Value) -> Result<Value, String> {
    let text = result.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
    if text == "null" {
        return Ok(Value::Null);
    }
    serde_json::from_str(text).map_err(|_| invalid())
}

fn acp_bridged_tool(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let result = thread_run(json!({
        "op": "acpBridgedToolFromItem",
        "item": item,
        "catalog": ctx.get("catalog").cloned().unwrap_or(Value::Null),
    }))?;
    parse_text_value(&result)
}

fn bridged_tool(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let bridged_name = protocol_name("bridgedToolName", item)?;
    let acp_json = if bridged_name.is_some() {
        Value::Null
    } else {
        Value::String(acp_bridged_tool(item, ctx)?.to_string())
    };
    let result = thread_run(json!({
        "op": "bridgedTool",
        "bridgedName": bridged_name,
        "acpJson": acp_json,
        "catalog": ctx.get("catalog").cloned().unwrap_or(Value::Null),
    }))?;
    parse_text_value(&result)
}

fn message_recipients(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let bridged = protocol_name("bridgedToolName", item)?;
    let mut value = if bridged.is_some() {
        get_object(item, "arguments")
            .and_then(|record| record.get("arguments"))
            .cloned()
            .unwrap_or(Value::Null)
    } else {
        item.get("arguments").cloned().unwrap_or(Value::Null)
    };
    if let Some(text) = value.as_str() {
        value = serde_json::from_str(text).unwrap_or(Value::Array(Vec::new()));
    }
    let result = thread_run(json!({
        "op": "messageRecipients",
        "value": value,
        "identifierLimit": ctx.get("identifierLimit").and_then(Value::as_i64).unwrap_or(128),
        "recipientsLimit": ctx.get("recipientsLimit").and_then(Value::as_i64).unwrap_or(0),
    }))?;
    parse_text_value(&result)
}

fn trace_detail(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let bridged = protocol_name("bridgedToolName", item)?;
    let mut value = if bridged.is_some() {
        get_object(item, "arguments")
            .and_then(|record| record.get("arguments"))
            .cloned()
            .unwrap_or(Value::Null)
    } else {
        item.get("arguments").cloned().unwrap_or(Value::Null)
    };
    let mut parse_failed = false;
    if let Some(text) = value.as_str() {
        match serde_json::from_str(text) {
            Ok(parsed) => value = parsed,
            Err(_) => parse_failed = true,
        }
    }
    let send_message = tool_names(item, ctx)?
        .get("openBot")
        .and_then(Value::as_str)
        == Some("send_message");
    let recipients = if parse_failed {
        Value::Null
    } else {
        Value::Array(get_array(&value, "recipientAgentIds"))
    };
    let result = thread_run(json!({
        "op": "traceDetail",
        "command": get_text(item, "command"),
        "sendMessage": send_message,
        "parseFailed": parse_failed,
        "recipients": recipients,
        "idLimit": ctx.get("identifierLimit").cloned().unwrap_or(Value::from(128)),
        "recipientLimit": ctx.get("recipientsLimit").cloned().unwrap_or(Value::from(0)),
    }))?;
    let mut out = Map::new();
    out.insert("command".to_string(), result.get("command").cloned().unwrap_or(Value::Null));
    out.insert("recipientAgentIds".to_string(), result.get("recipients").cloned().unwrap_or(Value::Null));
    Ok(Value::Object(out))
}

fn tool_basics(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let exit_code = item.get("exitCode").filter(|value| value.is_number());
    thread_run(json!({
        "op": "toolBasics",
        "type": get_text(item, "type").unwrap_or_default(),
        "status": get_text(item, "status"),
        "exitCode": exit_code,
        "accountId": item.get("accountId").cloned().unwrap_or(Value::Null),
        "defaultAccountId": ctx.get("defaultAccountId").cloned().unwrap_or(Value::Null),
    }))
}

fn is_shell(item: &Value, ctx: &Map<String, Value>) -> Result<bool, String> {
    let usage = tool_usage(item, ctx)?;
    let usage_kind = usage.get("kind").and_then(Value::as_str).map(str::to_string);
    let dynamic = if get_text(item, "type").as_deref() == Some("dynamicToolCall")
        && get_text(item, "namespace").is_none()
    {
        get_text(item, "tool")
    } else {
        None
    };
    let result = thread_run(json!({
        "op": "isShellCommand",
        "usageKind": usage_kind,
        "dynamicTool": dynamic,
    }))?;
    thread_bool(&result)
}

fn tool_call_name(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let bridged = protocol_name("bridgedToolName", item)?;
    let usage = tool_usage(item, ctx)?;
    let result = thread_run(json!({
        "op": "toolCallName",
        "bridged": bridged,
        "usageServer": usage.get("server").cloned().unwrap_or(Value::Null),
        "usageTool": usage.get("tool").cloned().unwrap_or(Value::Null),
        "tool": get_text(item, "tool"),
        "name": get_text(item, "name"),
    }))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn tool_evidence(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let mut call = Vec::new();
    for key in ["command", "cwd", "arguments", "changes", "query"] {
        if let Some(value) = item.get(key).filter(|value| !value.is_null()) {
            call.push(json!([key, value]));
        }
    }
    if call.is_empty() {
        return Ok(Value::Null);
    }
    let keys = ctx.get("resultTextKeys").and_then(Value::as_array).cloned().unwrap_or_default();
    let values = keys
        .iter()
        .filter_map(Value::as_str)
        .map(|key| item.get(key).cloned().unwrap_or(Value::Null))
        .collect::<Vec<_>>();
    let failed = flag(&tool_basics(item, ctx)?, "failed");
    let call_name = tool_call_name(item, ctx)?;
    let payload = json!([
        get_text(item, "type").unwrap_or_default(),
        call_name,
        call,
        values,
        failed,
    ]);
    let result = thread_run(json!({
        "op": "toolEvidence",
        "json": payload.to_string(),
    }))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn tool_failure_mode(item: &Value, ctx: &Map<String, Value>) -> Result<Value, String> {
    let result = openbot_tool_failure_mode::run(json!({
        "op": "toolFailureMode",
        "status": get_text(item, "status"),
        "isShell": is_shell(item, ctx)?,
    }))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}


fn progress_fields(item: &Value, ctx: &Map<String, Value>, completed: bool, label: Option<String>) -> Result<Value, String> {
    let names = tool_names(item, ctx)?;
    let basics = tool_basics(item, ctx)?;
    let usage = tool_usage(item, ctx)?;
    let mut descriptor = Vec::new();
    for key in ["type", "name", "title", "tool"] {
        if let Some(value) = get_text(item, key).filter(|value| !value.is_empty()) {
            descriptor.push(value);
        }
    }
    if let Some(name) = bridged_tool(item, ctx)?.get("name").and_then(Value::as_str) {
        descriptor.push(name.to_string());
    }
    let descriptor = descriptor.join(" ").to_lowercase();
    let mut fields = Map::new();
    fields.insert("isToolItem".to_string(), basics.get("isTool").cloned().unwrap_or(Value::Bool(false)));
    fields.insert("completed".to_string(), Value::Bool(completed));
    fields.insert("status".to_string(), get_text(item, "status").map_or(Value::Null, Value::String));
    fields.insert("descriptor".to_string(), Value::String(descriptor));
    fields.insert(
        "serverComputerUse".to_string(),
        Value::Bool(
            get_text(item, "server").as_deref() == ctx.get("computerUseName").and_then(Value::as_str),
        ),
    );
    fields.insert("computerUseName".to_string(), ctx.get("computerUseName").cloned().unwrap_or(Value::Null));
    fields.insert("openBot".to_string(), names.get("openBot").cloned().unwrap_or(Value::Null));
    fields.insert(
        "skill".to_string(),
        if get_text(item, "name").as_deref() == Some("Skill") {
            get_text(item, "skill").map_or(Value::Null, Value::String)
        } else {
            Value::Null
        },
    );
    fields.insert("browser".to_string(), names.get("browser").cloned().unwrap_or(Value::Null));
    fields.insert(
        "description".to_string(),
        if completed {
            Value::Null
        } else {
            get_text(item, "description").map_or(Value::Null, |value| Value::String(value.trim().to_string()))
        },
    );
    fields.insert("label".to_string(), if completed { Value::Null } else { label.map_or(Value::Null, Value::String) });
    fields.insert("isShell".to_string(), Value::Bool(is_shell(item, ctx)?));
    let _ = usage;
    Ok(Value::Object(fields))
}

fn progress_code(item: &Value, ctx: &Map<String, Value>, completed: bool, label: Option<String>) -> Result<Value, String> {
    let fields = progress_fields(item, ctx, completed, label)?;
    let mut request = object(&fields)?.clone();
    request.insert("op".to_string(), Value::String("toolProgress".to_string()));
    match thread_run(Value::Object(request.clone())) {
        Ok(result) => Ok(result),
        Err(_) => progress_kind(&fields),
    }
}

fn progress_kind(fields: &Value) -> Result<Value, String> {
    let mut request = object(fields)?.clone();
    request.insert("op".to_string(), Value::String("toolProgressKind".to_string()));
    let result = openbot_tool_progress_kind::run(Value::Object(request))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn progress_bundle(item: &Value, ctx: &Map<String, Value>, completed: bool, label: Option<String>) -> Result<Value, String> {
    let fields = progress_fields(item, ctx, completed, label.clone())?;
    let kind = progress_code(item, ctx, completed, label)?;
    Ok(json!({
        "code": kind.get("code").cloned().unwrap_or(Value::Null),
        "skill": kind.get("skill").cloned().unwrap_or(Value::Null),
        "fields": fields,
    }))
}

fn activity(item: &Value, ctx: &Map<String, Value>, completed: bool) -> Result<Value, String> {
    let names = tool_names(item, ctx)?;
    let basics = tool_basics(item, ctx)?;
    let usage = tool_usage(item, ctx)?;
    let result = thread_run(json!({
        "op": "toolActivity",
        "isToolItem": basics.get("isTool").cloned().unwrap_or(Value::Bool(false)),
        "completed": completed,
        "browserTool": names.get("browser").is_some_and(|value| !value.is_null()),
        "openBotTool": names.get("openBot").cloned().unwrap_or(Value::Null),
        "readingTools": ctx.get("readingOpenbotTools").cloned().unwrap_or(Value::Array(Vec::new())),
        "usageKind": usage.get("kind").cloned().unwrap_or(Value::Null),
        "activities": {
            "command": "running", "file_change": "editing", "file_read": "reading",
            "web_search": "searching", "web_fetch": "browsing", "mcp": "working",
            "image_generation": "editing", "video_generation": "editing",
            "subagent": "delegating", "other": "working"
        }
    }))?;
    let value = result.get("value").cloned().unwrap_or(Value::Null);
    Ok(if value.as_str() == Some("null") { Value::Null } else { value })
}

fn activity_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut request = input.clone();
    request.insert("op".to_string(), Value::String("toolActivityKind".to_string()));
    let result = openbot_tool_activity_kind::run(Value::Object(request))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}


fn context_text(ctx: &Map<String, Value>, group: &str, key: &str) -> Option<String> {
    ctx.get(group)
        .and_then(Value::as_object)
        .and_then(|values| values.get(key))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn provider_label(provider: &str) -> Result<String, String> {
    let result = openbot_provider_labels::run(json!({
        "op": "providerLabelOf",
        "provider": provider,
    }))?;
    result.get("value").and_then(Value::as_str).map(str::to_string).ok_or_else(invalid)
}

fn refusal_message(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = input.get("kind").and_then(Value::as_str).unwrap_or("");
    let provider = input.get("provider").and_then(Value::as_str).unwrap_or("");
    let ctx = context(input)?;
    if let Some(text) = context_text(ctx, "sessionMessages", kind) {
        return value_result(Value::String(text));
    }
    if let Some(template) = context_text(ctx, "sessionProviderMessages", kind) {
        let label = provider_label(provider)?;
        return value_result(Value::String(template.replace("{provider}", &label)));
    }
    value_result(Value::Null)
}

fn browser_progress_text(tool: &str, ctx: &Map<String, Value>) -> Result<String, String> {
    let result = thread_run(json!({
        "op": "browserProgress",
        "tool": tool,
    }))?;
    let code = result.get("value").and_then(Value::as_str).unwrap_or("");
    if let Some(text) = context_text(ctx, "browserStatus", code) {
        return Ok(text);
    }
    if let Some(text) = context_text(ctx, "browserAction", tool) {
        return Ok(text);
    }
    Ok(context_text(ctx, "toolProgressTexts", "browserActing")
        .unwrap_or_default())
}

fn progress_text(item: &Value, ctx: &Map<String, Value>, completed: bool, label: Option<String>) -> Result<Value, String> {
    let fields = progress_fields(item, ctx, completed, label.clone())?;
    let kind = progress_code(item, ctx, completed, label)?;
    let code = kind.get("code").and_then(Value::as_str).unwrap_or("");
    if code == "description" {
        return Ok(json!({
            "text": fields.get("description").cloned().unwrap_or(Value::Null),
            "needsRedaction": true,
        }));
    }
    let text = match code {
        "none" => None,
        "resultProgress" => context_text(ctx, "toolProgressTexts", "resultProgress"),
        "skillUsing" => context_text(ctx, "toolProgressTexts", "skillUsing").map(|template| {
            let skill = kind.get("skill").and_then(Value::as_str).unwrap_or("");
            template.replace("{name}", skill)
        }),
        "browserProgress" => fields
            .get("browser")
            .and_then(Value::as_str)
            .map(|tool| browser_progress_text(tool, ctx))
            .transpose()?,
        "label" => fields.get("label").and_then(Value::as_str).map(str::to_string),
        _ => context_text(ctx, "toolProgressTexts", code),
    };
    Ok(json!({ "text": text, "needsRedaction": false }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "threadItems.codexFlags" => {
            let shape = input.get("shape").ok_or_else(invalid)?;
            value_result(codex_flags(shape)?)
        }
        "threadItems.missingProviderSession" | "threadItems.startFailure" => {
            let shape = input.get("shape").ok_or_else(invalid)?;
            let flags = codex_flags(shape)?;
            let shape = object(shape)?;
            let result = thread_run(json!({
                "op": "missingProviderSession",
                "provider": text_field(input, "provider")?,
                "message": shape.get("message").and_then(Value::as_str).unwrap_or(""),
                "isRequest": shape.get("isRequest").and_then(Value::as_bool).unwrap_or(false),
                "isClaudeMissing": shape.get("isClaudeMissing").and_then(Value::as_bool).unwrap_or(false),
                "isPiMissing": shape.get("isPiMissing").and_then(Value::as_bool).unwrap_or(false),
                "isError": shape.get("isError").and_then(Value::as_bool).unwrap_or(false),
                "codexMissing": flag(&flags, "missingThread"),
            }))?;
            let missing = flag(&result, "missing");
            if op == "threadItems.startFailure" {
                value_result(json!({
                    "missingSession": missing,
                    "compactionRefusal": flag(&flags, "compactionRefusal")
                }))
            } else {
                value_result(Value::Bool(missing))
            }
        }
        "threadItems.claudeContextOverflow" => {
            let result = thread_run(json!({
                "op": "isClaudeContextOverflow",
                "provider": text_field(input, "provider")?,
                "message": text_field(input, "message")?,
                "classify": input.get("classify").and_then(Value::as_str).unwrap_or(""),
            }))?;
            value_result(Value::Bool(thread_bool(&result)?))
        }
        "threadItems.piContextOverflow" => {
            let result = thread_run(json!({
                "op": "isPiContextOverflow",
                "provider": text_field(input, "provider")?,
                "isKeyOnly": input.get("isKeyOnly").and_then(Value::as_bool).unwrap_or(false),
                "classify": input.get("classify").and_then(Value::as_str).unwrap_or(""),
                "unreadBody": unread_body(text_field(input, "message")?)?,
            }))?;
            value_result(Value::Bool(thread_bool(&result)?))
        }
        "threadItems.codexContextOverflow" => {
            let flags = codex_flags(&json!({
                "isAppServer": false,
                "code": null,
                "message": text_field(input, "message")?,
                "dataType": null,
                "provider": text_field(input, "provider")?,
                "errorInfo": input.get("errorInfo").cloned().unwrap_or(Value::Null),
            }))?;
            value_result(Value::Bool(flag(&flags, "contextOverflow")))
        }
        "threadItems.antigravityMatch" => value_result(Value::Bool(thread_bool(&antigravity_match(input)?)?)),
        "threadItems.mayNotFitWindow" => {
            let model = input.get("modelWindow").ok_or_else(invalid)?;
            let mut request = object(model)?.clone();
            request.insert("op".to_string(), Value::String("mayNotFitWindow".to_string()));
            request.insert("limit".to_string(), Value::from(64_000));
            let result = thread_run(Value::Object(request))?;
            value_result(Value::Bool(thread_bool(&result)?))
        }
        "threadItems.openCodeCompactionFailure" => {
            let model = input.get("modelWindow").ok_or_else(invalid)?;
            let mut request = object(model)?.clone();
            request.insert("op".to_string(), Value::String("mayNotFitWindow".to_string()));
            request.insert("limit".to_string(), Value::from(64_000));
            let may_not_fit = thread_bool(&thread_run(Value::Object(request))?)?;
            let result = thread_run(json!({
                "op": "openCodeCompactionFailure",
                "mayNotFit": may_not_fit,
                "smallText": text_field(input, "smallText")?,
                "failedText": text_field(input, "failedText")?,
            }))?;
            value_result(result.get("value").cloned().unwrap_or(Value::Null))
        }
        "threadItems.refusedFields" => value_result(refused_fields(input)?),
        "threadItems.refusedSessionCode" => {
            let fields = input.get("fields").ok_or_else(invalid)?;
            let mut request = object(fields)?.clone();
            request.insert("op".to_string(), Value::String("refusedSession".to_string()));
            let result = thread_run(Value::Object(request))?;
            value_result(result.get("code").cloned().unwrap_or(Value::Null))
        }
        "threadItems.refusedKindCode" => {
            let fields = input.get("fields").ok_or_else(invalid)?;
            value_result(refused_kind(fields)?)
        }
        "threadItems.dynamicToolCall" => {
            let result = thread_run(json!({
                "op": "dynamicToolCall",
                "value": input.get("value").cloned().unwrap_or(Value::Null),
            }))?;
            value_result(Value::Bool(flag(&result, "value")))
        }
        "threadItems.toThreadItem" => {
            let result = thread_run(json!({
                "op": "toThreadItem",
                "value": input.get("value").cloned().unwrap_or(Value::Null),
                "reasoningText": input.get("reasoningText").cloned().unwrap_or(Value::Null),
            }))?;
            let text = result.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
            if text.is_empty() {
                return value_result(Value::Null);
            }
            value_result(serde_json::from_str(text).map_err(|_| invalid())?)
        }
        "threadItems.resultParts" => {
            let result = thread_run(json!({
                "op": "resultParts",
                "value": input.get("value").cloned().unwrap_or(Value::Null),
                "keys": input.get("keys").cloned().unwrap_or(Value::Array(Vec::new())),
            }))?;
            let text = result.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
            value_result(serde_json::from_str(text).map_err(|_| invalid())?)
        }
        "threadItems.reportedError" => {
            let result = thread_run(json!({
                "op": "reportedError",
                "part": text_field(input, "part")?,
                "limit": input.get("limit").and_then(Value::as_f64).ok_or_else(invalid)?,
                "errorText": input.get("errorText").cloned().unwrap_or(Value::Null),
            }))?;
            value_result(result.get("value").cloned().unwrap_or(Value::Null))
        }
        "threadItems.toolShape" => value_result(tool_shape(input.get("item").ok_or_else(invalid)?, context(input)?)?),
        "threadItems.toolUsage" => value_result(tool_usage(input.get("item").ok_or_else(invalid)?, context(input)?)?),
        "threadItems.toolNames" => value_result(tool_names(input.get("item").ok_or_else(invalid)?, context(input)?)?),
        "threadItems.acpBridgedTool" => {
            value_result(acp_bridged_tool(input.get("item").ok_or_else(invalid)?, context(input)?)?)
        }
        "threadItems.bridgedTool" => {
            value_result(bridged_tool(input.get("item").ok_or_else(invalid)?, context(input)?)?)
        }
        "threadItems.messageRecipients" => {
            value_result(message_recipients(input.get("item").ok_or_else(invalid)?, context(input)?)?)
        }
        "threadItems.toolTraceDetail" => {
            value_result(trace_detail(input.get("item").ok_or_else(invalid)?, context(input)?)?)
        }
        "threadItems.toolFailed" => {
            let basics = tool_basics(input.get("item").ok_or_else(invalid)?, context(input)?)?;
            value_result(Value::Bool(flag(&basics, "failed")))
        }
        "threadItems.isToolItem" => {
            let basics = tool_basics(input.get("item").ok_or_else(invalid)?, context(input)?)?;
            value_result(Value::Bool(flag(&basics, "isTool")))
        }
        "threadItems.agentProviderAccount" => {
            let item = json!({
                "type": "",
                "accountId": input.get("providerAccountId").cloned().unwrap_or(Value::Null),
            });
            let basics = tool_basics(&item, context(input)?)?;
            value_result(basics.get("account").cloned().unwrap_or(Value::Null))
        }
        "threadItems.toolEvidence" => {
            value_result(tool_evidence(input.get("item").ok_or_else(invalid)?, context(input)?)?)
        }
        "threadItems.toolCallName" => {
            value_result(tool_call_name(input.get("item").ok_or_else(invalid)?, context(input)?)?)
        }
        "threadItems.isShellCommand" => {
            value_result(Value::Bool(is_shell(input.get("item").ok_or_else(invalid)?, context(input)?)?))
        }
        "threadItems.toolFailureMode" => {
            value_result(tool_failure_mode(input.get("item").ok_or_else(invalid)?, context(input)?)?)
        }
        "threadItems.toolProgressFields" => value_result(progress_fields(
            input.get("item").ok_or_else(invalid)?,
            context(input)?,
            input.get("completed").and_then(Value::as_bool).unwrap_or(false),
            input.get("label").and_then(Value::as_str).map(str::to_string),
        )?),
        "threadItems.toolProgress" => value_result(progress_bundle(
            input.get("item").ok_or_else(invalid)?,
            context(input)?,
            input.get("completed").and_then(Value::as_bool).unwrap_or(false),
            input.get("label").and_then(Value::as_str).map(str::to_string),
        )?),
        "threadItems.toolProgressKind" => value_result(progress_kind(&progress_fields(
            input.get("item").ok_or_else(invalid)?,
            context(input)?,
            input.get("completed").and_then(Value::as_bool).unwrap_or(false),
            input.get("label").and_then(Value::as_str).map(str::to_string),
        )?)?),
        "threadItems.toolActivity" => value_result(activity(
            input.get("item").ok_or_else(invalid)?,
            context(input)?,
            input.get("completed").and_then(Value::as_bool).unwrap_or(false),
        )?),
        "threadItems.toolActivityDecision" => value_result(activity_decision(input)?),
        "threadItems.refusalMessage" => refusal_message(input),
        "threadItems.progressText" => value_result(progress_text(
            input.get("item").ok_or_else(invalid)?,
            context(input)?,
            input.get("completed").and_then(Value::as_bool).unwrap_or(false),
            input.get("label").and_then(Value::as_str).map(str::to_string),
        )?),
        "threadItems.providerForAgent" => {
            let provider = text_field(input, "provider")?;
            value_result(Value::String(provider.to_string()))
        }
        "threadItems.providerLabel" => {
            let provider = text_field(input, "provider")?;
            value_result(Value::String(provider_label(provider)?))
        }
        _ => Err(invalid()),
    }
}
