use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_text(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_bool(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn string_array(parent: &Value, name: &str) -> Result<Vec<String>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn fallback_servers(request: &Value) -> Result<Value, String> {
    let configs = match request.get("configs") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let saved_ids = string_array(request, "savedIds")?;
    let reserved = string_array(request, "reservedNames")?;
    let computer_enabled = required_bool(request, "computerUseEnabled")?;
    let workspace_enforced = required_bool(request, "workspaceEnforced")?;
    let github_id = required_text(request, "githubId")?;
    let computer_id = required_text(request, "computerUseId")?;
    let mut indexes = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        let id = required_text(config, "id")?;
        let name = required_text(config, "name")?;
        let transport = required_text(config, "transport")?;
        let is_reserved = reserved.iter().any(|entry| entry == &name.trim().to_lowercase());
        let selected = id == github_id
            || (id == computer_id && computer_enabled)
            || (saved_ids.contains(&id) && !is_reserved);
        if selected && (transport == "http" || !workspace_enforced) {
            indexes.push(Value::Number(index.into()));
        }
    }
    let mut out = Map::new();
    out.insert("indexes".to_string(), Value::Array(indexes));
    Ok(Value::Object(out))
}

fn find_tool_from_configs(request: &Value) -> Result<Value, String> {
    let configs = match request.get("configs") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let tool = required_text(request, "name")?;
    let mut names: Vec<Value> = Vec::with_capacity(configs.len());
    for config in configs {
        names.push(Value::String(required_text(config, "name")?));
    }
    let mut inner = Map::new();
    inner.insert("names".to_string(), Value::Array(names));
    inner.insert("tool".to_string(), Value::String(tool));
    find_tool(&Value::Object(inner))
}

fn agent_fallback_servers(request: &Value) -> Result<Value, String> {
    let enabled = match request.get("enabled") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let saved_ids = string_array(request, "savedIds")?;
    let reserved = string_array(request, "reservedNames")?;
    let github_id = required_text(request, "githubId")?;
    let computer_id = required_text(request, "computerUseId")?;
    let agent = request.get("agent").and_then(Value::as_object).ok_or_else(invalid)?;
    let computer_enabled = agent.get("computerUse") != Some(&Value::Bool(false));
    let workspace_enforced = agent.get("access").and_then(Value::as_str) == Some("workspace");
    let mut configs: Vec<Value> = Vec::with_capacity(enabled.len());
    for config in enabled {
        let id = required_text(config, "id")?;
        let name = required_text(config, "name")?;
        if name.contains('\u{0130}') || name.contains('\u{FEFF}') {
            return Err(invalid());
        }
        let transport = required_text(config, "transport")?;
        let mut item = Map::new();
        item.insert("id".to_string(), Value::String(id));
        item.insert("name".to_string(), Value::String(name));
        item.insert("transport".to_string(), Value::String(transport));
        configs.push(Value::Object(item));
    }
    let mut inner = Map::new();
    inner.insert("configs".to_string(), Value::Array(configs));
    inner.insert(
        "savedIds".to_string(),
        Value::Array(saved_ids.into_iter().map(Value::String).collect()),
    );
    inner.insert(
        "reservedNames".to_string(),
        Value::Array(reserved.into_iter().map(Value::String).collect()),
    );
    inner.insert("computerUseEnabled".to_string(), Value::Bool(computer_enabled));
    inner.insert("workspaceEnforced".to_string(), Value::Bool(workspace_enforced));
    inner.insert("githubId".to_string(), Value::String(github_id));
    inner.insert("computerUseId".to_string(), Value::String(computer_id));
    fallback_servers(&Value::Object(inner))
}

fn fallback_runs_for_agent(request: &Value) -> Result<Value, String> {
    let transport = required_text(request, "transport")?;
    let enforced = request.get("access").and_then(Value::as_str) == Some("workspace");
    let mut out = Map::new();
    out.insert("runs".to_string(), Value::Bool(transport == "http" || !enforced));
    Ok(Value::Object(out))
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

fn find_tool(request: &Value) -> Result<Value, String> {
    let names = string_array(request, "names")?;
    let tool = required_text(request, "tool")?;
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
    let mut out = Map::new();
    match found {
        Some((index, remainder, _)) => {
            out.insert("found".to_string(), Value::Bool(true));
            out.insert("index".to_string(), Value::Number(index.into()));
            out.insert("tool".to_string(), Value::String(remainder));
        }
        None => {
            out.insert("found".to_string(), Value::Bool(false));
            out.insert("index".to_string(), Value::Null);
            out.insert("tool".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(out))
}

fn is_server_tool(request: &Value) -> Result<Value, String> {
    let tool = required_text(request, "tool")?;
    let names = string_array(request, "names")?;
    let mut out = Map::new();
    out.insert("known".to_string(), Value::Bool(names.contains(&tool)));
    Ok(Value::Object(out))
}

fn fallback_runs(request: &Value) -> Result<Value, String> {
    let transport = required_text(request, "transport")?;
    let enforced = required_bool(request, "workspaceEnforced")?;
    let mut out = Map::new();
    out.insert("runs".to_string(), Value::Bool(transport == "http" || !enforced));
    Ok(Value::Object(out))
}

fn tool_call_fallback(request: &Value) -> Result<Value, String> {
    let provider = required_text(request, "provider")?;
    let hidden = required_bool(request, "hidden")?;
    let mut out = Map::new();
    out.insert("fallback".to_string(), Value::Bool(provider == "antigravity" || hidden));
    Ok(Value::Object(out))
}

fn tool_call_response(request: &Value) -> Result<Value, String> {
    let is_error = required_bool(request, "isError")?;
    let structured_text = required_text(request, "structuredText")?;
    let content = match request.get("content") {
        Some(Value::Array(values)) => values,
        _ => return Err(invalid()),
    };
    let mut items = Vec::new();
    for entry in content {
        let record = entry.as_object().ok_or_else(invalid)?;
        let item_type = required_text(&Value::Object(record.clone()), "type")?;
        let mut item = Map::new();
        match item_type.as_str() {
            "text" => {
                item.insert("type".to_string(), Value::String("inputText".to_string()));
                item.insert(
                    "text".to_string(),
                    Value::String(required_text(&Value::Object(record.clone()), "text")?),
                );
            }
            "image" => {
                let mime_type = required_text(&Value::Object(record.clone()), "mimeType")?;
                let data = required_text(&Value::Object(record.clone()), "data")?;
                item.insert("type".to_string(), Value::String("inputImage".to_string()));
                item.insert("imageUrl".to_string(), Value::String(format!("data:{mime_type};base64,{data}")));
            }
            _ => return Err(invalid()),
        }
        items.push(Value::Object(item));
    }
    if items.is_empty() {
        let mut item = Map::new();
        item.insert("type".to_string(), Value::String("inputText".to_string()));
        item.insert("text".to_string(), Value::String(structured_text));
        items.push(Value::Object(item));
    }
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(!is_error));
    out.insert("items".to_string(), Value::Array(items));
    Ok(Value::Object(out))
}

fn mt_op_sign_in_needed(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let when = text_of("when");
    let next = text_of("signInNext");
    let mut out = Map::new();
    if record.get("failureNull") == Some(&Value::Bool(true)) {
        out.insert("next".to_string(), Value::String(format!("{when}{next}")));
    } else {
        out.insert("lastSignInError".to_string(), Value::String(text_of("redacted")));
        out.insert(
            "next".to_string(),
            Value::String(format!("{when}{}{next}", text_of("failurePrefix"))),
        );
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn mt_op_server_moves(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text_list = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
            .unwrap_or_default()
    };
    let saved_transport = text_of("savedTransport");
    let matched = if saved_transport != text_of("nextTransport") {
        true
    } else if saved_transport == "stdio" {
        !flag("commandEq")
            || !flag("workingDirectoryEq")
            || {
                let saved_args = text_list("savedArgs");
                let next_args = text_list("nextArgs");
                saved_args.len() != next_args.len()
                    || saved_args.iter().zip(next_args.iter()).any(|(left, right)| left != right)
            }
    } else if !flag("savedUrlOk") || !flag("nextUrlOk") {
        text_of("savedUrl") != text_of("nextUrl")
    } else {
        text_of("savedOrigin") != text_of("nextOrigin")
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn mt_op_address_without_query(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let value = if record.get("parseOk") == Some(&Value::Bool(true)) {
        format!("{}{}", text_of("origin"), text_of("pathname"))
    } else {
        text_of("rawUrl")
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn mt_op_server_target(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let value = if record.get("isHttp") == Some(&Value::Bool(true)) {
        text_of("address")
    } else {
        let line = text_of("line");
        let units: Vec<u16> = line.encode_utf16().collect();
        if units.len() > 500 {
            format!("{}…", String::from_utf16_lossy(&units[..499]))
        } else {
            line
        }
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    match record.get("op").and_then(Value::as_str) {
        Some("serverMoves") => mt_op_server_moves(&request),
        Some("addressWithoutQuery") => mt_op_address_without_query(&request),
        Some("serverTarget") => mt_op_server_target(&request),
        Some("signInNeeded") => mt_op_sign_in_needed(&request),
        Some("fallbackServers") => fallback_servers(&Value::Object(record.clone())),
        Some("describeServer") => {
            let config = record.get("config").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |record: &Map<String, Value>, key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let transport = text_of(&config, "transport");
            let enabled = config.get("enabled").and_then(Value::as_bool) == Some(true);
            let rendered = if transport == "http" {
                let sign_in = record
                    .get("signIns")
                    .and_then(Value::as_array)
                    .and_then(|items| {
                        items.iter().find_map(|entry| {
                            let sign_in_record = entry.as_object()?;
                            if text_of(sign_in_record, "mcpServerId") == text_of(&config, "id") {
                                Some(sign_in_record.clone())
                            } else {
                                None
                            }
                        })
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
                            .map(|header| Value::String(text_of(header, "key")))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut description = serde_json::json!({
                    "name": text_of(&config, "name"),
                    "transport": transport,
                    "enabled": enabled,
                    "url": record.get("addressedUrl").and_then(Value::as_str).unwrap_or(""),
                    "headerNames": headers,
                    "signedIn": signed_in,
                });
                if needs_sign_in
                    && let Some(entry) = description.as_object_mut()
                {
                    entry.insert("needsSignIn".to_string(), Value::Bool(true));
                }
                description
            } else {
                let env_names: Vec<Value> = config
                    .get("env")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|entry| entry.as_object())
                            .map(|pair| Value::String(text_of(pair, "key")))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut names = env_names;
                if let Some(passthrough) = config.get("envPassthrough").and_then(Value::as_array) {
                    names.extend(passthrough.iter().cloned());
                }
                let mut description = serde_json::json!({
                    "name": text_of(&config, "name"),
                    "transport": transport,
                    "enabled": enabled,
                    "command": text_of(&config, "command"),
                    "argumentCount": config.get("args").and_then(Value::as_array).map_or(0, Vec::len),
                    "environmentNames": names,
                });
                let working_directory = text_of(&config, "workingDirectory");
                if !working_directory.is_empty()
                    && let Some(entry) = description.as_object_mut()
                {
                    entry.insert("workingDirectory".to_string(), Value::String(working_directory));
                }
                description
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        Some("mergeServer") => {
            let existing = record.get("existing").and_then(Value::as_object).cloned();
            let input = record.get("input").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |object: &Map<String, Value>, key: &str| -> String {
                object.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let base: Map<String, Value> = match &existing {
                Some(value) => value.clone(),
                None => serde_json::json!({
                    "id": "",
                    "name": text_of(&input, "name"),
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
                        text_of(&base, "transport")
                    }
                }
            };
            let same_header = |left: &str, right: &str| -> bool {
                left.trim().to_lowercase() == right.trim().to_lowercase()
            };
            let saved_headers: Vec<Value> = base.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
            let merged_headers: Vec<Value> = match input.get("headers").and_then(Value::as_array) {
                None => saved_headers.clone(),
                Some(input_headers) => {
                    let name_of = |entry: &Value| -> String {
                        entry.as_object().map(|record| text_of(record, "name")).unwrap_or_default()
                    };
                    let mut merged: Vec<Value> = saved_headers
                        .iter()
                        .filter(|pair| {
                            pair.as_object().is_some_and(|record| {
                                !input_headers
                                    .iter()
                                    .any(|header| same_header(&name_of(header), &text_of(record, "key")))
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
                            let value = text_of(record, "value");
                            if !value.is_empty() {
                                merged.push(serde_json::json!({
                                    "key": text_of(record, "name"),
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
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(Value::Object(merged).to_string()));
            Ok(Value::Object(out))
        }
        Some("findTool") => find_tool(&Value::Object(record.clone())),
        Some("findToolFromConfigs") => find_tool_from_configs(&Value::Object(record.clone())),
        Some("agentFallbackServers") => agent_fallback_servers(&Value::Object(record.clone())),
        Some("fallbackRunsForAgent") => fallback_runs_for_agent(&Value::Object(record.clone())),
        Some("isServerTool") => is_server_tool(&Value::Object(record.clone())),
        Some("fallbackRuns") => fallback_runs(&Value::Object(record.clone())),
        Some("toolCallFallback") => tool_call_fallback(&Value::Object(record.clone())),
        Some("toolCallResponse") => tool_call_response(&Value::Object(record.clone())),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_tools_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
