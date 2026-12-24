use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn instructions_result(input: &Map<String, Value>) -> Result<Value, String> {
    let instructions = input
        .get("instructions")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let mut out = Map::new();
    out.insert("developerInstructions".to_string(), Value::String(instructions));
    if !flag(input, "turnContext") {
        return Ok(Value::Object(out));
    }
    if flag(input, "memoriesInTurns")
        && let Some(memory_context) = input.get("memoryContext")
    {
        out.insert("memoryContext".to_string(), memory_context.clone());
    }
    out.insert(
        "sectionTeammates".to_string(),
        input.get("section").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "savedLogins".to_string(),
        input.get("passwordVault").cloned().unwrap_or(Value::Null),
    );
    if flag(input, "instructionsFileInTurns")
        && let Some(instructions_file) = input.get("instructionsFile")
    {
        out.insert("instructionsFile".to_string(), instructions_file.clone());
    }
    if flag(input, "agentContextInTurns") {
        let agent_context = input
            .get("agentContext")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        out.insert("agentContext".to_string(), Value::String(agent_context.to_string()));
    }
    let natural_style = input.get("responseStyle").and_then(Value::as_str) == Some("natural");
    let claude_provider = input.get("provider").and_then(Value::as_str) == Some("claude");
    if natural_style && claude_provider {
        out.insert("turnStyleReminder".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(out))
}

fn deferred_names(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = input.get("provider").and_then(Value::as_str).unwrap_or("");
    let chosen = match provider {
        "codex" => input.get("codexNames"),
        "opencode" => input.get("openCodeNames"),
        _ => {
            if flag(input, "mcpToolsByToolCall") {
                input.get("fallbackNames")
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

fn mcp_flags(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("httpMcpServers".to_string(), Value::Bool(flag(input, "hasHttpServer")));
    out.insert("mcpApps".to_string(), Value::Bool(flag(input, "hasMcpApps")));
    out.insert("catalogAsMcpTools".to_string(), Value::Bool(flag(input, "catalogAsMcpTools")));
    out.insert("openCodeExecute".to_string(), Value::Bool(flag(input, "openCodeExecute")));
    if flag(input, "mcpToolsByToolCall") {
        out.insert(
            "toolCatalog".to_string(),
            input.get("toolCatalog").cloned().unwrap_or(Value::Array(Vec::new())),
        );
    }
    Ok(Value::Object(out))
}

fn agent_context_join(input: &Map<String, Value>) -> Result<Value, String> {
    let parts = input
        .get("parts")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut texts: Vec<String> = Vec::new();
    for part in parts {
        match part.as_str() {
            Some(text) => texts.push(text.to_string()),
            None => return Err(invalid()),
        }
    }
    Ok(Value::String(texts.join("\n")))
}

fn instructions_options(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if let Some(folders) = input.get("folders")
        && !folders.is_null() {
            out.insert("folders".to_string(), folders.clone());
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
        "memoriesInTurns",
        "teammatesInTurns",
        "savedLoginsInTurns",
        "instructionsFileInTurns",
        "agentContextInTurns",
        "sectionTeammates",
        "homeSkills",
        "workspaceSkills",
        "httpMcpServers",
        "mcpApps",
        "deferredMcpServers",
        "mcpToolsByToolCall",
        "catalogAsMcpTools",
        "openCodeExecute",
        "instructionsFileName",
        "instructionsFile",
    ] {
        if let Some(value) = input.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if flag(input, "mcpToolsByToolCall")
        && let Some(tool_catalog) = input.get("toolCatalog") {
            out.insert("toolCatalog".to_string(), tool_catalog.clone());
        }
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "agentContextJoinAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(agent_context_join(input)?)
        }
        "instructionsOptionsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(instructions_options(input)?)
        }
        "instructionsMcpFlagsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(mcp_flags(input)?)
        }
        "instructionsDeferredAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(deferred_names(input)?)
        }
        "instructionsResultAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(instructions_result(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_instructions_result_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_instructions_result_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
