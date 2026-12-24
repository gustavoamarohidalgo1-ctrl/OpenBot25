use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn string_array(parent: &Value, name: &str) -> Option<Vec<String>> {
    let raw = parent.get(name)?.as_array()?;
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        out.push(item.as_str()?.to_string());
    }
    Some(out)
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

fn run_find_tool(request: &Value) -> Option<Value> {
    let names = string_array(request, "names")?;
    let tool = request.get("tool")?.as_str()?;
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
    Some(match found {
        Some((index, remainder, _)) => json!({ "found": true, "index": index, "tool": remainder }),
        None => json!({ "found": false, "index": null, "tool": null }),
    })
}

fn run_fallback_servers(request: &Value) -> Option<Value> {
    let configs = request.get("configs")?.as_array()?;
    let saved_ids = string_array(request, "savedIds")?;
    let reserved = string_array(request, "reservedNames")?;
    let computer_enabled = request.get("computerUseEnabled")?.as_bool()?;
    let workspace_enforced = request.get("workspaceEnforced")?.as_bool()?;
    let github_id = request.get("githubId")?.as_str()?;
    let computer_id = request.get("computerUseId")?.as_str()?;
    let mut indexes = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        let id = config.get("id")?.as_str()?;
        let name = config.get("name")?.as_str()?;
        let transport = config.get("transport")?.as_str()?;
        let lowered = name.trim().to_lowercase();
        let is_reserved = reserved.iter().any(|entry| entry == &lowered);
        let selected = id == github_id
            || (id == computer_id && computer_enabled)
            || (saved_ids.iter().any(|saved| saved == id) && !is_reserved);
        if selected && (transport == "http" || !workspace_enforced) {
            indexes.push(index);
        }
    }
    Some(json!({ "indexes": indexes }))
}

fn run_tool_call_response(request: &Value) -> Option<Value> {
    let is_error = request.get("isError")?.as_bool()?;
    let structured_text = request.get("structuredText")?.as_str()?;
    let content = request.get("content")?.as_array()?;
    let mut items = Vec::new();
    for entry in content {
        let record = entry.as_object()?;
        match record.get("type")?.as_str()? {
            "text" => {
                items.push(json!({
                    "type": "inputText",
                    "text": record.get("text")?.as_str()?
                }));
            }
            "image" => {
                let mime_type = record.get("mimeType")?.as_str()?;
                let data = record.get("data")?.as_str()?;
                items.push(json!({
                    "type": "inputImage",
                    "imageUrl": format!("data:{mime_type};base64,{data}")
                }));
            }
            _ => return None,
        }
    }
    if items.is_empty() {
        items.push(json!({ "type": "inputText", "text": structured_text }));
    }
    Some(json!({ "success": !is_error, "items": items }))
}

fn run_sign_in_needed(request: &Value) -> Option<Value> {
    let when = request.get("when").and_then(Value::as_str).unwrap_or("");
    let next = request.get("signInNext").and_then(Value::as_str).unwrap_or("");
    let mut out = Map::new();
    if request.get("failureNull") == Some(&Value::Bool(true)) {
        out.insert("next".to_string(), Value::String(format!("{when}{next}")));
    } else {
        let redacted = request.get("redacted").and_then(Value::as_str).unwrap_or("");
        let prefix = request.get("failurePrefix").and_then(Value::as_str).unwrap_or("");
        out.insert("lastSignInError".to_string(), Value::String(redacted.to_string()));
        out.insert("next".to_string(), Value::String(format!("{when}{prefix}{next}")));
    }
    Some(json!({ "value": Value::Object(out) }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "findTool" => run_find_tool(request),
        "fallbackServers" => run_fallback_servers(request),
        "fallbackRuns" => {
            let transport = request.get("transport")?.as_str()?;
            let enforced = request.get("workspaceEnforced")?.as_bool()?;
            Some(json!({ "runs": transport == "http" || !enforced }))
        }
        "toolCallResponse" => run_tool_call_response(request),
        "signInNeeded" => run_sign_in_needed(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mcp_tools_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_utf8_mcp_tools_by_longest_prefix() {
        let found = handle(&json!({
            "op": "findTool",
            "names": ["café", "café.extra"],
            "tool": "café.extra.buscar"
        }))
        .unwrap();
        assert_eq!(found, json!({ "found": true, "index": 1, "tool": "buscar" }));
    }

    #[test]
    fn selects_fallback_servers_and_formats_tool_call_response() {
        let servers = handle(&json!({
            "op": "fallbackServers",
            "configs": [
                { "id": "s1", "name": "stdio-srv", "transport": "stdio" },
                { "id": "s2", "name": "http-srv", "transport": "http" }
            ],
            "savedIds": ["s1", "s2"],
            "computerUseEnabled": true,
            "workspaceEnforced": true,
            "githubId": "gh",
            "computerUseId": "cu",
            "reservedNames": []
        }))
        .unwrap();
        assert_eq!(servers, json!({ "indexes": [1] }));

        let resp = handle(&json!({
            "op": "toolCallResponse",
            "isError": false,
            "structuredText": "fallback",
            "content": [{ "type": "text", "text": "hola" }]
        }))
        .unwrap();
        assert_eq!(resp, json!({ "success": true, "items": [{ "type": "inputText", "text": "hola" }] }));
    }
}
