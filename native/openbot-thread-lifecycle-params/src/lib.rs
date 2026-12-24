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

fn set_field(record: &mut Map<String, Value>, key: &str, value: Value) {
    record.insert(key.to_string(), value);
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn text_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn string_list(input: &Map<String, Value>, key: &str) -> Vec<Value> {
    input
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn empty_record() -> Value {
    Value::Object(Map::new())
}

fn account_link(link: &str) -> Option<String> {
    let lowered = link.to_ascii_lowercase();
    let rest = lowered.strip_prefix("https://")?;
    let rest = &link[link.len() - rest.len()..];
    if rest.is_empty() || rest.chars().any(|character| character.is_whitespace()) {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host_port = match authority.rfind('@') {
        Some(at) => &authority[at + 1..],
        None => authority,
    };
    if host_port.starts_with('[') {
        return None;
    }
    let host = match host_port.find(':') {
        Some(colon) => {
            let port = &host_port[colon + 1..];
            if !port.is_empty() {
                if !port.chars().all(|character| character.is_ascii_digit()) {
                    return None;
                }
                if port.parse::<u32>().map_or(true, |value| value > 65_535) {
                    return None;
                }
            }
            &host_port[..colon]
        }
        None => host_port,
    };
    if host.ends_with('.') {
        return None;
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-')
        {
            return None;
        }
    }
    if host.eq_ignore_ascii_case("accounts.google.com") {
        Some(link.to_string())
    } else {
        None
    }
}

fn thread_param(field: &str, input: &Map<String, Value>) -> Result<Value, String> {
    match field {
        "claudeTurnContext" => Ok(Value::Bool(
            text_of(input, "provider") == Some("claude") && flag(input, "turnContext"),
        )),
        "computerUseInOwnChat" => Ok(Value::Bool(
            flag(input, "isTaskThread") && !flag(input, "isRoutineThread") && flag(input, "computerUseEnabled"),
        )),
        "runsBesideOwnChat" => {
            if flag(input, "isTaskThread") {
                return Ok(Value::Bool(true));
            }
            let beside = matches!(
                (flag(input, "hasChannel"), flag(input, "concurrentTurns")),
                (true, true)
            );
            Ok(Value::Bool(beside))
        }
        "workspaceOnly" => {
            if !flag(input, "toolSandbox") || !flag(input, "accessEnforced") {
                return Ok(empty_record());
            }
            let mut out = Map::new();
            set_field(&mut out, "workspaceOnly", Value::Bool(true));
            let excluded = string_list(input, "excludedFolders");
            match excluded.len() {
                0 => {}
                _ => {
                    set_field(&mut out, "excludedFolders", Value::Array(excluded));
                }
            }
            set_field(&mut out, "writeAreas", Value::Array(string_list(input, "writeAreas")));
            Ok(Value::Object(out))
        }
        "writeAreasParam" => {
            if !flag(input, "hasWriteAreas") {
                return Ok(empty_record());
            }
            let areas = string_list(input, "writeAreas");
            let mut out = Map::new();
            set_field(&mut out, "writeAreas", Value::Array(areas));
            Ok(Value::Object(out))
        }
        "computerUseParam" => {
            if text_of(input, "provider") == Some("codex") || flag(input, "computerUseEnabled") {
                Ok(empty_record())
            } else {
                let mut out = Map::new();
                set_field(&mut out, "computerUse", Value::Bool(false));
                Ok(Value::Object(out))
            }
        }
        "mcpAgentParam" => {
            if text_of(input, "provider") == Some("codex") {
                return Ok(empty_record());
            }
            let mut out = Map::new();
            match text_of(input, "agentId") {
                Some(agent_id) => set_field(&mut out, "openbotAgentId", Value::String(agent_id.to_string())),
                None => return Err(invalid()),
            }
            Ok(Value::Object(out))
        }
        "channelToolsParam" => {
            let provider = text_of(input, "provider").unwrap_or("");
            if (provider == "claude" || provider == "grok") && flag(input, "hasChannel") {
                let mut out = Map::new();
                set_field(&mut out, "channelTools", Value::Bool(true));
                Ok(Value::Object(out))
            } else {
                Ok(empty_record())
            }
        }
        "excludedInstructionFiles" => {
            let hidden = string_list(input, "hidden");
            if hidden.is_empty() {
                return Ok(empty_record());
            }
            let mut out = Map::new();
            set_field(&mut out, "excludedInstructionFiles", Value::Array(hidden));
            Ok(Value::Object(out))
        }
        "sessionAgent" => {
            let agent = input
                .get("agent")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?
                .clone();
            if !flag(input, "computerUseInOwnChat") {
                return Ok(Value::Object(agent));
            }
            let mut out = agent;
            set_field(&mut out, "computerUse", Value::Bool(false));
            Ok(Value::Object(out))
        }
        "failedImagesFilter" => failed_images_filter(input),
        "runsBackground" => runs_background(input),
        "workspaceNamed" => workspace_named(input),
        "homeSkillsFilter" => home_skills_filter(input),
        "reloadSessions" => reload_sessions(input),
        "rotatesSession" => rotates_session(input),
        "providerContextBusy" => provider_context_busy(input),
        "mainContextBusy" => main_context_busy(input),
        "activeTurnOf" => active_turn_of(input),
        "isBlankAll" => {
            let blank = match text_of(input, "text") {
                None => true,
                Some(value) => value.trim().is_empty(),
            };
            Ok(Value::Bool(blank))
        }
        "isEmptyAll" => {
            let empty = match text_of(input, "text") {
                None => true,
                Some(value) => {
                    let length = value.len();
                    length == 0
                }
            };
            Ok(Value::Bool(empty))
        }
        "instructionsFileAll" => instructions_file_record(input),
        "instructionsFileHidden" => instructions_file_hidden(input),
        "hasText" => {
            let text = text_of(input, "text").unwrap_or("");
            Ok(Value::Bool(!text.trim().is_empty()))
        }
        "runtimeMarks" => {
            let thread_ids = input
                .get("threadIds")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let marks = input
                .get("marks")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let mut out: Vec<Value> = Vec::new();
            for thread_id in thread_ids {
                let Some(id) = thread_id.as_str() else {
                    return Err(invalid());
                };
                let mark = marks.get(id).and_then(Value::as_i64).unwrap_or(0);
                out.push(Value::Array(vec![Value::String(id.to_string()), Value::from(mark)]));
            }
            Ok(Value::Array(out))
        }
        "toolRuntimes" => {
            if flag(input, "hasRuntimes") {
                Ok(input.get("runtimes").cloned().unwrap_or(Value::Null))
            } else {
                Ok(Value::Null)
            }
        }
        "runtimeRefreshPending" => Ok(Value::Bool(flag(input, "pending"))),
        "toolApprovals" => {
            let entries = input
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut out: Vec<Value> = Vec::new();
            for entry in entries {
                let record = entry.as_object().ok_or_else(invalid)?;
                let key = record.get("key").and_then(Value::as_str).ok_or_else(invalid)?;
                let tools = record.get("tools").cloned().unwrap_or(Value::Object(Map::new()));
                out.push(Value::Array(vec![Value::String(key.to_string()), tools]));
            }
            Ok(Value::Array(out))
        }
        "evictedHasSnapshot" => Ok(Value::Bool(!flag(input, "hasOutsideWindowIds"))),
        "approvalPolicy" => {
            let untrusted = flag(input, "asksFirst") && !flag(input, "accessEnforced");
            Ok(Value::String(if untrusted { "untrusted" } else { "on-request" }.to_string()))
        }
        "turnContextKey" => {
            let file = match input.get("file") {
                Some(Value::Array(parts)) => Value::Array(parts.clone()),
                _ => Value::Null,
            };
            let key = Value::Array(vec![
                input.get("section").cloned().unwrap_or(Value::Null),
                Value::Bool(flag(input, "vaultConnected")),
                file,
            ]);
            Ok(Value::String(serde_json::to_string(&key).map_err(|_| invalid())?))
        }
        "threadRuntimeUnchanged" => Ok(Value::Bool(
            input.get("storedMark").and_then(Value::as_i64) == input.get("mark").and_then(Value::as_i64)
                && flag(input, "hasActiveSession"),
        )),
        "turnContextChanged" => Ok(Value::Bool(
            flag(input, "turnContext") && flag(input, "hasGiven") && text_of(input, "given") != text_of(input, "current"),
        )),
        "accountLink" => match text_of(input, "link").and_then(account_link) {
            Some(link) => Ok(Value::String(link)),
            None => Ok(Value::Null),
        },
        _ => Err(invalid()),
    }
}

fn instructions_file_hidden(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "cliReadsProjectFiles") {
        return Ok(Value::Array(Vec::new()));
    }
    let names = input
        .get("fileNames")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let read: Vec<String> = input
        .get("readNames")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let missing: Vec<String> = input
        .get("missingNames")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let sent = text_of(input, "sentFileName");
    let mut out: Vec<Value> = Vec::new();
    for name in names {
        let Some(name_text) = name.as_str() else {
            continue;
        };
        if !read.iter().any(|read_name| read_name == name_text)
            && (sent == Some(name_text) || missing.iter().any(|missing_name| missing_name == name_text))
        {
            out.push(Value::String(name_text.to_string()));
        }
    }
    Ok(Value::Array(out))
}

fn instructions_file_record(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let file_name = match text_of(input, "fileName") {
        Some(name) => name.to_string(),
        None => "AGENTS.md".to_string(),
    };
    out.insert("fileName".to_string(), Value::String(file_name));
    out.insert("found".to_string(), input.get("found").cloned().unwrap_or(Value::Null));
    out.insert("file".to_string(), input.get("file").cloned().unwrap_or(Value::Null));
    out.insert(
        "hiddenFromCli".to_string(),
        input.get("hiddenFromCli").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    Ok(Value::Object(out))
}

fn provider_context_busy(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "mayDrain") || flag(input, "hasPendingStart") {
        return Ok(Value::Bool(true));
    }
    if input.get("startingCount").and_then(Value::as_i64).unwrap_or(0) > 0 {
        return Ok(Value::Bool(true));
    }
    Ok(Value::Bool(
        flag(input, "hasThread") && text_of(input, "activeTurnId").is_some(),
    ))
}

fn main_context_busy(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "hasPendingMainStart") {
        return Ok(Value::Bool(true));
    }
    if flag(input, "mainCompacts") || input.get("startingCount").and_then(Value::as_i64).unwrap_or(0) > 0 {
        return Ok(Value::Bool(true));
    }
    Ok(Value::Bool(
        flag(input, "hasThread") && text_of(input, "activeTurnId").is_some(),
    ))
}

fn active_turn_of(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "snapshotFound") {
        return Ok(input.get("snapshotTurnId").cloned().unwrap_or(Value::Null));
    }
    Ok(input.get("storedTurnId").cloned().unwrap_or(Value::Null))
}

fn home_skills_filter(input: &Map<String, Value>) -> Result<Value, String> {
    let slugs = input
        .get("slugs")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let read: Vec<String> = input
        .get("readNames")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for slug in slugs {
        let Some(text) = slug.as_str() else {
            return Err(invalid());
        };
        if !read.iter().any(|seen| seen == text) {
            out.push(Value::String(text.to_string()));
        }
    }
    Ok(Value::Array(out))
}

fn failed_images_filter(input: &Map<String, Value>) -> Result<Value, String> {
    let paths = input
        .get("paths")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let existing = input
        .get("existing")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let Some(text) = path.as_str() else {
            return Err(invalid());
        };
        if existing.get(index).and_then(Value::as_bool) == Some(true) {
            out.push(Value::String(text.to_string()));
        }
    }
    Ok(Value::Array(out))
}

fn runs_background(input: &Map<String, Value>) -> Result<Value, String> {
    let sessions = input
        .get("sessions")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut runs = false;
    for session in sessions {
        let Some(record) = session.as_object() else {
            return Err(invalid());
        };
        if !flag(record, "stateActive") {
            continue;
        }
        if flag(input, "hasProviderFilter") && !flag(record, "providerMatches") {
            continue;
        }
        if !flag(record, "hasClient") {
            continue;
        }
        match text_of(record, "holds") {
            Some("failure") => runs = true,
            Some("true") => runs = true,
            _ => {}
        }
        if runs {
            break;
        }
    }
    Ok(Value::Bool(runs))
}

fn reload_sessions(input: &Map<String, Value>) -> Result<Value, String> {
    let reload = flag(input, "hasProvider")
        && input.get("sessionCount").and_then(Value::as_i64).unwrap_or(0) > 0
        && flag(input, "allMatch");
    Ok(Value::Bool(reload))
}

fn rotates_session(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "agentFound") {
        return Ok(Value::Bool(false));
    }
    if !flag(input, "publicIsAgentThread") && !flag(input, "isChannelThread") {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(flag(input, "activeExternalMatches")))
}

fn workspace_named(input: &Map<String, Value>) -> Result<Value, String> {
    let named = text_of(input, "provider") == Some("codex") || flag(input, "homeSkillsInstructions");
    Ok(Value::Bool(named))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "threadParamAll" => {
            let field = request.get("field").and_then(Value::as_str).ok_or_else(invalid)?;
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(thread_param(field, input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_lifecycle_params_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_lifecycle_params_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
